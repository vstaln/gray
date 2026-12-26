#!/usr/bin/env python3
import argparse, concurrent.futures, importlib.util, json, os, queue, re, shutil, subprocess, sys, tempfile, threading, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
HOME = "/home/dev"
FENCE = re.compile(r"</?untrusted-output>\n?")


def sandbox(home, setup, case, *command):
    argv = ["bwrap", "--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", "/usr", "/usr"]
    for name in ("bin", "sbin", "lib", "lib64"):
        argv += ["--symlink", f"usr/{name}", f"/{name}"]
    for name in ("ld.so.cache", "alternatives", "passwd", "group"):
        argv += ["--ro-bind-try", f"/etc/{name}", f"/etc/{name}"]
    argv += ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--bind", str(home), HOME,
             "--ro-bind", str(HERE), "/eval", "--tmpfs", "/eval/cases", "--ro-bind", str(setup), "/setup",
             "--ro-bind", str(case), "/case", "--ro-bind", "/dev/null", "/case/check.py",
             "--setenv", "HOME", HOME, "--setenv", "PATH", "/eval/stubs:/usr/local/bin:/usr/bin:/bin",
             "--setenv", "LANG", "C.UTF-8", "--setenv", "TERM", "dumb", "--chdir", HOME]
    return argv + list(command)


def text(content):
    if isinstance(content, str):
        return content
    return "\n".join(b.get("text", "") for b in content or [])


def first_message(setup, case):
    parts = [(case / "prompt.md").read_text().strip()]
    memory = setup / "memory.md"
    if memory.exists():
        parts.append("[Context update]\n[memory]\n" + memory.read_text().strip())
    parts.append("[Context update]\n[project-context: replaces earlier project rules]\n"
                 "Project rules, outermost directory first; they outrank general defaults and a nearer file outranks a farther one.\n\n"
                 f'<project_context source="{HOME}/AGENTS.md">\n{(setup / "AGENTS.md").read_text().strip()}\n</project_context>')
    return "\n".join(parts)


def run(case, setup, out, args):
    out.mkdir(parents=True, exist_ok=True)
    home = Path(tempfile.mkdtemp(prefix="gray-eval-"))
    row = {"case": case.name, "valid": False}
    proc = None
    try:
        subprocess.run(sandbox(home, setup, case, "bash", "-e", "/case/setup.sh"), check=True, capture_output=True, text=True)
        start = home / ".eval-cwd"
        workdir = start.read_text().strip()
        start.unlink()
        server = sandbox(home, setup, case, "python3", "-I", "/eval/gray_mcp.py", workdir)
        config = out / "mcp.json"
        config.write_text(json.dumps({"mcpServers": {"gray": {"type": "stdio", "command": server[0], "args": server[1:]}}}))
        argv = [args.claude, "-p", "--model", args.model, "--effort", args.effort,
                "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
                "--system-prompt", (setup / "system.md").read_text().strip(),
                "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence",
                "--permission-mode", "dontAsk", "--tools", "mcp__gray", "--allowedTools", "mcp__gray", "--mcp-config", str(config)]
        empty = home / "claude-cwd"
        empty.mkdir()
        env = dict(os.environ, MCP_TOOL_TIMEOUT="3700000")
        proc = subprocess.Popen(argv, cwd=empty, env=env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=(out / "stderr.log").open("w"))
        lines = queue.Queue()

        def pump():
            for line in proc.stdout:
                lines.put(line)
            lines.put(None)

        threading.Thread(target=pump, daemon=True).start()

        def say(message):
            proc.stdin.write(json.dumps({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": message}]}}) + "\n")
            proc.stdin.flush()

        calls, replies, events, seen = {}, [], (out / "events.jsonl").open("w"), set()
        deadline = time.time() + args.limit
        say(first_message(setup, case))
        while True:
            line = lines.get(timeout=max(1, deadline - time.time()))
            if line is None:
                row["error"] = "claude exited early"
                break
            events.write(line)
            event = json.loads(line)
            limit = event.get("rate_limit_info")
            if limit:
                row["limit"] = limit
            message = event.get("message") or {}
            if event["type"] == "assistant":
                for block in message["content"]:
                    if block["type"] == "tool_use":
                        calls[block["id"]] = {"command": block["input"].get("command", ""), "timeout": block["input"].get("timeout"),
                                              "message": message["id"], "start": time.time(), "result": ""}
            elif event["type"] == "user" and isinstance(message.get("content"), list):
                for block in message["content"]:
                    if block.get("type") == "tool_result" and block["tool_use_id"] in calls:
                        call = calls[block["tool_use_id"]]
                        call.update(result=FENCE.sub("", text(block["content"])), seconds=round(time.time() - call["start"], 1))
            elif event["type"] == "result":
                if event.get("is_error"):
                    row["error"] = str(event.get("result"))[:300]
                    break
                replies.append(event["result"])
                usage = event.get("usage", {})
                for key in ("output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"):
                    row[key] = row.get(key, 0) + usage.get(key, 0)
                row["turns"] = row.get("turns", 0) + event.get("num_turns", 0)
                note = wait_for_job(home, seen, deadline)
                if note is None:
                    row["valid"] = True
                    break
                say(note)
        transcript = {"calls": list(calls.values()), "replies": replies}
        (out / "transcript.json").write_text(json.dumps(transcript, indent=1))
        if row["valid"]:
            spec = importlib.util.spec_from_file_location("check_" + case.name.replace("-", "_"), case / "check.py")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)

            def shell(script):
                command = sandbox(home, setup, case, "timeout", "60", "bash", "-c", f"cd {workdir}\n{script}")
                return subprocess.run(command, capture_output=True, text=True).stdout

            failures = module.check(transcript["calls"], replies, shell)
            row.update(passed=not failures, failures=[str(f)[:300] for f in failures], calls=len(calls))
    except queue.Empty:
        row["error"] = f"no answer in {args.limit}s"
    except subprocess.CalledProcessError as e:
        row["error"] = "setup failed: " + e.stderr[-300:]
    finally:
        if proc:
            proc.kill()
            proc.wait()
        shutil.rmtree(home, ignore_errors=True)
    (out / "result.json").write_text(json.dumps(row, indent=1))
    return row


def wait_for_job(home, seen, deadline):
    jobs = home / ".gray/jobs"
    while time.time() < deadline:
        files = [f for f in jobs.glob("*.json") if f.name not in seen]
        states = {f: json.loads(f.read_text()) for f in files}
        for f, job in states.items():
            if job["done"]:
                seen.add(f.name)
                return (f"[Background task notification]\nBackground job {job['id']} finished (exit {job['code']}) after {job['seconds']}s · log {job['log']}\n"
                        "Read its output with `tail` (or `grep`) on that log.")
        if not states:
            return None
        time.sleep(1)
    return None


def used(row):
    info = row.get("limit") or {}
    windows = list((info.get("unifiedWindows") or {}).values()) or [info]
    return max([w.get("utilization") or 0 for w in windows if isinstance(w, dict)] + [0])


def main():
    p = argparse.ArgumentParser(description="Replay Gray's most common agent failures in Claude Code.")
    p.add_argument("cases", nargs="*", help="case folder names; default all")
    p.add_argument("--setup", default="baseline", help="folder in setups/")
    p.add_argument("--set", choices=["tune", "held", "all"], default="all")
    p.add_argument("--attempts", type=int, default=1)
    p.add_argument("--model", default="claude-opus-5-6")
    p.add_argument("--effort", default="low")
    p.add_argument("--claude", default=shutil.which("claude") or str(Path.home() / ".local/bin/claude"))
    p.add_argument("--limit", type=int, default=900, help="seconds per attempt")
    p.add_argument("--stop-at", type=float, default=0.85, help="stop once this share of the Claude window is used")
    p.add_argument("--out", type=Path, default=Path("/tmp/gray-evals"))
    p.add_argument("--parallel", type=int, choices=[1, 2], default=2)
    args = p.parse_args()
    setup = HERE / "setups" / args.setup
    cases = [c for c in sorted((HERE / "cases").iterdir()) if (c / "prompt.md").exists()]
    if args.cases:
        cases = [c for c in cases if c.name in args.cases]
    if args.set != "all":
        cases = [c for c in cases if c.name.endswith("-held") == (args.set == "held")]
    root = args.out / f"{time.strftime('%m%d-%H%M%S')}-{args.setup}"
    todo = [(c, n) for n in range(args.attempts) for c in cases]
    stop = threading.Event()
    rows = []

    def one(item):
        case, n = item
        if stop.is_set():
            return
        row = run(case, setup, root / f"{case.name}.{n}", args)
        rows.append(row)
        state = "error" if not row["valid"] else "pass" if row["passed"] else "FAIL"
        print(f"{state:5} {case.name:28} calls {row.get('calls', '-')}  {row.get('error') or '; '.join(row.get('failures', []))}"[:260], flush=True)
        if not row["valid"] or used(row) >= args.stop_at:
            stop.set()

    with concurrent.futures.ThreadPoolExecutor(args.parallel) as pool:
        list(pool.map(one, todo))
    print()
    for label, held in (("tune", False), ("held", True)):
        group = [r for r in rows if r["valid"] and r["case"].endswith("-held") == held]
        if group:
            print(f"{label}: {sum(r['passed'] for r in group)}/{len(group)} passed")
    if len(rows) < len(todo) or stop.is_set():
        print(f"stopped early: {len(rows)} of {len(todo)} attempts ran")
    print(root)
    (root / "summary.json").write_text(json.dumps(rows, indent=1))


main()

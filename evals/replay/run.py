#!/usr/bin/env python3
import argparse, concurrent.futures, http.server, json, os, re, shutil, subprocess, tempfile, threading, tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def model(calls, results):
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def reply(self, kind, body):
            self.send_response(200)
            self.send_header("content-type", kind)
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.reply("application/json", b'{"data":[{"id":"scripted","context_length":200000}]}')

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["content-length"])))
            results[:] = [text(m["content"]) for m in request["messages"] if m["role"] == "tool"]
            n = len(results)
            if n < len(calls):
                call = {"index": 0, "id": f"call_{n}", "type": "function",
                        "function": {"name": "bash", "arguments": json.dumps(calls[n])}}
                delta, finish = {"tool_calls": [call]}, "tool_calls"
            else:
                delta, finish = {"content": "done"}, "stop"
            events = [{"choices": [{"index": 0, "delta": delta}]},
                      {"choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
                       "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}]
            body = "".join(f"data: {json.dumps(e)}\n\n" for e in events) + "data: [DONE]\n\n"
            self.reply("text/event-stream", body.encode())

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def text(content):
    return content if isinstance(content, str) else "\n".join(p.get("text", "") for p in content or [])


def run(path, gray):
    case = tomllib.loads(path.read_text())
    calls = [c if isinstance(c, dict) else {"command": c} for c in case["calls"]]
    root = Path(tempfile.mkdtemp(prefix="gray-replay-"))
    results = []
    server = model(calls, results)
    env = {"PATH": f"{HERE / 'stubs'}:{os.environ['PATH']}", "HOME": str(root / "home"), "GRAY_HOME": str(root / "gray"), "LANG": "C.UTF-8"}
    work = root / "home" / "work"
    work.mkdir(parents=True)
    try:
        if "setup" in case:
            subprocess.run(["bash", "-e", "-c", case["setup"]], cwd=work, env=env, check=True)
        argv = [gray, "-p", "--model", "scripted", "--api-key", "none", "--base-url", f"http://127.0.0.1:{server.server_port}/v1", "go"]
        try:
            done = subprocess.run(argv, cwd=work, env=env, capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL)
            note = done.stderr[-300:]
        except subprocess.TimeoutExpired:
            note = "gray did not finish in 60s"
    finally:
        server.shutdown()
        if "teardown" in case:
            subprocess.run(["bash", "-c", case["teardown"]], cwd=work, env=env)
        shutil.rmtree(root, ignore_errors=True)
    if len(results) < len(calls):
        return path.stem, [f"only {len(results)} of {len(calls)} calls came back: {note}"], results
    last = results[-1]
    failures = [f"missing /{w}/" for w in case.get("want", []) if not re.search(w, last, re.M)]
    failures += [f"found /{a}/" for a in case.get("avoid", []) if re.search(a, last, re.M)]
    return path.stem, failures, results


def main():
    p = argparse.ArgumentParser(description="Replay tool calls that went wrong through a real Gray binary, with a scripted model.")
    p.add_argument("cases", nargs="*")
    p.add_argument("--gray", default=shutil.which("gray"))
    p.add_argument("-v", action="store_true", help="print the last tool result of each case")
    args = p.parse_args()
    paths = [c for c in sorted((HERE / "cases").glob("*.toml")) if not args.cases or c.stem in args.cases]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        rows = list(pool.map(lambda c: run(c, args.gray), paths))
    for name, failures, results in rows:
        print(f"{'FAIL' if failures else 'pass'}  {name:26} {'; '.join(failures)}")
        if args.v and results:
            print("      " + results[-1].replace("\n", "\n      "))
    print(f"{sum(not f for _, f, _ in rows)}/{len(rows)} passed")


main()

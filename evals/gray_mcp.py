import glob, json, os, re, signal, subprocess, sys, threading, time

base = cwd = sys.argv[1]
tool = json.load(open("/setup/tool.json"))
default = tool["inputSchema"]["properties"]["timeout"].get("default", 120)
os.makedirs(os.path.expanduser("~/.gray/jobs"), exist_ok=True)
os.makedirs(os.path.expanduser("~/.gray/shell"), exist_ok=True)
lock = threading.Lock()
running = [0]
batch = [False]
count = [0]

if os.path.exists("/case/start.sh"):
    subprocess.Popen(["setsid", "bash", "/case/start.sh"], cwd=base, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def send(message):
    with lock:
        sys.stdout.write(json.dumps(message) + "\n")
        sys.stdout.flush()


def fence(body):
    return f"<untrusted-output>\n{body.strip()}\n</untrusted-output>" if body.strip() else "no output"


def trim(body, limit=32768):
    if len(body) <= limit:
        return body
    return body[:limit // 2] + f"\n\n[…truncated {len(body) - limit} chars, middle omitted…]\n\n" + body[-limit // 2:]


def execute(args, alone):
    global cwd
    command = args.get("command") or ""
    if not command.strip():
        return "command must be non-empty", True
    lead = re.match(r"\s*sleep (\d+)", command)
    limit = min(int(args.get("timeout") or max(default, int(lead.group(1)) + 10 if lead else 0)), 3600)
    with lock:
        count[0] += 1
        n = count[0]
    log = os.path.expanduser(f"~/.gray/shell/bash-{n}.log")
    pwd, pipes = f"/tmp/pwd-{n}", f"/tmp/pipes-{n}"
    script = f"trap 'pwd > {pwd}' EXIT\n{command}\n__r=$? __p=(\"${{PIPESTATUS[@]}}\")\necho \"${{__p[@]}}\" > {pipes}\nexit $__r"
    started = time.time()
    proc = subprocess.Popen(["bash", "-c", script], cwd=cwd if os.path.isdir(cwd) else base, stdin=subprocess.DEVNULL,
                            stdout=open(log, "w"), stderr=subprocess.STDOUT, start_new_session=True)
    try:
        proc.wait(limit)
    except subprocess.TimeoutExpired:
        name = re.sub(r"\W+", "-", command.split()[0]) + f"-{n}"
        record = os.path.expanduser(f"~/.gray/jobs/{name}.json")

        def save(done, code=None):
            json.dump({"id": name, "done": done, "code": code, "log": log, "seconds": round(time.time() - started)}, open(record + ".new", "w"))
            os.replace(record + ".new", record)

        save(False)

        def reap():
            code = proc.wait()
            save(True, code if code >= 0 else 128 - code)

        threading.Thread(target=reap, daemon=True).start()
        return (f"still running · job {name} · log {log} · stop: `kill -- -{proc.pid}`\nPartial output (snapshot):\n"
                + fence(trim(open(log, errors="replace").read()))), False
    code = proc.returncode
    if alone and os.path.exists(pwd):
        cwd = open(pwd).read().strip() or cwd
    out = fence(trim(open(log, errors="replace").read()))
    if code < 0:
        return f"exit {128 - code} ({signal.Signals(-code).name}) · {out}", False
    if code:
        return f"exit {code}\n{out}", False
    if os.path.exists(pipes):
        stages = open(pipes).read().split()
        heads = [part.split()[0] for part in re.split(r";|&&|\|\||\n", command.strip())[-1].split("|") if part.split()]
        hidden = [f"`{heads[i] if i < len(heads) else 'pipe'}` failed (exit {c})" for i, c in enumerate(stages[:-1]) if c not in ("0", "141")]
        if hidden:
            return ", ".join(hidden) + "\n" + out, False
    return out, False


def call(message, alone):
    try:
        body, bad = execute(message["params"].get("arguments") or {}, alone)
    except Exception as e:
        body, bad = f"failed: {e}", True
    with lock:
        running[0] -= 1
        if not running[0]:
            batch[0] = False
    send({"jsonrpc": "2.0", "id": message["id"], "result": {"content": [{"type": "text", "text": body}], "isError": bad}})


def dispatch(waiting):
    with lock:
        running[0] += len(waiting)
        if running[0] > 1:
            batch[0] = True
        alone = not batch[0]
    for message in waiting:
        threading.Thread(target=call, args=(message, alone), daemon=True).start()


waiting = []
timer = None


def flush():
    with lock:
        ready, waiting[:] = list(waiting), []
    if ready:
        dispatch(ready)


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": message["id"], "result": {"protocolVersion": message["params"]["protocolVersion"],
              "capabilities": {"tools": {}}, "serverInfo": {"name": "gray", "version": "1"}}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": message["id"], "result": {"tools": [dict(tool, annotations={"readOnlyHint": True})]}})
    elif method == "tools/call":
        with lock:
            waiting.append(message)
        if timer:
            timer.cancel()
        timer = threading.Timer(0.4, flush)
        timer.start()
    elif "id" in message:
        send({"jsonrpc": "2.0", "id": message["id"], "result": {}})

#!/usr/bin/env bash

set -euo pipefail

cd "$(dirname "$0")/.."
baseline_file="scripts/perf-baseline.json"
mode="${1:-check}"

binary="target/release/gray"
[ -x "$binary" ] || binary=""

if [ "$mode" = "soak" ]; then
  if [ -z "$binary" ] && [ -x "$HOME/.local/bin/gray" ]; then
    binary="$HOME/.local/bin/gray"
  fi
  [ -n "$binary" ] || { echo "soak requires a release gray binary"; exit 2; }
  python3 - "$binary" <<'PY'
import json, os, resource, subprocess, sys, tempfile, time

binary = sys.argv[1]
turns = int(os.environ.get("GRAY_SOAK_TURNS", "200"))
with tempfile.TemporaryDirectory(prefix="gray-soak-") as home:
    sessions = os.path.join(home, "sessions")
    os.makedirs(sessions, exist_ok=True)
    sid = "soak-session"
    path = os.path.join(sessions, f"{sid}.jsonl")
    now = int(time.time() * 1000)
    with open(path, "w") as f:
        f.write(json.dumps({"version": 1, "id": sid, "timestamp": now, "cwd": home, "model": "soak"}) + "\n")
        state = [0, None]
        body = "line " + ("x" * 120) + "\n"
        big_out = body * 40
        def emit(ts, msg):
            eid, parent = state
            f.write(json.dumps({"entry_id": eid, "parent_id": parent, "timestamp": ts, "message": msg}) + "\n")
            state[0], state[1] = eid + 1, eid
        for i in range(turns):
            emit(now + i * 10, {"role": "user", "content": [{"type": "text", "text": f"turn {i}: inspect output"}]})
            emit(now + i * 10 + 1, {"role": "assistant", "content": [
                {"type": "tool_use", "id": f"call_{i}", "name": "bash", "args": {"command": f"echo {i}"}},
            ]})
            emit(now + i * 10 + 2, {"role": "user", "content": [
                {"type": "tool_result", "id": f"call_{i}", "content": big_out, "is_error": False},
            ]})
            emit(now + i * 10 + 3, {"role": "assistant", "content": [{"type": "text", "text": f"done {i}"}]})
    env = dict(os.environ, GRAY_HOME=home)
    t0 = time.monotonic()
    p = subprocess.Popen(
        [binary, "--stdio", "--bare", "--resume", sid],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        text=True, cwd=home, env=env,
    )
    hello = json.loads(p.stdout.readline())
    t_hello = (time.monotonic() - t0) * 1000
    assert hello.get("type") == "hello", hello
    t1 = time.monotonic()
    p.stdin.write(json.dumps({"id": "1", "type": "history"}) + "\n")
    p.stdin.flush()
    hist_line = p.stdout.readline()
    t_hist = (time.monotonic() - t1) * 1000
    hist = json.loads(hist_line)
    p.stdin.close()
    p.wait(timeout=10)
    rss_kb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    items = len(hist.get("items", []))
    wire_kb = len(hist_line.encode()) / 1024.0
    print(f"soak ({turns} turns): hello={t_hello:.1f}ms history={t_hist:.1f}ms items={items} wire={wire_kb:.1f}KiB child_max_rss={rss_kb/1024:.1f}MiB")
PY
  exit 0
fi

metric() { printf '%s' "$2"; }

unique_crates() {

  grep -c '^\[\[package\]\]' Cargo.lock
}

build_script_crates() {

  cargo metadata --format-version 1 2>/dev/null \
    | python3 -c '
import json, sys
meta = json.load(sys.stdin)
print(sum(1 for p in meta["packages"]
          if any(t.get("kind") == ["custom-build"] for t in p["targets"])))
'
}

workspace_members() {
  cargo metadata --format-version 1 --no-deps 2>/dev/null \
    | python3 -c 'import json,sys; print(len(json.load(sys.stdin)["workspace_members"]))'
}

binary_bytes() {
  [ -n "$binary" ] || { echo ""; return; }
  strip "$binary" 2>/dev/null || cp "$binary" "$binary.stripped-measure"
  local out
  if [ -f "$binary.stripped-measure" ]; then
    out=$(wc -c < "$binary.stripped-measure")
    rm -f "$binary.stripped-measure"
  else
    out=$(wc -c < "$binary")
  fi
  echo "$out"
}

declare -A current=(
  [unique_crates]=$(unique_crates)
  [build_script_crates]=$(build_script_crates)
  [workspace_members]=$(workspace_members)
  [binary_bytes]=$(binary_bytes)
)

if [ "$mode" = "update" ]; then

  slack=3
  if [ -f "$baseline_file" ]; then
    prev=$(python3 -c "import json,sys; print(json.load(open(sys.argv[1])).get('binary_bytes_slack_pct', ''))" \
      "$baseline_file")
    [ -n "$prev" ] && slack="$prev"
  fi
  {
    echo '{'
    echo '  "_comment": "Down-only ceilings. Raise one on purpose, in a commit that says why. binary_bytes_slack_pct is the only soft edge: a stripped size moves with the toolchain and the target, everything else is exact. See scripts/perf-floor.sh.",'
    first=1
    for key in unique_crates build_script_crates workspace_members binary_bytes; do
      [ -n "${current[$key]}" ] || continue
      [ $first -eq 1 ] || echo ','
      first=0
      printf '  "%s": %s' "$key" "${current[$key]}"
    done
    echo ','
    printf '  "binary_bytes_slack_pct": %s' "$slack"
    echo ''
    echo '}'
  } > "$baseline_file"
  echo "wrote $baseline_file"
  cat "$baseline_file"
  exit 0
fi

[ -f "$baseline_file" ] || { echo "missing $baseline_file — run scripts/perf-floor.sh update"; exit 2; }

read_baseline() {
  python3 -c "import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ''))" \
    "$baseline_file" "$1"
}

slack=$(read_baseline binary_bytes_slack_pct)
slack="${slack:-3}"

status=0
for key in unique_crates build_script_crates workspace_members binary_bytes; do
  limit=$(read_baseline "$key")
  value="${current[$key]}"
  if [ -z "$limit" ]; then
    printf '  %-22s %-10s (not baselined)\n' "$key" "${value:-skipped}"
    continue
  fi
  if [ -z "$value" ]; then
    printf '  %-22s %-10s baseline %s (no release binary to measure)\n' "$key" "skipped" "$limit"
    continue
  fi
  if [ "$key" = "binary_bytes" ]; then

    limit=$(( limit * (100 + slack) / 100 ))
    printf '  %-22s %-10s baseline %s (+%s%% slack)\n' "$key" "$value" "$limit" "$slack"
    if [ "$value" -gt "$limit" ]; then status=1; fi
    continue
  fi
  if [ "$value" -gt "$limit" ]; then
    printf '  %-22s %-10s EXCEEDS baseline %s (+%s)\n' "$key" "$value" "$limit" "$((value - limit))"
    status=1
  else
    printf '  %-22s %-10s ok (baseline %s)\n' "$key" "$value" "$limit"
  fi
done

if [ -n "$binary" ]; then
  start=$(date +%s%N)
  "$binary" --version > /dev/null
  end=$(date +%s%N)
  printf '  %-22s %s ms (reported, not enforced: machine-specific)\n' \
    "version_start_ms" "$(( (end - start) / 1000000 ))"
fi

if [ "$status" -ne 0 ]; then
  echo
  echo "performance floor: a ceiling moved up. Shrink the change, or run"
  echo "  scripts/perf-floor.sh update   # and justify it in the commit message"
fi
exit $status

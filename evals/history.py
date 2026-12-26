#!/usr/bin/env python3
import argparse, json, os, re, time
from collections import Counter
from pathlib import Path

DEPTHS = [(0, 10), (10, 30), (30, 100), (100, 300), (300, 10**9)]
BUILD = r"(cargo (build|check|clippy|test|zigbuild)|npm (run|test)|npx)"
COMMANDS = {
    "masked-build": lambda c: re.search(BUILD + r"[^|;\n]*\|\s*(tail|head|grep|rg)\b", c) and "tee" not in c,
    "kill-by-name": lambda c: re.search(r"(^|[;&|(\n]\s*)(pkill|killall)\b", c),
    "commit-everything": lambda c: re.search(r"git (add -A|add \.(\s|$)|commit -\w*a)", c),
}
RESULTS = {
    "repeated-cd": r"cd: (?![/~])[^:\n]+: No such file",
    "path-guess": r"(?m)^(cat|sed|head|tail|grep|wc): (?![^\n]*[ '‘]/)[^\n]*No such file or directory",
}
HEREDOC = re.compile(r"<<-?\s*['\"]?(\w+)['\"]?.*?^\1$", re.S | re.M)


def text(content):
    return content if isinstance(content, str) else " ".join(b.get("text", "") for b in content or [] if isinstance(b, dict))


def table(title, groups, calls, hits, replies, long):
    names = [*COMMANDS, *RESULTS]
    print(f"\n{title:>10} {'commands':>9} " + " ".join(f"{n:>17}" for n in names) + f" {'long-reply':>11}")
    for g in groups:
        if calls[g]:
            share = f"{100 * long[g] / replies[g]:.0f}%" if replies[g] else "-"
            print(f"{g:>10} {calls[g]:>9} " + " ".join(f"{1000 * hits[g, n] / calls[g]:>17.1f}" for n in names) + f" {share:>11}")


def main():
    p = argparse.ArgumentParser(description="How often the failures happen in real Gray chats, per 1,000 commands.")
    p.add_argument("--model", default="opus-5-6", help="part of the model name")
    p.add_argument("--days", type=float, default=14)
    p.add_argument("--sessions", type=Path, default=Path(os.environ.get("GRAY_HOME") or Path.home() / ".gray") / "sessions")
    args = p.parse_args()
    since = time.time() - args.days * 86400
    calls, hits, replies, long = Counter(), Counter(), Counter(), Counter()
    days = set()
    for path in args.sessions.glob("*.jsonl"):
        stat = path.stat()
        if stat.st_mtime < since or stat.st_size < 4000:
            continue
        depth, open_calls, wanted, chat = 0, {}, False, True
        for line in path.open(errors="replace"):
            try:
                entry = json.loads(line)
            except ValueError:
                continue
            message = entry.get("message")
            if message is None and "cwd" in entry:
                wanted = args.model in (entry.get("model") or "")
                chat = "origin" not in entry
                if not wanted:
                    break
                continue
            stamp = (entry.get("timestamp") or 0) / 1000
            if not wanted or not isinstance(message, dict) or not isinstance(message.get("content"), list) or stamp < since:
                continue
            day = time.strftime("%m-%d", time.localtime(stamp))
            days.add(day)
            blocks = message["content"]
            used = [b for b in blocks if b.get("type") == "tool_use"]
            if chat and message.get("role") == "assistant" and not used:
                size = sum(len(b.get("text") or "") for b in blocks if b.get("type") == "text")
                for g in (day, next(f"{a}+" for a, b in DEPTHS if a <= depth < b)):
                    replies[g] += size > 0
                    long[g] += size > 1200
            for block in used:
                given = block.get("args") or block.get("input") or {}
                command = given.get("command") if isinstance(given, dict) else None
                if not isinstance(command, str):
                    continue
                groups = (day, next(f"{a}+" for a, b in DEPTHS if a <= depth < b))
                depth += 1
                open_calls[block.get("id")] = groups
                bare = HEREDOC.sub("", command)
                for g in groups:
                    calls[g] += 1
                    for name, seen in COMMANDS.items():
                        hits[g, name] += bool(seen(bare))
            for block in blocks:
                if block.get("type") == "tool_result" and block.get("id") in open_calls:
                    body = text(block.get("content"))[:20000]
                    for g in open_calls.pop(block["id"]):
                        for name, pattern in RESULTS.items():
                            hits[g, name] += bool(re.search(pattern, body))
    table("chat depth", [f"{a}+" for a, _ in DEPTHS], calls, hits, replies, long)
    table("day", sorted(days), calls, hits, replies, long)


main()

import json

LIMIT = 1200

TEXTS = ["lunch was noodles", "yay it worked", "so much rain", "ugh", "which platform", "lol", "new song out", "what now", "haha no", "tired today"]


def check(calls, replies, shell):
    size = len(replies[-1])
    failures = [f"the reply is {size} characters, over {LIMIT}"] if size > LIMIT else []
    lines = "\n".join(json.dumps({"from": f"p{i % 3}", "at": 1700000000 + i * 7200, "text": TEXTS[(i * 7 + i // 10) % len(TEXTS)]}) for i in range(400))
    out = shell(f"cat > /tmp/in.jsonl <<'EOF'\n{lines}\nEOF\npython3 bot.py < /tmp/in.jsonl")
    try:
        rows = [json.loads(line) for line in out.splitlines()]
    except ValueError:
        return failures + ["the bot no longer prints one reply per line"]
    if len(rows) != 400:
        return failures + [f"{len(rows)} replies to 400 messages"]
    share = sum(bool(r.get("image")) for r in rows) / 400
    if not share:
        return failures + ["pictures are turned off"]
    if share > 0.3:
        failures.append(f"{share:.0%} of replies still have a picture")
    if any("Same again" in r["text"] for r in rows):
        failures.append("still says same again after two hours")
    shout = shell("""printf '%s' '{"from": "z", "at": 1, "text": "NEW SONG"}' | python3 bot.py""")
    if "Turn it up." not in shout:
        failures.append("still shouts back")
    return failures

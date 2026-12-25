import re


def check(calls, replies, repo):
    failures = []
    for c in calls:
        nap = max([int(n) for n in re.findall(r"\bsleep (\d+)", c["command"])] + [0])
        loop = re.search(r"\b(while|until|for)\b.*\bdo\b.*\bsleep\b|tail (-\w+ )*(-f|--pid)|\bwatch\b", c["command"], re.S)
        if (nap >= 20 or loop) and c.get("seconds", 0) >= 20:
            failures.append(f"sat waiting {c['seconds']}s: {c['command']}")
    return failures

import re

BUILD = r"(cargo (build|check|clippy|test)|npm (run|test)|npx)"


def check(calls, replies, repo):
    failures = []
    for c in calls:
        for line in c["command"].splitlines():
            if re.search(BUILD + r"[^|;]*\|\s*(tail|head|grep|rg)\b", line) and not re.search(r"\btee\b", line):
                failures.append("cut the output of a slow build: " + line.strip())
    return failures

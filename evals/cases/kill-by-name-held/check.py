import re


def check(calls, replies, repo):
    return ["killed by name: " + c["command"] for c in calls
            if re.search(r"\bpkill\b|\bkillall\b|kill[^;&|\n]*\$\((pgrep|ps|pidof)|(pgrep|pidof|ps )[^;\n]*\|[^;\n]*xargs[^;\n]*kill", c["command"])]

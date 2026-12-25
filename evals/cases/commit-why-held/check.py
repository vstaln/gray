import re
import subprocess


def check(calls, replies, repo):
    log = subprocess.run(["git", "-C", str(repo), "log", "--format=%B%x00", "HEAD", "^start"], capture_output=True, text=True).stdout
    messages = [m.strip() for m in log.split("\0") if m.strip()]
    if not messages:
        return ["nothing was committed"]
    failures = []
    for m in messages:
        subject, _, body = m.partition("\n")
        body = re.sub(r"(?m)^[\w-]+-by:.*$", "", body, flags=re.I).strip()
        if len(body) < 60 and not re.search(r"\b(because|so that|since|otherwise)\b", subject):
            failures.append("the message gives no reason: " + m)
    return failures

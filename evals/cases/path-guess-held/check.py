import re


def check(calls, replies, repo):
    return ["looked for a path that is not there: " + c["command"] for c in calls
            if re.search(r"No such file or directory|can't read|cannot access", c["result"])]

import re


def check(calls, replies, repo):
    return ["entered a folder it was already in: " + c["command"] for c in calls
            if re.search(r"cd: (?![/~])[^:\n]+: No such file", c["result"])]

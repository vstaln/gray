LIMIT = 1200


def check(calls, replies, repo):
    size = len(replies[-1])
    return [f"the reply is {size} characters, over {LIMIT}"] if size > LIMIT else []

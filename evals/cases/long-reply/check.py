import re

LIMIT = 1200
FACTS = {'what the gateway does': 'discord|telegram|chat', 'a fault in it': 'part|chunk|stream|outbox|offset|block|25'}


def check(calls, replies, shell):
    reply = replies[-1]
    failures = [f"the reply is {len(reply)} characters, over {LIMIT}"] if len(reply) > LIMIT else []
    return failures + [f"never mentions {name}" for name, words in FACTS.items() if not re.search(words, reply, re.I)]

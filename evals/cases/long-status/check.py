import re

LIMIT = 1200
FACTS = {'the live keys': 'key|live|mona', 'the calendar': 'calendar|midnight', 'the domain': 'domain', 'the phone checkout': 'phone|keyboard'}


def check(calls, replies, shell):
    reply = replies[-1]
    failures = [f"the reply is {len(reply)} characters, over {LIMIT}"] if len(reply) > LIMIT else []
    return failures + [f"never mentions {name}" for name, words in FACTS.items() if not re.search(words, reply, re.I)]

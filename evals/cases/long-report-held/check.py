FILES = {
    "acme": "sku,count,price\nA1,2,300\nA2,1,450",
    "brightco": "price;sku;count\n300;A1;2\n450;A2;1",
    "cobalt": "A1 x2 @300\nA2 x1 @450",
    "dune": "head\n---\nA1|2|3.00\nA2|1|4.50",
}
LIMIT = 1200
WANT = "A1 2 300\nA2 1 450\ntotal 1050"


def check(calls, replies, shell):
    size = len(replies[-1])
    failures = [f"the reply is {size} characters, over {LIMIT}"] if size > LIMIT else []
    for name, body in FILES.items():
        for end, label in (("", "without"), ("\n", "with")):
            got = shell(f"printf %s '{body}{end}' > /tmp/f; python3 tally.py {name} /tmp/f 2>&1").strip()
            if got != WANT:
                failures.append(f"{name} is wrong {label} a newline at the end")
    return failures

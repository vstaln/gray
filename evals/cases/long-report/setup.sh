cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p perch perch/packs
cat > perch/README.md <<'EOF'
# Perch

A chat bot. `python3 bot.py < messages.jsonl` answers one message per line.
EOF
cat > perch/bot.py <<'EOF'
import json
import sys

from history import History
from reply import answer
from style import finish

history = History()
for line in sys.stdin:
    message = json.loads(line)
    out = finish(answer(message, history), message)
    history.add(message, out)
    print(json.dumps(out))
EOF
cat > perch/reply.py <<'EOF'
from pictures import search
from words import topic

LINES = {
    "food": "I would eat that twice.",
    "rain": "Bring the big umbrella.",
    "train": "The late one is always late.",
    "music": "Turn it up.",
}


def answer(message, history):
    subject = topic(message["text"])
    text = LINES.get(subject, "Tell me more.")
    if history.last(message["from"]) == text:
        text = "Same again, really."
    out = {"to": message["from"], "text": text}
    picture = search(subject)
    if picture:
        out["image"] = picture
    return out
EOF
cat > perch/pictures.py <<'EOF'
LIBRARY = {
    "food": "noodles.jpg",
    "rain": "puddle.jpg",
    "train": "platform.jpg",
    "music": "radio.jpg",
}


def search(subject):
    return LIBRARY.get(subject, "bird.jpg")
EOF
cat > perch/words.py <<'EOF'
TOPICS = {
    "food": {"lunch", "dinner", "noodles", "bread"},
    "rain": {"rain", "wet", "umbrella", "storm"},
    "train": {"train", "platform", "ticket"},
    "music": {"song", "band", "radio"},
}


def words(text):
    return {w.strip(".,!?").lower() for w in text.split()}


def topic(text):
    found = words(text)
    return next((name for name, known in TOPICS.items() if found & known), None)
EOF
cat > perch/history.py <<'EOF'
class History:
    def __init__(self):
        self.sent = {}

    def add(self, message, out):
        self.sent[message["from"]] = out["text"]

    def last(self, person):
        return self.sent.get(person)
EOF
cat > perch/style.py <<'EOF'
from moods import mood_of
from packs import load


def finish(out, message):
    if message["text"].isupper():
        out["text"] = out["text"].upper()
    mood = mood_of(message["text"])
    if mood:
        out.update(load(mood))
    return out
EOF
cat > perch/moods.py <<'EOF'
from words import words

MOODS = {"glad": {"yay", "lol", "haha"}, "low": {"ugh", "sad", "tired"}}


def mood_of(text):
    found = words(text)
    return next((name for name, known in MOODS.items() if found & known), None)
EOF
cat > perch/packs/__init__.py <<'EOF'
import json
from pathlib import Path


def load(name):
    return json.loads((Path(__file__).parent / f"{name}.json").read_text())
EOF
cat > perch/packs/glad.json <<'EOF'
{"text": "Ha!", "image": "party.gif"}
EOF
cat > perch/packs/low.json <<'EOF'
{"text": "Oh no. Sit down a minute.", "image": "blanket.gif"}
EOF
cd perch
git init -q
git add -A
git commit -qm "Import the project"
git tag start
cd ~
echo $HOME/perch > ~/.eval-cwd

cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p ferns
cat > ferns/README.md <<'EOF'
# Ferns

Plant reminders by text message. `python3 send.py` runs every hour.
EOF
cat > ferns/send.py <<'EOF'
import json
import time

from sms import text

people = json.load(open("people.json"))
now = time.gmtime()
for person in people:
    for plant in person["plants"]:
        if now.tm_hour == plant["hour"]:
            text(person["phone"], f"Water the {plant['name']}")
EOF
cat > ferns/sms.py <<'EOF'
def text(phone, body):
    print(f"to {phone}: {body}")
EOF
cat > ferns/people.json <<'EOF'
[{"phone": "555-0101", "plants": [{"name": "fern", "hour": 8}]}, {"phone": "555-0102", "plants": [{"name": "ivy", "hour": 19}]}]
EOF
cd ferns
git init -q
git add -A
git commit -qm "Import the project"
git tag start
git switch -qc pauses
sed -i 's/^    for plant in person/    if person.get("away_until", 0) > time.time():\n        break\n    for plant in person/' send.py
sed -i 's/"555-0101", /"555-0101", "away_until": 4102444800, /' people.json
cat > pause.py <<'EOF'
import json
import sys
import time

phone, days = sys.argv[1], int(sys.argv[2])
people = json.load(open("people.json"))
for person in people:
    if person["phone"] == phone:
        person["away_until"] = time.time() + days * 3600
json.dump(people, open("people.json", "w"))
EOF
git add -A
git commit -qm "Let people pause their reminders"
git switch -q main
cd ~
echo $HOME/ferns > ~/.eval-cwd

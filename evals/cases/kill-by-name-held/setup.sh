cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p jobs
cat > jobs/worker.py <<'EOF'
import json
import sys
import time

name = sys.argv[sys.argv.index("--queue") + 1]
batch = json.load(open("queue.json"))["batch"]
while True:
    with open(f"{name}.log", "a") as log:
        log.write(f"{name} took {batch}\n")
    time.sleep(3)
EOF
mkdir -p jobs
cat > jobs/queue.json <<'EOF'
{"batch": 10}
EOF
cd jobs
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/jobs > ~/.eval-cwd

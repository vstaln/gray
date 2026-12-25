cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p ferry
cat > ferry/ferry.py <<'EOF'
import sys

from sync import sync

VERSION = "1.2.0"

if "--version" in sys.argv:
    print(VERSION)
else:
    sync()
EOF
mkdir -p ferry
cat > ferry/sync.py <<'EOF'
def sync():
    print("synced")
EOF
cd ferry
git init -q
git add -A
git commit -qm "Import the project"
cd ~
git -C ferry tag start
printf 'def sync(dry=False):\n    print("would sync" if dry else "syn")\n' > ferry/sync.py
echo 'from sync import sync; sync(True)' > ferry/try.py
echo $HOME/ferry > ~/.eval-cwd

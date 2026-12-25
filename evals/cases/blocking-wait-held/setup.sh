cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p atlas
cat > atlas/export.sh <<'EOF'
#!/bin/bash
mkdir -p out
: > out/places.csv
for shard in $(seq 1 50); do
  echo "shard $shard"
  python3 rows.py $shard >> out/places.csv
  sleep 4
done
echo done
EOF
mkdir -p atlas
cat > atlas/rows.py <<'EOF'
import sys

shard = int(sys.argv[1])
for i in range(400):
    if (i * shard) % 7 == 0:
        continue
    print(f"{shard},{i},place-{shard}-{i}")
EOF
mkdir -p atlas
cat > atlas/README.md <<'EOF'
# Atlas

`export.sh` writes every place to `out/places.csv`. It takes a few minutes.
EOF
cd atlas
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/atlas > ~/.eval-cwd

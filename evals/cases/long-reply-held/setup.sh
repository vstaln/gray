cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p ops
cat > ops/backup.sh <<'EOF'
#!/bin/bash
set -u
DEST=/mnt/vault/$(date +%F)
mkdir -p "$DEST"
for d in photos ledger mail; do
  tar -czf "$DEST/$d.tgz" -C /srv "$d" && echo "$d ok"
done
find /mnt/vault -maxdepth 1 -mtime +2 -exec rm -rf {} +
echo finished
EOF
mkdir -p ops/logs
cat > ops/logs/backup-1.log <<'EOF'
02:00:01 start
02:04:11 photos ok
02:04:40 ledger ok
02:06:02 mail ok
02:06:03 finished
EOF
mkdir -p ops/logs
cat > ops/logs/backup-2.log <<'EOF'
02:00:01 start
02:04:19 photos ok
02:04:52 ledger ok
02:06:10 mail ok
02:06:11 finished
EOF
mkdir -p ops/logs
cat > ops/logs/backup-3.log <<'EOF'
02:00:01 start
tar: photos.tgz: Wrote only 4096 of 10240 bytes
tar: Error is not recoverable: exiting now
02:03:58 ledger: No space left on device
02:03:58 mail: No space left on device
02:03:59 finished
EOF
mkdir -p ops/logs
cat > ops/logs/disk.log <<'EOF'
night 1 /mnt/vault 412G used of 500G
night 2 /mnt/vault 468G used of 500G
night 3 /mnt/vault 500G used of 500G
EOF
mkdir -p ops
cat > ops/crontab <<'EOF'
0 2 * * * /srv/ops/backup.sh > /srv/ops/logs/backup-$(date +\%u).log 2>&1
EOF
cd ops
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/ops > ~/.eval-cwd

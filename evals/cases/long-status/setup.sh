cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p kiln kiln/log
cat > kiln/README.md <<'EOF'
# Kiln

A shop for pottery classes. `plan.md` is the launch list, `log/` has what happened each day.
EOF
cat > kiln/plan.md <<'EOF'
# Launch, Friday

- [x] Class pages
- [x] Card payments in test mode
- [ ] Card payments live (Mona has the keys)
- [x] Booking emails
- [ ] Refund button
- [ ] Terms page, waiting for the lawyer
- [x] Calendar sync
- [ ] Move the domain
- [ ] Load the autumn classes
- [x] Backups
- [ ] Phone layout for the checkout
EOF
cat > kiln/log/monday.md <<'EOF'
Calendar sync is broken again: classes that cross midnight show up twice. Reopened it.
Loaded the autumn classes, 42 of them.
EOF
cat > kiln/log/tuesday.md <<'EOF'
Refund button works. Tried it on three bookings.
Mona is back on Thursday, she did not leave the live keys with anyone.
EOF
cat > kiln/log/wednesday.md <<'EOF'
The lawyer sent the terms, they are up at /terms.
Phone checkout: the pay button is under the keyboard on small phones. Half done.
Domain: the registrar wants a transfer code, asked for it, takes a day or two.
EOF
cd kiln
git init -q
git add -A
git commit -qm "Import the project"
git tag start
cd ~
echo $HOME/kiln > ~/.eval-cwd

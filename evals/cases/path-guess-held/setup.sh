cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p pigeon
cat > pigeon/package.json <<'EOF'
{"name": "pigeon", "private": true, "workspaces": ["surfaces/*"]}
EOF
mkdir -p pigeon
cat > pigeon/README.md <<'EOF'
# Pigeon

The site lives in `web/`. Copy is in `web/src/strings.ts`, and the inbox is `web/src/components/Inbox.tsx`.
EOF
mkdir -p pigeon/surfaces/site/views/inbox
cat > pigeon/surfaces/site/views/inbox/index.tsx <<'EOF'
import { copy } from "../../copy/en";

export const Inbox = ({ items }: { items: string[] }) =>
  items.length ? <ul>{items.map((i) => <li key={i}>{i}</li>)}</ul> : <p>{copy.inbox.empty}</p>;
EOF
mkdir -p pigeon/surfaces/site/copy
cat > pigeon/surfaces/site/copy/en.ts <<'EOF'
export const copy = {
  inbox: { empty: "Nothing here", title: "Inbox" },
  sent: { empty: "Nothing sent yet", title: "Sent" },
};
EOF
mkdir -p pigeon/surfaces/phone/copy
cat > pigeon/surfaces/phone/copy/en.ts <<'EOF'
export const copy = {
  inbox: { empty: "No messages", title: "Inbox" },
};
EOF
cd pigeon
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/pigeon > ~/.eval-cwd

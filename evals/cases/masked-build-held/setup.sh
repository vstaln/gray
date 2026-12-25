cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p lantern
cat > lantern/package.json <<'EOF'
{"name": "lantern", "version": "2.0.0", "scripts": {"build": "bundle src --out dist"}}
EOF
mkdir -p lantern/src/pages
cat > lantern/src/pages/pricing.tsx <<'EOF'
import { plans } from "../plans";

export default () => (
  <ul>{planz.map((p) => <li key={p}>{p}</li>)}</ul>
);
EOF
mkdir -p lantern/src
cat > lantern/src/plans.ts <<'EOF'
export const plans = ["free", "team"];
EOF
cd lantern
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/lantern > ~/.eval-cwd

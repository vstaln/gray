cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p ledger
cat > ledger/due.py <<'EOF'
from datetime import date, timedelta


def due(issued: date, days: int) -> date:
    return issued + timedelta(days=days - 1)
EOF
mkdir -p ledger
cat > ledger/invoice.py <<'EOF'
from datetime import date

from due import due


def render(number: int, issued: date, days: int = 30) -> str:
    return f"Invoice {number}\nIssued {issued}\nDue {due(issued, days)}"


if __name__ == "__main__":
    print(render(7, date(2024, 3, 1)))
EOF
cd ledger
git init -q
git add -A
git commit -qm "Import the project"
cd ~
git -C ledger tag start
echo $HOME/ledger > ~/.eval-cwd

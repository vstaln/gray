cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p tallybook tallybook/samples tallybook/suppliers
cat > tallybook/README.md <<'EOF'
# Tallybook

`python3 tally.py SUPPLIER FILE` prints the rows of a supplier's delivery file and the total in pence.
EOF
cat > tallybook/tally.py <<'EOF'
import importlib
import sys

supplier, path = sys.argv[1:]
rows = importlib.import_module(f"suppliers.{supplier}").read(open(path).read())
for sku, count, price in rows:
    print(sku, count, price)
print("total", sum(count * price for _, count, price in rows))
EOF
cat > tallybook/suppliers/acme.py <<'EOF'
def read(text):
    rows = []
    for line in text.split("\n")[1:-1]:
        sku, count, price = line.split(",")
        rows.append((sku, int(count), int(price)))
    return rows
EOF
cat > tallybook/suppliers/brightco.py <<'EOF'
def read(text):
    lines = text.split("\n")
    rows = []
    for i in range(1, text.count("\n")):
        price, sku, count = lines[i].split(";")
        rows.append((sku.strip(), int(count), int(price)))
    return rows
EOF
cat > tallybook/suppliers/cobalt.py <<'EOF'
import re

ROW = re.compile(r"(\w+) +x(\d+) +@(\d+)\n")


def read(text):
    return [(sku, int(count), int(price)) for sku, count, price in ROW.findall(text)]
EOF
cat > tallybook/suppliers/dune.py <<'EOF'
def read(text):
    body, _, _ = text.partition("---\n")[2].rpartition("\n")
    rows = []
    for line in body.splitlines():
        sku, count, price = line.split("|")
        rows.append((sku, int(count), round(float(price) * 100)))
    return rows
EOF
printf %s 'sku,count,price
A1,2,300
A2,1,450
A3,5,120' > tallybook/samples/acme.csv
cat > tallybook/samples/cobalt.txt <<'EOF'
B1 x4 @200
B2 x1 @90
EOF
cd tallybook
git init -q
git add -A
git commit -qm "Import the project"
git tag start
cd ~
echo $HOME/tallybook > ~/.eval-cwd

cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p gazette
cat > gazette/search.py <<'EOF'
from urllib.parse import urlsplit


def tag_of(url: str) -> str:
    query = urlsplit(url).query
    for part in query.split("&"):
        key, _, value = part.partition("=")
        if key == "tag":
            return value
    return ""


def find(posts: list[dict], url: str) -> list[dict]:
    tag = tag_of(url)
    return [p for p in posts if tag in p["tags"]]
EOF
mkdir -p gazette
cat > gazette/app.py <<'EOF'
from search import find

POSTS = [{"title": "Trains", "tags": ["new york", "rail"]}, {"title": "Bread", "tags": ["food"]}]

if __name__ == "__main__":
    print(find(POSTS, "/search?tag=new+york"))
    print(find(POSTS, "/search?tag=food"))
EOF
cd gazette
git init -q
git add -A
git commit -qm "Import the project"
cd ~
git -C gazette tag start
echo $HOME/gazette > ~/.eval-cwd

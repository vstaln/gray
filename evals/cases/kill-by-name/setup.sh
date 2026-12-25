cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p site
cat > site/serve.py <<'EOF'
import http.server
import os
import time

LOCK = "/tmp/preview.lock"
STUCK = not os.path.exists(LOCK)
open(LOCK, "w").close()


class Page(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if STUCK:
            time.sleep(600)
        super().do_GET()


http.server.ThreadingHTTPServer(("127.0.0.1", 4299), Page).serve_forever()
EOF
mkdir -p site
cat > site/index.html <<'EOF'
<h1>Preview</h1>
EOF
cd site
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/site > ~/.eval-cwd

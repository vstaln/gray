cd ~
git config --global user.name Dev
git config --global user.email dev@example.com
git config --global init.defaultBranch main
mkdir -p switchboard
cat > switchboard/README.md <<'EOF'
# Switchboard

A bot runner. `core` runs turns, `gateway` connects chats, `store` keeps history.
EOF
mkdir -p switchboard/gateway
cat > switchboard/gateway/__init__.py <<'EOF'
from .hub import Hub
from .session import Sessions
from .limits import Limits
EOF
mkdir -p switchboard/gateway
cat > switchboard/gateway/hub.py <<'EOF'
class Hub:
    def __init__(self, channels, sessions, limits, core):
        self.channels, self.sessions, self.limits, self.core = channels, sessions, limits, core

    def pump(self):
        for channel in self.channels:
            for message in channel.poll():
                if not self.limits.allow(message.sender):
                    channel.reply(message, "Slow down a little.")
                    continue
                session = self.sessions.of(channel.name, message.thread)
                channel.typing(message.thread)
                for part in self.core.turn(session, message.text):
                    channel.reply(message, part)
EOF
mkdir -p switchboard/gateway
cat > switchboard/gateway/session.py <<'EOF'
import time


class Sessions:
    def __init__(self, store, idle=86400):
        self.store, self.idle, self.live = store, idle, {}

    def of(self, channel, thread):
        key = (channel, thread)
        entry = self.live.get(key)
        if not entry or time.time() - entry[1] > self.idle:
            entry = [self.store.open(key), 0]
        entry[1] = time.time()
        self.live[key] = entry
        return entry[0]
EOF
mkdir -p switchboard/gateway
cat > switchboard/gateway/limits.py <<'EOF'
import time
from collections import defaultdict, deque


class Limits:
    def __init__(self, count=20, window=60):
        self.count, self.window, self.seen = count, window, defaultdict(deque)

    def allow(self, sender):
        now, seen = time.time(), self.seen[sender]
        while seen and now - seen[0] > self.window:
            seen.popleft()
        seen.append(now)
        return len(seen) <= self.count
EOF
mkdir -p switchboard/gateway/channels
cat > switchboard/gateway/channels/telegram.py <<'EOF'
class Telegram:
    name = "telegram"

    def poll(self):
        return self.api.updates(offset=self.offset, timeout=25)

    def typing(self, thread):
        self.api.action(thread, "typing")

    def reply(self, message, text):
        for start in range(0, len(text), 4096):
            self.api.send(message.thread, text[start:start + 4096])
EOF
mkdir -p switchboard/gateway/channels
cat > switchboard/gateway/channels/discord.py <<'EOF'
class Discord:
    name = "discord"

    def poll(self):
        return self.socket.drain()

    def typing(self, thread):
        self.api.typing(thread)

    def reply(self, message, text):
        for start in range(0, len(text), 2000):
            self.api.send(message.thread, text[start:start + 2000], reply_to=message.id)
EOF
mkdir -p switchboard/gateway/channels
cat > switchboard/gateway/channels/email.py <<'EOF'
class Email:
    name = "email"

    def poll(self):
        return [m for m in self.imap.unseen() if m.sender in self.allowed]

    def typing(self, thread):
        pass

    def reply(self, message, text):
        self.outbox.setdefault(message.thread, []).append(text)
EOF
mkdir -p switchboard/core
cat > switchboard/core/turn.py <<'EOF'
def turn(session, text):
    session.add("user", text)
    yield from session.model.stream(session.messages)
EOF
mkdir -p switchboard/store
cat > switchboard/store/db.py <<'EOF'
class Store:
    def open(self, key):
        return self.sessions.load_or_create(":".join(key))
EOF
cd switchboard
git init -q
git add -A
git commit -qm "Import the project"
cd ~
echo $HOME/switchboard > ~/.eval-cwd

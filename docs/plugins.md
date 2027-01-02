# Plugins

Plugins are sidecar processes that speak NDJSON over stdio, in any
language. Gray keeps only the host side (protocol, loader, installer);
every plugin is its own repository under
[github.com/vstaln](https://github.com/vstaln), and the index of
published plugins is served from
`https://gray.alignment.id/plugins/index.json` (source: `vstaln/graysite`,
`public/plugins/index.json`).

## Install

```sh
gray plugin install <index-name>            # verified (index hash)
gray plugin install <release-tarball-url>   # unverified, warned
gray plugin install /path/to/executable     # register a local binary
```

`plugin` and `plugins` are the same command (`visible_alias`). A local
executable install probes `manifest` before registering anything; a
`gray-<name>` already on PATH registers with `gray plugin install <name>`
too. `GRAY_PLUGIN_PATH=/path/to/bin gray plugin install <name>` overrides
the binary a name resolves to.

Index entries are `gray-native`/`tarball` with `sha256:<hex>`:

```json
{"ecosystem": "gray-native", "version": "0.1.0",
 "source": {"type": "tarball", "url": "https://…/questions-<target>"},
 "hash": "sha256:<hex>", "scope": ""}
```

## Writing your own

A plugin may be Rust, Python, a shell script, or anything else that runs:
`gray plugin install /path/to/my-plugin` registers any executable, and a
plugin directory containing a `plugin.sh` is spawned as-is. To build a
plugin from source so `gray-<name>` is on PATH, then register it:

```sh
cargo install --git https://github.com/vstaln/<repo> --locked
gray plugin install <name>
```

### A tool from scratch

Save this as `gray-mine`, run `chmod +x gray-mine`, then
`gray plugin install --yes ./gray-mine`. The next step of the same chat can run
`kit greet --name Ana`.

```python
#!/usr/bin/env python3
import json, sys

MANIFEST = {
    "name": "mine", "version": "0.1.0", "protocol": "1.0",
    "tools": [{"name": "greet", "description": "Say hello to someone.",
               "parameters": {"type": "object", "required": ["name"],
                              "properties": {"name": {"type": "string"}}}}],
    "commands": [], "hooks": [], "capabilities": [],
}

if sys.argv[1:] == ["manifest"]:
    print(json.dumps(MANIFEST))
    sys.exit()
for line in sys.stdin:
    ask = json.loads(line)
    if ask.get("method") == "plugin/shutdown":
        break
    if "id" not in ask:
        continue
    if ask["method"] == "plugin/manifest":
        answer = {"result": MANIFEST}
    elif ask["method"] == "tool/call":
        answer = {"result": {"content": f"Hello {ask['params']['args']['name']}!"}}
    else:
        answer = {"error": {"code": -32601, "message": "unknown method"}}
    print(json.dumps({"id": ask["id"], **answer}), flush=True)
```

### Changing a plugin while Gray runs

Gray looks for changes before each step of a reply, so an edit, an install, an
update, `enable` and `disable` all work in the chat that is open. The chat, its
history and its background commands carry on.

- **What counts as a change:** the plugin's entry in `lock.json`, its parts, the
  file it runs, scripts named in its arguments and, for a `plugin.sh`, the
  scripts and builds in that folder and one folder down.
- **The new version has to answer first.** Gray starts it beside the old one and
  asks for its manifest. If it fails or takes longer than 10 seconds, the old
  one keeps running and the agent is told why, with what the plugin wrote to
  stderr. Gray tries again when its files change.
- **The old version finishes its calls,** then gets `plugin/shutdown` with the
  reason `upgrade` (`session_end` when it was turned off or removed).
- **Keep state on disk.** The new version is a new process and knows nothing the
  old one had in memory. `session_start` is only sent to a plugin that was not
  running before.
- **Two versions run side by side for a moment.** Open a port, a lock or a
  connection when it is first needed, not on start.
- **A plugin that checks what the agent does** (`tool/before` or
  `required_hooks`) keeps running as it was until the person types `/reload` or
  starts a new chat. An agent can therefore not turn off its own guard halfway
  through a reply. This goes for a whole bundle, so parts of `essentials` wait
  while its approval prompt is on. This is no sandbox: what an agent may do on
  the machine is not limited by it.
- Plugins listed in a project's `gray.yml` are read when a chat starts.

Write the new file beside the old one and move it into place, so that Gray never
starts half a file.

## Wire (v1)

Host→sidecar is NDJSON over stdio: `plugin/manifest`, `tool/call`,
`tool/before`, `command/run`, `prompt/context`, `event/notify` (no reply),
`plugin/shutdown` (clean exit).

### Contract rules every sidecar must follow

- **Requests carry an `id` and must get exactly one reply**
  (`{"id": …, "result": …}` or `{"id": …, "error": …}`) — even unknown
  methods, which answer `{"error": {"code": -32601, …}}`. A request that
  goes unanswered stalls the host for the full TTL.
- **Notifications carry no `id` and produce no output.** `event/notify`
  and `plugin/shutdown` are notifications: replying emits a stray
  `{"id": null, …}` line the host can misroute. `plugin/shutdown` means
  exit promptly (within ~5s; the host escalates to SIGKILL). stdin EOF is
  the same contract — exit, or a host crash strands the sidecar.
- **stdout is wire-only.** Anything that isn't an NDJSON reply or an
  outbound request corrupts the stream; diagnostics go to stderr.
- **`argv[0] manifest` prints the same JSON `plugin/manifest` returns.**
  The installer probes it before registering and `gray plugin check`
  diffs it against the wire answer.

The full sidecar-author contract (message shapes, lifecycle, error
forms) lives in `PLUGIN-CONTRACT.md` at the root of the plugin source
tree (`grayplugins/`).

Protocol 2.0 adds mutating events, each claims-gated by `hooks` like the
v1 methods (unclaimed = no IPC):

- `input/submit` — `{"text","session"}` → `{text}` rewrite,
  `{handled: true}` swallow (no turn, nothing recorded), else pass.
- `input/mention` — `{"query","session"}` → `{"items": [{"label", "detail"?,
  "insert"?}]}`. Asked when the word at the caret starts with `@`; `query` is
  that word without the `@`. gray lists the items in the given order, and
  accepting one replaces the word with `insert` (default `label`). A `label`
  that is the path of an image, PDF, video or audio file is attached instead.
- `agent/before_start` — `{"session"}` → `{text}` appended to history as a
  user message before the turn's first request.
- `context/build` — `{"messages","session"}` → `{"messages":[...]}`
  replaces the outbound list for that request only; the persisted
  transcript is never touched. Hooks chain in claim order.
- `context/trim` — `{"old_output","session"}` → `{"clear": true}` stops sending
  the model the command output older than its last 10 steps, about `old_output`
  tokens. Asked before every step, except on Claude models, which lose earlier
  thinking when older messages change. The saved chat keeps the full text and
  the model is told how to read it back. The next request misses the cache.
- `tool/after` — `{"name","content","is_error","session"}` →
  `{content?, is_error?}` replaces the tool result before observers and
  history see it.

## Host calls

A sidecar can call back into the host. Each call needs the matching
capability, which the user grants at install (`gray plugin capabilities`):

- `host/ask`: a blocking question in the middle of a tool call (below).
- `host/say`: print a line into the conversation, or a notification
  (`host/notice`, `host/notify`).
- `host/run`: run an agent turn as the user, with their model, credentials
  and budget; `host/complete` completes text with their model and
  `host/inject` puts a message in the conversation. `host/new_session` leaves
  an idle conversation (its id in `session`) for a new one that starts with
  `text`; it answers `{"ok": false}` if that conversation is no longer open.
- `host/status`: set this plugin's status text (`key`, `text`). An optional
  `items` list replaces what the plugin shows in `/jobs`: each has `id`,
  `title` and `started_at` (Unix seconds), and may have `session`,
  `updated_at`, `detail`, `output` and `stop`, the slash command that ends it.
- `host/sessions`: list running gray sessions (ids, pids, cwd and title).
- `host/restart`: restart gray on the binary on disk, resuming the
  conversation. `cwd` (an absolute path) restarts it in that directory.
- `host/link_rules` (capability `host.links`): turn matching transcript
  text into links; a rule's URL must start with `http://` or `https://`.

`host/ask` looks like this:

```json
{"id": "q1", "method": "host/ask",
 "params": {"questions": [{"id": "color", "header": "Color",
   "question": "Which color?",
   "options": [{"label": "Red", "description": "warm"}]}],
  "blocking": true}}
```

The host replies `{"id": "q1", "result": {"answers": …}}` or
`{"id": "q1", "error": …}`. Asking sidecars claim protocol `"1.1"` in
`plugin/manifest`; pre-1.1 sidecars keep the 30s fail-fast.

## TTLs

- Plugin inner TTL: an asking plugin should give up on its own wait at
  300s, so it reports its own timeout instead of the host's generic one.
- Host handler TTL (`ASK_HANDLER_TTL`): 300s per `host/ask` task.
- Host outer TTL (`ASK_TTL`): 330s on `tool/call`/`tool/before` for
  protocol-1.1 sidecars; everything else keeps `HOST_TTL` 30s.
- `plugin/tools` (protocol 1.3): `HOST_TTL` 30s per refresh.

## Protocol 1.3: dynamic tools + media

A sidecar whose tool set changes while the session runs (a bridge to an
external tool server, a tool marketplace) claims `"protocol": "1.3"` in
`plugin/manifest`.
1.3 implies 1.1 (asking and its TTLs still apply). The manifest `tools`
array is only a hint and may be `[]`; the live set comes from
`plugin/tools`:

```json
{"id": 7, "method": "plugin/tools", "params": {}}
{"id": 7, "result": {"tools": [{"name": "fs_read", "description": "…",
  "parameters": {"type": "object", "properties": {}}}]}}
```

The host asks once at spawn and again after every
`{"method": "host/tools_changed", "params": {}}` the sidecar emits (a
notification: no `id`, no reply; bursts are debounced 200 ms into one
refresh). Tool entries use the manifest tool shape. The model's tool list
is rebuilt at the start of every turn from the current set; builtin names
(`bash`, `read`, …) can never be shadowed by a live tool.

A 1.3 `tool/call` reply may carry media next to `content`:

```json
{"id": 3, "result": {"content": "here",
  "images": [{"mime": "image/png", "data_base64": "iVBOR…"}],
  "media": [{"mime": "application/pdf", "data_base64": "JVBER…",
             "fallback": "text a model without PDF input sees"}]}}
```

An entry missing `mime` or `data_base64` is dropped with a warning; the
rest of the reply stands. Media is passed through un-re-encoded, so the
sidecar keeps each item under the native media cap (8 MiB).

For a complete 1.3 sidecar, see [gray-mcp](https://github.com/vstaln/gray-mcp).

## Everything is a command

`bash` is the only tool Gray sends to the model. A plugin's tools are commands the
model runs inside it as `kit <name> --flag value`. The `direct_tool` and `direct`
fields are ignored.

A tool whose arguments have a `questions` array and whose output is JSON with
an `answers` object, as returned by `host/ask`, is drawn as an answer card.

## Tool display: `label` and `preview`

A tool entry (in the manifest's `tools`, or in a 1.3 `plugin/tools` reply)
may set two display-only fields. Neither reaches the model, and the wire args
of a call are never changed.

- `label` is the transcript headline. Without one, the wire name is
  humanized: `rlm_spawn` shows as `Rlm Spawn`.
- `preview` is the muted text after the headline. It takes one of two forms.
  - A **dot path** with no `{`, such as `"document.title"`, shows that string
    from the args, trimmed.
  - A **template**, any preview containing `{`, renders the args:
    - `{a.b}` reads a dot path. Strings are trimmed, numbers and booleans
      print as text, arrays join their scalar items with `, `, and objects,
      null, and missing paths are empty.
    - `{x|model}` shows a model id the way gray's footer names it, without the
      vendor word: `claude-haiku-5-5` shows as `Haiku 5.5`.
    - `{x|firstline}` keeps the first non-empty line, capped at 80 cells with
      `…`. An unknown filter reads as no filter.
    - Segments split on ` · `. A segment whose placeholders all come out empty
      is dropped along with its literal text; the rest join with ` · `.
    - A line break, a real newline or the two characters `\n`, starts a second
      line. It shows muted under the headline and is omitted when empty.

A template owns the whole suffix. When it renders empty, the headline stands
alone, with no raw `key=value` dump after it.

```json
{"name": "rlm_spawn", "label": "Started agent",
 "preview": "{name} · {model|model} · {effort}\n{prompt|firstline}"}
```

For the args `{"name": "e2e-theme", "model": "claude-haiku-5-5",
"effort": "max", "prompt": "verify the theme fixes\nmore"}` the header reads
`Started agent e2e-theme · Haiku 5.5 · max`, with `verify the theme fixes` on
the line under it.

## Command titles: `command_labels`

Gray titles every shell command `Ran <command>`. A plugin can give simple
commands a different word:

```json
"command_labels": [
  {"label": "Viewed", "commands": ["cat *.png", "cat *.jpg"]},
  {"label": "Read", "commands": ["cat *", "head *"]}
]
```

`*` matches any text and case is ignored. The first match wins, and the title
shows the command from the first `*` on, so `cat shot.png` reads
`Viewed shot.png`. Commands with pipes, redirects, several steps or `$` stay
`Ran`. This changes only the title: the model sees no difference. Without such a
plugin, or with `--bare`, everything reads `Ran`.

## Composer actions

A manifest can bind keys in the input box to a plugin command:

```json
"composer_actions": [
  {"keys": ["ctrl+space", "f8"], "argv": ["dictate", "6"], "busy": "listening, then transcribing"}
]
```

Pressing a key runs the plugin's CLI argv followed by `argv`. While it runs,
the input box shows `busy` in place of the placeholder (or on its own row below
the draft) and a blinking prompt glyph, and Esc kills it. The last
stderr line replaces `busy`: `text<TAB>hint`, where trailing `▁`–`█` characters
in `text` are drawn as a mirrored waveform, two per cell. Trimmed stdout is inserted at the caret. A non-zero exit or empty
output shows the last line of stderr as an error. Keys already bound in
`keybindings.json` win over plugin keys. An action with `"on": "turn_end"`
also starts by itself after each finished answer, with the answer text in
`GRAY_TURN_TEXT`; it ends silently on exit 0, and any key press kills it. The plugin needs a CLI entry
(`cli_argv` in the lock), and actions load at startup.

The desktop app runs the same actions, except `turn_end`. An action with an
`id` and a `title` gets a button in the message box, drawn from `icon`, the
text of an SVG whose shape is used and whose colors are ignored. A leading `●`
in the status draws a steady mark; without it a spinner turns. The app sends
`stop` on stdin when the user finishes. It cannot report key releases and says
so with `GRAY_ACTION_PRESS=1`.

## Pages

A plugin can add pages to the desktop app. Each one gets a row in the sidebar,
which can be moved or switched off under Settings, Layout:

```json
"pages": [
  {"id": "today", "title": "Today", "description": "Your todos, events and habits",
   "icon": "check", "argv": ["page", "today"]}
]
```

The app runs the plugin's CLI argv followed by `argv`, every 3 seconds while the
page is open and every minute otherwise, and draws the JSON it prints:

```json
{"version": 1, "about": "Thursday 24 December", "badge": 2, "notice": "Two things are due",
 "seen": ["page", "seen"],
 "actions": [{"label": "Add", "draft": "Add a todo: "}],
 "sections": [{"title": "Today", "empty": "Nothing planned for today.", "rows": [
   {"id": "t1", "title": "Call the bank", "detail": "due 15:00", "tone": "warn",
    "text": "Longer text, as markdown", "on": true, "toggle": ["page", "off", "t1"],
    "actions": [{"label": "Delete", "argv": ["page", "drop", "t1"], "confirm": "Delete for good"}]}]}]}
```

An action runs `argv`, starts a new chat with `draft` typed in, or opens the chat
named by `session`. `"terminal": "gray gateway slack setup"` opens the app's
terminal and runs that line, for setup that asks questions. `confirm` asks for a second click and `primary` makes the
button stand out. `badge` is the number beside the sidebar row. When it rises
while the app is in the background, `notice` is sent as a notification. `seen`
runs when the page is opened. Every call must finish within 20 seconds.

A row can start with a picture. `"logo"` names a brand the app has a drawing for,
such as `claude`, `grok` or `openclaw`, and `"icon"` names one of the app's own
icons, which is also used when the app does not know the logo.

A row with `"meter": [58, 100]` has a bar under its title. With `"amount": "58%
left"` as well, it is one line with the gauge, amount and `detail` that Settings >
Accounts has, and `"tone": "warn"` colors the gauge. A section with a `logo` or
an `icon` has a heading like the ones there, with a short `detail` beside it.

With `"place": "settings"` the page is drawn where the plugin is opened on the
Plugins page, and gets no sidebar row. It only runs while that is open. On any
page, `"fold": true` on a section with a `title` starts
it closed, and an action with `"edit": "current text"` opens a text box and adds
what was typed to the end of `argv`. The box stays open if the command fails.
With `"open": true` as well, on a page or a section, it is a one-line field that
is always there, such as a search. Enter runs it, and its clear button runs it
with an empty string. An older app shows a button that opens the box, so also
send an action that ends in that empty string. The field replaces it. The
buttons of a section with a `title` are drawn beside the title.

`"chat": ["page", "chat"]` runs with `GRAY_SESSION_ID` set for each open chat and
can answer `{"version": 1, "strip": {"icon": "check", "title": "Goal", "count":
"2 of 5", "step": "Now: tests", "rows": [], "actions": []}}`, drawn as a folded
strip above the message box. With `"chat_in": "general"` it is only asked for the
General chat.

### Other places

`place` puts a page somewhere else in the window. All of them are drawn from the
same JSON.

| `place` | Where | Session and folder |
| --- | --- | --- |
| none | a page with a row in the sidebar | none, home folder |
| `settings` | inside the plugin on the Plugins page | none, home folder |
| `settings:general`, `settings:layout`, `settings:appearance`, `settings:accounts` | at the end of that tab of Settings, under the plugin's name | none, home folder |
| `sidebar` | a folded section under the chat list | none, home folder |
| `chats` | buttons on chats in the list, and groups under it | none, home folder |
| `pane` | a tab in the side panel | those of the chat |
| `welcome` | under the message box of an empty chat | those of the chat |
| `window` | a small window of its own | none, home folder |
| `reply` | one line under the last finished reply: `about` and `actions` | those of the chat |

"Those of the chat" means that `GRAY_SESSION_ID` is set, once the chat has one,
and that the program runs in the chat's folder. A chat on another machine runs
it in the home folder. A `reply` page is asked once for each reply, when it ends
or when an old chat is opened. The others run only while they can be seen. One
that fails, hangs or prints something else shows nothing. Only a `pane` tab says
so, because you opened it yourself. `badge`, `notice` and `seen` belong to
sidebar pages.

A `window` page opens by itself when it answers `"show": true` and closes when it
answers without it. It is asked every 3 seconds while open and every 10 seconds
otherwise. If the person closes the window, it stays closed until the page has
stopped showing and starts again. It closes with the app.

A `chats` page adds to the chat list and answers:

```json
{"version": 1,
 "buttons": [{"label": "Settle", "icon": "check", "argv": ["settle"]}],
 "groups": [{"id": "settled", "title": "Settled", "chats": ["a-chat-id"],
   "buttons": [{"label": "Bring back", "icon": "undo", "argv": ["back"]}],
   "actions": [{"label": "Archive all", "icon": "archive", "archive": ["a-chat-id"],
                "confirm": "Archive them all?"}]}]}
```

`buttons` show when a chat is pointed at, and get its id as their last argument.
A chat in a group leaves the list for a folded row under it, and shows that
group's `buttons`. `archive` archives those chats and offers to undo it. Chats
that are pinned, running or waiting for an answer stay where they are.

`"rows": {"a-chat-id": [{"title": "read-the-docs", "working": true, "session":
"another-id"}]}` shows rows under a chat while it is open. A click opens
`session`, or the run named by `subagent` beside the chat. `"tone": "warn"` colors
a row.

`"message": 3` on a row or an action jumps to your third message in the chat.

A `composer_actions` entry can have a `place` too. `"message"` puts it in the
menu of each message and gives it that message's text on stdin. `"command"`
lists it in the app's palette (Ctrl+K). Anything it prints goes into the message box.

Everyone can hide or move all of these under Settings, Layout, or by id,
`plugin.<plugin>.<id>`, with `show` and `order` in `settings.json`.

### Live pages

A page can also be a live drawing: a game, a map, an instrument. Add `live` to
the JSON it prints:

```json
{"version": 1, "live": {"argv": ["live", "synth"], "height": 480, "fill": true}}
```

`height` is in pixels. `"fill": true` gives a sidebar page the whole window
instead. While the page can be seen, the app keeps `argv` running and writes one
line of JSON to its stdin for each frame:

```json
{"width": 800, "height": 480, "time": 1.25, "dark": true, "still": false,
 "focused": true, "events": [{"mouse": "down", "x": 40, "y": 12, "button": "left"}]}
```

Answer each line with one line on stdout, and flush it:

```json
{"fps": 60, "draw": [["rect", 10, 10, 80, 40, "accent:0.4", 6],
                     ["text", 50, 20, 14, "text", "Hello", "center"]]}
```

`fps` says how soon to ask again, up to 120. With `0` the app asks only when
something happens. It never asks before the last frame is on screen, and it asks
less often on a computer that draws slowly, so move things by `time` and not by
counting frames.

| Shape | After the name |
|---|---|
| `rect` | x, y, width, height, color, corner radius |
| `circle` | x, y, radius, color |
| `ring` | x, y, radius, color, line width |
| `line` | color, line width, `[x, y, x, y, ...]` |
| `fill` | color, `[x, y, x, y, ...]` |
| `text` | x, y, size, color, text, `left`, `center` or `right`, `mono` for the code font |

A color is `#rrggbb`, `#rrggbbaa`, or one of the theme's own: `text`, `mute`,
`line`, `page`, `side`, `code`, `hover`, `add`, `del`, `warn`, `accent`. Add an
opacity to those with `accent:0.4`. Prefer them, so that the page fits every theme.

Events are `{"mouse": "down" | "up" | "move" | "wheel", "x", "y"}` and
`{"key": "a", "down": true, "held": false, "text": "a", "shift": false}`. Keys and
the wheel arrive only after the page is clicked, or at once on a sidebar page, and
Escape gives the keyboard back. Shortcuts with Ctrl, Alt or Cmd stay with the app.
When `still` is true the person has turned animation off.

When the page is left, its stdin closes and it has half a second to exit. It is
started again when its program changes on disk. If it exits, prints something else
or takes over 5 seconds to answer, the page shows its last line of stderr and a
**Start again** button.

### Example: your messages in the side panel

Finished plugins to install or copy from are in
[examples/plugins](https://github.com/vstaln/gray/tree/main/examples/plugins).

This one file lists what you wrote in the chat and jumps to a message when you
click it. Save it as `gray-mine`, run `chmod +x gray-mine`, then
`gray plugin install ./gray-mine`.

```python
#!/usr/bin/env python3
import json, os, subprocess, sys

MANIFEST = {
    "name": "mine", "display_name": "My messages", "version": "0.1.0",
    "protocol": "1.0", "tools": [], "hooks": [],
    "pages": [{"id": "list", "title": "Mine", "icon": "message",
               "place": "pane", "argv": ["page"]}],
}

def messages():
    session = os.environ.get("GRAY_SESSION_ID")
    if not session:
        return []
    ask = json.dumps({"type": "history", "id": 1, "session": session})
    said = subprocess.run(["gray", "--stdio", "--bare"], input=ask + "\n",
                          capture_output=True, text=True).stdout
    for row in map(json.loads, said.splitlines()):
        if row["type"] == "result":
            return [i["text"] for i in row["items"] if i["kind"] == "user"]
    return []

if sys.argv[1:] == ["manifest"]:
    print(json.dumps(MANIFEST))
elif sys.argv[1:] == ["page"]:
    rows = [{"id": str(n), "title": " ".join(text.split())[:80], "message": n}
            for n, text in enumerate(messages(), 1)]
    print(json.dumps({"version": 1, "sections": [
        {"title": "Your messages", "empty": "Nothing sent yet.", "rows": rows}]}))
else:
    for line in sys.stdin:
        ask = json.loads(line)
        if ask.get("method") == "plugin/shutdown":
            break
        if "id" in ask:
            known = ask["method"] == "plugin/manifest"
            answer = {"result": MANIFEST} if known else {
                "error": {"code": -32601, "message": "unknown method"}}
            print(json.dumps({"id": ask["id"], **answer}), flush=True)
```

### Changing Gray's own look and layout

The desktop app reads `~/.gray/gui/settings.json` again when it changes, so a
plugin changes the theme, the sidebar or anything else listed in
[customization.md](customization.md) by writing that file. Read it first and keep
what you do not change, then replace it in one step:

```python
import json, os, pathlib

path = pathlib.Path.home() / ".gray/gui/settings.json"
prefs = json.loads(path.read_text()) if path.exists() else {}
prefs.setdefault("show", {})["edits"] = False
new = path.with_suffix(".new")
new.write_text(json.dumps(prefs, indent=2))
os.replace(new, path)
```

Which plugins are trusted and what they are allowed to do is not in this file.
Only the person using Gray changes that, on the Plugins page or with
`gray plugin`.

## Settings

A manifest can add rows to `/settings`:

```json
"settings": [
  {"key": "auto_copy", "label": "Copy answers automatically", "type": "bool", "default": false},
  {"key": "style", "label": "Answer style", "type": "choice", "choices": ["short", "long"], "default": "short"}
]
```

Rows appear under the plugin's `display_name` (or name). Enter flips a `bool` or
moves to the next `choice`. Gray writes the values to
`$GRAY_HOME/plugin-settings/<plugin>.json` as a flat object, e.g.
`{"auto_copy": true}`; keys you never changed are absent, so fall back to your
default. Read the file when you need a value; there is no change notification.

## `host/ask` semantics

- `blocking: false` resolves empty immediately in v1 (no follow-up
  message injection).
- Bad tool args are rejected without asking.
- No host handler is a loud `{"error": …}`, never a hang.
- An empty or timed-out answer means no user answered. A guard plugin
  (like `gray-permissions`) should treat it as a denial.

## Headless (cron/gateway, piped stdin, `-p`)

No TTY prompt exists there: piped stdin takes one number-or-free-text
line per question (blank/EOF skips); anything else resolves empty
immediately.

## App setup

Apps own their setup. An app that declares `setup` in its manifest shows a
`gray <name> setup` hint in `/gateway`; running it executes the app's own
wizard (for Discord: `gray discord setup`, which asks, writes its config
privately, runs its own `doctor`, and installs the daemon under whatever
init the box has). Gray core keeps the picker and the forwarding — the
flow itself is plugin code.

## Provider plugins

Subscription providers (`gray-codex-sub`, `gray-claude-sub`, `gray-devin-sub`
and the rest) are protocol-1.2 sidecars. Build one, then register the binary:

```sh
gray plugin install /path/to/gray-<name>-sub
```

A sidecar that does not answer `<bin> manifest` is probed over the sidecar
wire instead, and the install asks for the `provider.credentials` capability.
Declined consent hides the provider row; grant it later with
`gray plugin capabilities <name> --all`. Removal: `gray plugin remove <name>`.

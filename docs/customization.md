# Customization

Everything here is plain files under `~/.gray` or the project, no code. Plugins cover the rest: `gray plugin docs`
prints how to write one, and a plugin you write or change works in the same chat, from the next step on.
`gray --dump-customization` prints this guide.

| To change | Edit | Applies |
| --- | --- | --- |
| how the desktop app looks, and which parts of it are shown | `~/.gray/gui/settings.json` | within about a second |
| colors, in the app and the terminal | `~/.gray/themes/<name>.json` | app: about a second; terminal: `/reload` |
| the app's icons | `~/.gray/gui/icons/<name>.svg` | about a second |
| shortcuts in the app | `keys` in `~/.gray/gui/settings.json` | about a second |
| shortcuts in the terminal | `~/.gray/keybindings.json` | `/reload` |
| the terminal's status line | `status_line` in `~/.gray/config.json` | `/reload` |
| your own `/commands` | `~/.gray/prompts/<name>.md` | `/reload` |
| what Gray is told in every chat | `~/.gray/AGENTS.md` | new chats |
| what Gray is told in one project | `AGENTS.md` in that project | next message |
| features | `gray plugin list`, `gray plugin parts essentials`, `gray plugin disable essentials/<part>` | next step of the same chat, or `/reload` while the plugin checks commands |
| a new tool, `/command`, hook or page | a plugin: `gray plugin docs`, then `gray plugin install ./my-plugin` | next step of the same chat |

Read a file before changing it, change only the keys you need and keep the rest.

### How far it goes

| Wanted | How |
| --- | --- |
| another look: colors, fonts, sizes, spacing, corners, icons, a picture | files below, no restart |
| a part hidden, or the parts of the message box and the lines around it in another order | `show` and `order` in `settings.json` |
| the sidebar or the side panel on the other side, other sidebar entries | `sidebar` and `pane` in `settings.json` |
| a new sidebar page or section, a tab in the side panel, something under an empty chat or a reply, a section in Settings, a strip above the message box | a plugin: `pages` in its manifest, with a `place` |
| a button in the message box, an entry in a message's menu or the palette, a setting | a plugin: `composer_actions` and `settings` in its manifest |
| a completely custom web, React, Vite, or 3D Three.js/WebGPU interface running alongside Gray | `gray serve web` (or **Settings -> General -> Custom frontend** in the app); see `docs/custom-frontends.md` |
| anything else in the native GPUI window: a new kind of control, another message layout, moving the tabs | not possible from files or plugins; it means changing Gray's source, which is Rust with GPUI |

The window is not a web page, so there is no CSS, HTML or JavaScript to add. A
plugin page is drawn by Gray from JSON made of sections, rows, buttons,
checkboxes and meters. Say so when a request falls in the last row, and offer
the nearest thing that is possible.

## User themes

`~/.gray/themes/<name>.json`, picked with `/theme <name>` from the
`themes` plugin
(saved as `"theme"` in `config.json`; `GRAY_THEME` overrides per run).
Gray ships one palette and no other built-ins; a theme overrides
only the roles it names (the `UiTheme` roles in `crates/gray/src/theme.rs`).
Colors: `#rrggbb`, `#rgb`, ANSI names, 0-255 indexes, `default` (the
terminal's own color), or names from a `vars` map. `/theme new <name>`
writes the current palette as a starting point; `/theme reload` re-reads
the active file. Lines already in the transcript keep the colors they
were drawn with.

## Prompt templates

`prompts/*.md` become `/name`. Pi's placeholder
syntax (`$1`, `$@`, `$ARGUMENTS`, `${1:-default}`, `${@:2}`, `${@:2:1}`);
a body without placeholders gets the arguments appended. Searched:
project `.gray/prompts`, `.pi/prompts`, `.claude/commands` (cwd up to
the git root), then `~/.gray/prompts`, `~/.pi/agent/prompts`,
`~/.claude/commands`. First name wins; built-ins always win; a template
shadows a plugin command of the same name.

## Keybindings

`~/.gray/keybindings.json` uses pi's file format and
ids (`tui.editor.cursorWordLeft`, `tui.input.submit`, `app.interrupt`,
`app.exit`, …), so a pi `keybindings.json` mostly works as is: a value
(string or list) replaces that action's defaults, `[]` unbinds, pi ids
Gray doesn't implement are skipped quietly. Gray adds slash-command
bindings: `"/compact": "ctrl+shift+k"`. Ctrl+C always keeps clearing /
cancelling. `/find <text>` searches the open conversation in the terminal, and
`/cd <folder>` moves the chat to another folder (no argument shows the current
one). Every editor and mid-turn key goes through one table
(`crates/gray/src/keymap.rs`); `/hotkeys` (from the `quality-of-life`
plugin) lists the live bindings, and `/reload` re-reads the file.

## The GUI

Everything in this section is the desktop window. None of it exists in the
terminal: there Ctrl+K deletes to the end of the line, and there is no palette,
sidebar or side panel. The terminal's own settings are the sections above.

`~/.gray/gui/settings.json` holds only what differs from the defaults. The
Settings page (Ctrl+,) writes it, and edits made by hand apply within about a
second. A bad value is ignored and the rest still applies; if the whole file
cannot be read, the window keeps its last settings, says so and leaves the file
alone.

```json
{
  "home": "new",
  "mode": "dark",
  "dark_theme": "kanso",
  "light_theme": "Catppuccin",
  "light_colors": { "Catppuccin": { "accent": "#1e66f5", "side": "#ffffff" } },
  "text_font": "Gray Serif",
  "text_size": 15,
  "code_font": "JetBrains Mono",
  "code_size": 13,
  "width": "wide",
  "question": "headline",
  "density": "normal",
  "corners": 0,
  "lines": false,
  "tools": "listed",
  "sidebar": {
    "side": "left",
    "items": ["new", "search", "/compact"],
    "group": "project",
    "icons": true
  },
  "pane": { "side": "right", "follow": true },
  "order": { "message_box": ["model", "effort", "attach"] },
  "keys": { "new": "ctrl-shift-n", "/compact": "ctrl-shift-k", "quit": null }
}
```

| Key | Values | Default |
| --- | --- | --- |
| `home` | what Gray opens on: `new`, `last` | `new` |
| `question` | your messages as a `bubble` or a `headline` | `bubble` |
| `recall` | whose messages Up and Down go through in an empty message box: this `chat` or `all` chats | `chat` |
| `density` | `compact`, `normal`, `roomy`; scales gaps and row heights | `normal` |
| `corners` | corner radius in px, 0 to 24 | `0` |
| `lines` | divider lines between areas | `false` |
| `width` | conversation column: `narrow`, `medium`, `wide`, `full` | `medium` |
| `pictures` | the largest a picture in a chat is drawn: `small` (240 by 180), `medium` (400 by 300), `large` (640 by 480) or `full` (its own size, up to the width of the chat); a click opens it large | `medium` |
| `thinking` | `hidden`, `folded` or `open` | `folded` |
| `tools` | `hidden`, `folded` (one line for the turn), `listed` (one line for each tool) or `open` (each tool with its input and output); a failed tool shows even when hidden | `folded` |
| `show.<name>` | show or hide one part of the window, see [Hiding parts of the window](#hiding-parts-of-the-window) | `true` |
| `order.message_box`, `order.around` | the order of the parts in the message box and of the lines around it, see [Order of the parts](#order-of-the-parts) | |
| `style` | `gray` for the dithered art, or `plain` | `gray` |
| `zoom` | size of the whole window in percent | `100` |
| `pane.follow` | open the side panel by itself when Gray writes code, and follow it as it is written | `true` |
| `loading_logo` | draw the Gray logo while a chat loads, or a small spinner when off | `true` |
| `warn_cold` | warn before sending a large chat again at full price | `true` |
| `keep_awake` | keep the computer from sleeping while a reply runs on it, and for a minute after; the screen may still turn off; not available on Windows | `true` |
| `notify` | a desktop notification when a turn finishes, fails or asks while the window is not focused | `true` |
| `notify_after` | how many seconds a reply must take before you are told it finished; failures and questions always tell you | `0` |
| `isolate` | start new chats in a Git project in their own worktree | `false` |
| `editor` | the program files and folders open in, such as `zed`, `cursor` or `code`; `auto` uses `$VISUAL`, `$EDITOR` or the computer's default | `auto` |
| `links` | where a web link in a reply opens: `gray` (the browser pane) or `browser` (your own) | `gray` |
| `search` | where words typed in the browser pane's address bar are searched: `duckduckgo`, `google` or `bing` | `duckduckgo` |
| `usage.shown` | show how much of your subscription is left: in the context card, and in the message box when under 20% is left | `true` |
| `usage.limits` | which limit to show, by provider, e.g. `{"claude": "five_hour"}`; the lowest one otherwise | `{}` |
| `usage.count` | `left` or `used` | `left` |
| `usage.account`, `usage.limit`, `usage.bar` | show the account's name (when there are several), the limit's name and the bar | `true` |
| `usage.resets` | show the time until that limit resets | `false` |
| `sidebar.side` | `left`, `right` | `left` |
| `sidebar.items` | ordered list of `main` (one chat that always stays the same), `inbox`, `new`, `search`, `projects`, `plugins` or any slash command; what is left out is hidden | `main`, `new`, `search`, then every plugin page |
| `sidebar.known` | plugin pages Gray has already offered in a changed sidebar; a page missing here is added to `sidebar.items` once | kept by Gray |
| `sidebar.group` | `status`, `date`, `project`, `none`; `status` puts chats that ask you something, run or have just finished above the rest, which stay by date | `status` |
| `sidebar.icons` | icons beside the sidebar items | `true` |
| `sidebar.files` | show the files of the open folder below the sessions | `false` |
| `sidebar.details` | give every chat a second line with its model, folder and time; without it a chat has one line, and a second one only while it works or waits for you | `false` |
| `pane.side` | `right`, `left` | `right` |
| `accounts.hidden` | what Settings > Accounts and the limits panel leave out: a provider (`claude`) or one account (`claude/work`); hidden accounts keep working | none |
| `accounts.emails` | show account emails in Settings > Accounts | `true` |
| `motion` | hexagons that move, words that fade in, the empty chat that gives way to the first message and the theme change that spreads; off also when the computer asks for less motion | `true` |
| `spend.range` | days shown in Settings > Spend: `"7"`, `"30"`, `"90"` or `"all"` | `"30"` |
| `spend.by` | what Settings > Spend adds up by: `"model"` or `"account"` | `"model"` |

Point at a row in the sidebar and press the minus to remove it. The Add button
under the rows puts one back.

In the app, Settings and Plugins can always be reached from the palette
(Ctrl+K), even when the sidebar does not list them.

### Features that follow plugins

Some parts of the window belong to a plugin. They are drawn only while that plugin, or the named part of it, is on. Turn it off on the Plugins page or with `gray plugin disable`; the feature disappears at once and its settings and data stay. Turn it on again and it returns.

| Feature | Owner |
| --- | --- |
| Theme editor, theme shop, wallpapers | `essentials`, part `themes` |
| Opening animation | `essentials`, part `intro` |
| Desktop notifications | `essentials`, part `notify` |
| Spend page | `stats`, part `spend` |
| Subagent view | `subagents` |
| Built-in browser | `browser` |

When a plugin a fresh install has is missing or off, its features are off. When a plugin a fresh install does not have is missing, its feature stays on, and only turning it off turns the feature off. A part the installed plugin does not know counts as on.

Other opinionated features stay built in because no plugin part does their job. They have an ordinary switch in Settings > Layout > More, under Shown in the window, or an existing setting:

| Feature | Switch |
| --- | --- |
| Bookmark button | `show.bookmark` |
| Snoozed chats: the Snooze menu and Show snoozed | `show.snooze` |
| Activity | `show.inbox` |
| Answer buttons: on shows only buttons under a reply that offers choices; off shows only the list in the reply | `show.answer_buttons` |
| Pull requests in the Changes panel | `show.pull_requests` |
| Chats on other machines | `show.machines` |
| Subscription limits by the message box, and their warnings | `usage.shown` |

Chats, the message box, the model picker, files and changes, the terminal, basic settings and plugins stay built in with no owner.

### Hiding parts of the window

Each of these is `true` until you set it to `false`, except `prompt_bar`,
`changed_lines`, `zen` and `bookmark`, which start as `false`. For example
`"show": { "effort": false, "split": false }`. Settings > Layout has a switch for
each one.

| `show` | What it is |
| --- | --- |
| `attach` | the paperclip in the message box; dropping and pasting files still works |
| `model`, `effort` | the model and effort buttons in the message box; the app's palette (Ctrl+K) still changes both |
| `plugin_buttons` | buttons that plugins add to the message box |
| `worktree` | the name of the worktree a chat works in, on the line under the message box |
| `context` | how full the chat is; point at it for the cache, the cost and the subscription |
| `status` | the line under the message box |
| `jobs` | Background, the line under the message box while subagents or commands are running |
| `logo` | the Gray logo in an empty chat |
| `folder` | the folder and branch buttons in an empty chat |
| `prompt_bar` | the line above a chat with the message you are reading the reply to, and buttons for the previous and next one |
| `new_tab`, `zen` | the buttons at the end of the tabs |
| `panel` | the button at the far right that opens the side panel |
| `split` | the Chat tab in the side panel, which opens a second chat beside the first |
| `changes_tab`, `live_tab`, `browser_tab` | those tabs of the side panel; each still opens from its command. Without the Live tab, the panel does not open by itself when Gray writes code |
| `changed_lines` | the count of added and removed lines on the button that opens the side panel |
| `bookmark` | the star under a reply |
| `answer_buttons` | the answer buttons under a reply that offers choices; off shows the choices as a list in the reply |
| `pull_requests` | the pull request line in the Changes panel |
| `inbox` | Activity: its sidebar row, the palette command and the view |
| `snooze` | the Snooze menu on a chat, and Show snoozed |
| `machines` | chats on other machines: the Other machines section and its commands |
| `commands`, `reading`, `searches`, `edits`, `other_tools` | steps of that kind in a chat |
| `previews` | the first lines of what was read |
| `cache_misses` | notes about messages sent again at full price |

### Order of the parts

`order.message_box` lists the row at the bottom of the message box from left to
right, and `order.around` lists the message box and the lines around it from top
to bottom. `worktree` and `jobs` share the status line, in the order
given, wherever `status` is placed.
Settings > Layout moves them with arrows. These are the usual orders:

```json
"order": {
  "message_box": ["attach", "model", "effort", "gap", "limits", "context", "plugin_buttons", "send"],
  "around": ["widget", "worktree", "jobs", "message_box", "status"]
}
```

`gap` is empty space that pushes its neighbors apart, and may be listed more
than once. `limits` is the subscription figure. One plugin button can be placed
by itself with its id, such as `plugin.voice.dictate`; `plugin_buttons` holds
the others. Name only the parts to move: a part left out keeps its usual place
after the parts that come before it, so nothing disappears by accident. To hide
a part, use `show`.

What plugins add has its own lists: `order.sidebar`, `order.welcome`,
`order.reply`, `order.message` and `order.command` hold ids like
`plugin.voice.dictate`. `order.pane` holds those together with the tabs
`changes`, `live`, `file`, `browser`, `jobs` and `widget`, and its button opens
the first one. `"show": {"plugin.voice.dictate": false}`
hides one.

### Colors

A theme is one of the GUI's own (Gray, Catppuccin, Everforest, Rosé Pine, Nord,
Gruvbox, Tokyo Night, Solarized, GitHub, One, Kanagawa, Dracula) or the name of
a file in `~/.gray/themes`, so a theme written for the terminal works in the
window as well, and replaces a built-in theme of the same name. Without `mode`
the window follows the system. The defaults are Gray Sans for text and Gray
Mono for code; Gray Serif, Inter and CommitMono ship with the window as well.

`dark_colors` and `light_colors` change any color of a theme, and each theme
keeps its own changes. Colors too faint to read are strengthened. Settings shows
the main ones; these are all of them:

- Surfaces: `background` (or `page`), `side` (sidebar), `frame` (raised areas),
  `code` (code blocks and the message box), `hover`, `pick` (selected row)
- Text and marks: `text`, `mute`, `line`, `tick`, `accent`, `accent_text`,
  `on_accent`, `warn`
- Changes: `add`, `del`
- Code: `key`, `str`, `func`, `kind`, `num`

The theme picker in the app (Ctrl+K, then "theme") draws every theme as a small window in
its own colors. The arrow keys or the pointer try a theme on the whole window,
Enter keeps it and Escape puts back what you had. Typing filters.

### Your own themes

Settings > Appearance and the theme picker in the app (Ctrl+K, then "theme") both offer New
and Import, and Duplicate, Rename, Export and Delete for the theme in use. Pick a
background and an accent and the other colors follow. The sliders shift the
background shades, and Advanced lists every color with a filter and a Reset for
each. The window shows changes as you make them, and Cancel puts back what you
had. Editing a built-in theme makes a copy. A text color below 4.5 to 1 against
its background gets a warning and a Fix button.

Themes are saved in `~/.gray/themes` and work in the terminal too. Colors that
only the window uses are kept under `_gui`, which the terminal ignores. Export
puts a theme and its picture in one file, and Import takes both out again.

Import also reads VS Code color themes, from a file or pasted, with comments and
trailing commas. The code colors come along. Give it a dark and a light theme
together and they are saved as a pair, one for each mode. A theme that only
points at another file with `include` cannot be imported by itself.

"Find themes online" searches [Open VSX](https://open-vsx.org). Choosing a theme
shows it in the window, with its license, and nothing is kept until you save it.
Import also opens a `.vsix` file. An extension is read in memory: only its
description and the color themes it names are used, and nothing in it is run.

### Writing a theme by hand

This is a whole theme. Saved as `~/.gray/themes/amber-crt.json`, it is worn once
`"mode": "dark"` and `"dark_theme": "amber-crt"` are in
`~/.gray/gui/settings.json`. Change those two keys and leave the rest of that
file as it is. No restart is needed.

```json
{
  "name": "Amber CRT",
  "colors": {
    "surface_bg": "#140d02",
    "text_body": "#ffc766",
    "accent": "#ffb000",
    "success": "#c8d13a",
    "error": "#ff6a3d",
    "hue_magenta": "#ffb000",
    "hue_green": "#d9a441",
    "hue_blue": "#ffd58a",
    "hue_yellow": "#e08a1e",
    "hue_orange": "#fff0c2"
  },
  "wallpaper": { "picture": "horizon", "strength": 60 }
}
```

The window reads these names in `colors` and works out every other color from
them. A color that is left out comes from Gray's own theme, and one too faint to
read is strengthened.

| Name | What it colors |
| --- | --- |
| `surface_bg` | the page; a dark one makes a dark theme, a light one a light theme |
| `text_body` | text |
| `accent` | links, switches and the main button |
| `success`, `error`, `warning` | added, removed, and warnings |
| `hue_magenta` | keywords in code |
| `hue_green` | strings |
| `hue_blue` | functions |
| `hue_yellow` | types |
| `hue_orange` | numbers |

To set one of the worked-out colors yourself, name it under `_gui`, with the
names listed under Colors: `"_gui": { "colors": { "side": "#0a0601" } }`. A light
theme is a second file, named by `light_theme`.

An edit to the theme in use shows within about a second. While a file is half
written or has a mistake, the window keeps the last version that worked and says
which file it is. For an older look, `"text_font": "Gray Mono"`, `"corners": 0`
and `"lines": true` in `settings.json` go well with a theme like this one.

### Wallpapers

`wallpaper` in a theme is the picture behind the message box. It is a name, or an
object with these keys:

| Key | Values | Default |
| --- | --- | --- |
| `picture` | `athena`, `saturn`, `glitch`, `horizon`, `victory`, `none`, or an image file in `~/.gray/themes` such as `nightfall.jpg` (PNG, JPEG, WebP, GIF or BMP) or a video (MP4 or WebM) | |
| `drawn` | `plain`, or `dithered` like Gray's own art; for image files | `plain` |
| `strength` | 5 to 100 | 75 in a dark theme, 35 in a light one |
| `position` | the part that stays in view: `center`, `top`, `bottom`, `left`, `right`, `top left`, `top right`, `bottom left`, `bottom right` | `center` |

The built-in art takes its colors from the theme. A picture is dimmed further
when text on it would be hard to read, whatever its strength.

### Icons

An SVG at `~/.gray/gui/icons/<name>.svg` replaces the built-in icon of that
name. Only its shape is used; the color comes from the theme. A broken file
falls back to the built-in icon. Names: `arrow-down`, `arrow-up`, `bot`,
`chart`, `check`, `chevron-down`, `chevron-left`, `chevron-right`, `circle-x`,
`clip`, `clock`, `close`, `columns`, `compose`, `copy`, `effort`, `external-link`,
`file`, `file-text`, `folder`, `folder-open`, `gateway`, `inbox`, `panel-left`, `pin`,
`plug`, `plus`, `search`, `settings`, `square`, `square-terminal`, `theme`,
`undo`, `working`.

### Looks

`~/.gray/gui/looks/<name>.json` is a settings file of the same shape.
`"look": "<name>"` in `settings.json` puts it beneath your own settings, which
win where both name a key. Settings, Appearance saves the current look under a
name and switches between looks, so a whole look can be shared as one file.

### Shortcuts

`keys` maps a command (
`main`, `inbox`, `search`, `new`, `close`, `next-tab`, `previous-tab`, `folder`,
`editor`, `model`, `effort`, `theme`, `changes`, `browser`, `terminal`, `split`,
`split-down`, `sidebar`, `settings`, `next`, `previous`, `steps`, `fold-steps`,
`setup`, `subagents`, `find`, `history`, `stash`, `stashed`, `undo`,
`copy-chat`, `export-chat`, `fork-chat`, `jobs`, `accounts`, `spend`, `usage`, `limits`,
`stop`, `reopen`, `zoom-in`, `zoom-out`, `zoom-reset`, `full-screen`, `zen`,
`update`, `restart`, `quit`) or any slash command to a shortcut, and `null` removes one.
Stop is Ctrl+., Change effort is Ctrl+Shift+E and Ctrl+Shift+S opens or closes
the steps of the last turn. Ctrl+Shift+O shows every step in the chat, or folds
them all if any are open.
A plugin's message box action is `plugin.<plugin>.<id>` and starts out on the
key it has in the terminal. The plugin supplies its button's name and icon.

### Find in a chat

Ctrl+F searches the open chat, also inside closed steps, and opens the step a
match is in. Enter or Down goes to the next match, Shift+Enter or Up to the one
before, and Escape closes the search. The shortcut is named `find`.

### Worktree setup command

A chat that works in its own Git worktree starts from a clean checkout. Right-click
a chat and choose "Worktree setup command…", or pick it in the app's palette, to save a
command for that project, such as `pnpm install`. It runs with `sh -c` in the new
worktree before the first message is sent. There is no time limit; Skip stops the
command and sends the message. If the command fails, the worktree is kept, the
message is sent and a warning shows the last lines of output.

Commands are stored under `worktree_setup` in `~/.gray/gui/settings.json`, by the
project's path. Gray never reads one from the project itself, so cloning a
repository cannot make it run anything.

### Large pastes

Pasting 32 KiB of text or more, or anything that would take the message past
120,000 characters, saves the text as a `.txt` file in `~/.gray/gui/pasted` and
attaches it. Ctrl+Shift+V (Cmd+Shift+V on macOS) pastes it into the box instead.

### Earlier messages

Up in an empty message box brings back your last message in the open chat, and Up
and Down then go through the ones before and after it. Set `recall` to `all` to go
through the messages of every chat. Once you change the text or move the
cursor, the keys move the cursor again. Ctrl+R searches the messages of every chat and puts
the chosen one above anything already in the box. The shortcut is named
`history`. That list is the one Gray in a terminal uses,
`~/.gray/history.jsonl`.

### The slash menu

Typing `/` shows four commands from plugins and four of Gray's own. The ones you
run most come first, and a description shows for the row you are on. Keep typing
to search every command, or pick All commands for the whole list.

### Undo to a message

Undo to here, beside Copy and Edit on a message you sent, takes that message and
everything after it out of the chat and puts its text back in the message box.
If Gray changed files since then, the window lists them and asks which to
restore. Files that were also changed outside Gray's turns are marked and start
unticked. Messages only leaves every file as it is. `undo` lists the messages of
the open chat and has no shortcut until you give it one. After a restart only
the messages are undone.

### Copy, export and fork a chat

A right click on a chat in the sidebar or on its tab, or the search, offers
these for a whole chat. Copy chat puts it on the clipboard as Markdown. Export
writes it to `gray-<id>.md` in the chat's folder. Fork opens a copy in a new tab
and leaves the chat as it is. They run `/export` and `/fork`, so they need the
essentials plugin, and they wait for a chat that is still working. As shortcuts
they are named `copy-chat`, `export-chat` and `fork-chat`.

### Pictures an agent looks at

Pictures an agent looks at stand under its step while it does. Then they shrink
to the end of the step's line, and of the line for the whole turn when that is
folded. A click opens them large, and opening the step shows them in the size
set by `pictures`.

### Messages while Gray works

A message sent during a turn waits in the window and goes out when the turn
ends. Until then it can be edited, removed or, with Send now, added to the
running turn. Stop puts waiting messages back in the message box.

### Inbox, sidebar and pane

The inbox lists sessions that wait for an answer, have finished since you last
looked, or are working. A question can be answered there. Waiting questions are
known only for sessions this window runs. With nothing to list, it shows the
message box. The Gray logo opens it.

When `sidebar.files` is on, the files at the end of the sidebar belong to the open folder. A click shows a file in
the pane, where it can be added to the message. Hidden and ignored files are
left out.

Chats that wait for an answer, are working or have finished since you last
looked stand at the top of the sidebar. The rest follow by date, and the menu
beside Chats has other ways to group them.

Hover a session in the sidebar to pin it to the top. The edges of the sidebar
and the pane can be dragged, and their widths are remembered. The pane holds
the changes, what Gray is writing or running, a file, web pages or the plugin widget. In a window narrower than 1100 px it
covers the conversation.

Up to eight chats can be open at once. Drag a tab or a session onto any edge of
a chat to put it there, or onto its middle to replace it. Split right
(Ctrl+\) and Split down (Ctrl+Alt+\) ask what to open. Drag the line between
two chats to resize them, double-click it to make them even, and drag a chat by
its title bar to move it.

Unsent drafts and unread marks survive a restart; they are kept in
`~/.gray/gui/unsent.json`.

The Plugins page turns plugins on and off. Open a plugin there for its accounts,
the `settings` it declares in its manifest, its pages, permissions, updates and
removal. The plugin named in `~/.gray/plugins/widgets.json`
draws above the composer, as it does in the terminal, or in the pane.

### Chats on another machine

Once a host is in `~/.ssh/config` or a machine is added, an empty chat shows a
Runs on button beside the folder. It lists this computer, your machines and Add
a machine, and moves the chat to the last folder used there. Your choice is kept
for new chats in the desktop app only. Opening a folder also counts as choosing
the computer it is on. A chat that has started never moves. If the machine
cannot be reached, the chat says so and offers This computer; it never switches
by itself.

The list also shows the places in `~/.gray/places.json`, which
`gray subagents places` manages. Until you choose, new chats use the default set
there; the app never changes it. `gray subagents places default NAME` sets it for
subagents. A place with an `up` command is started only when you choose it, and
the list says when it is on and may be costing money. New chats use the model set
on the machine, not the one on this computer.

To add a machine, pick a host from `~/.ssh/config` or type `user@host`, then
choose a folder. The machine needs gray and a
connected model, and `ssh <host>` must already work without asking for a
password or about an unknown host key. Gray never answers those for you.

A turn keeps running on the machine when the connection drops or the window
closes. The desktop app starts `gray serve` there through SSH. It listens on a
private socket in `~/.gray/serve`, never on the network, and ends after ten
minutes with nothing running and no window connected.

Changes, files and the terminal show the folder on the machine. Sending files
from this computer, renaming, copying, exporting and forking do not work for
these chats yet.

## `/reload`

Re-reads the theme, keybindings, status line, prompt templates
and plugins without restarting. Plugins that changed are picked up
without it too; `/reload` tries a failed one again and is the only
thing that reloads a plugin that checks commands (`tool/before`).

## Status line

`"status_line"` in `config.json` lays out the footer
as two segment lists:

```json
"status_line": {
  "left":  ["context", "cache", "timer", "work", "⎇ {branch}"],
  "right": ["command", "model", "effort"],
  "separator": " · ",
  "command": "~/bin/gray-status",
  "interval_ms": 5000
}
```

Segments: `context`, `cache`, `timer`, `work`, `model`, `effort`,
`cwd`, `dir`, `branch` and `command`. `{name}` inside a string is a template; anything else is
literal text. Empty segments drop out with their separator. `command`
runs through `sh -c` every `interval_ms` (floor 500ms, 3s timeout) with
a JSON snapshot on stdin (`cwd`, `workspace.current_dir`, `model.id`,
`model.display_name`, `context`, `branch`, …, the Claude Code statusline
fields); its first stdout line is the `command` segment. `/reload` picks
up edits.

## System prompt

`~/.gray/AGENTS.md` is the editable
system prompt, every `AGENTS.md`/`CLAUDE.md` at or above cwd
is appended per turn.

## Background

`art` is the picture behind the message box. Left out, it is the wallpaper of the theme. Your own choice stays when you change themes: `athena`, `saturn`, `glitch`, `horizon`, `victory` or `none`, or the path of a picture, such as `"art": "~/Pictures/wave.png"`.

`art_drawn`, `art_strength` and `art_position` say how it is shown, with the values that `drawn`, `strength` and `position` have in a theme.

Settings > Appearance shows them all. Choose a picture there, or drop one on the page; a copy is kept in `~/.gray/gui/wallpapers`. Collections of pictures come from wallpaper packs, which are folders in `~/.gray/wallpapers`, each with a `pack.json`; Gray itself ships none. "Make a theme from it" takes a dark and a light theme from the colors of the picture and opens them for you to change and save.

A video or an animated GIF plays in a loop, without sound. This needs `smear` or `ffmpeg`. It stops while the window is in the background and when Motion is off. `art_fps` is how many frames a second are drawn, from 1 to 60; the default is 15, and fewer use less power.

`art_every` changes the picture by itself: `never`, `15 minutes`, `hour` or `day`. It picks at random from the wallpapers already on this computer, and nothing is downloaded. A video changes to another video and a still picture to another still one.

In a `pack.json`, a picture has a `url` to download it from, or a `file` that lies beside the `pack.json`.

`art_in_chats` keeps the same picture behind an open chat: `dimmed` or `off`.

## Tabs

Ctrl+N opens a tab, Ctrl+W closes one, and Ctrl+Tab and Ctrl+Shift+Tab move between them. Every chat you open gets its own tab, and so do Settings, Plugins, Activity, Search and the pages plugins add. They stay until you close them, and all but Activity and empty chats come back after a restart. The shortcuts are named `new`, `close`, `next-tab` and `previous-tab`. A chat keeps running after its tab is closed.


`"style": "plain"` turns off the picture and the dither together without forgetting which ones you had chosen. `"style": "gray"` brings them back.

## Terminal

Ctrl+J shows and hides a terminal under the chat, in the chat's folder. The shortcut is named `terminal`. While the terminal has focus, Ctrl plus a letter goes to the shell, so shortcuts such as Ctrl+W and Ctrl+D act there and not on the window. Ctrl+Shift+C and Ctrl+Shift+V copy and paste. Closing the tab or the window ends the shell.

# Customization

Everything here is plain files under `~/.gray` or the project, no code. Plugins cover the rest (see [plugins.md](plugins.md)).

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
gray doesn't implement are skipped quietly. Gray adds slash-command
bindings: `"/compact": "ctrl+shift+k"`. Ctrl+C always keeps clearing /
cancelling. Every editor and mid-turn key goes through one table
(`crates/gray/src/keymap.rs`); `/hotkeys` (from the `quality-of-life`
plugin) lists the live bindings, and `/reload` re-reads the file.

## The GUI

`~/.gray/gui/settings.json` holds only what differs from the defaults. The
Settings page writes it, and edits made by hand apply within a second.

```json
{
  "mode": "dark",
  "dark_theme": "kanso",
  "light_theme": "Catppuccin",
  "light_colors": { "Catppuccin": { "accent": "#1e66f5", "background": "#ffffff" } },
  "text_font": "Inter",
  "text_size": 17,
  "prompt_font": "Gray Sans",
  "code_font": "JetBrains Mono",
  "code_size": 13,
  "width": "wide",
  "open_steps": true,
  "keys": { "new": "ctrl-shift-n", "/compact": "ctrl-shift-k", "quit": null }
}
```

A theme is one of the GUI's own (Gray, Catppuccin, Everforest, Rosé Pine, Nord,
Gruvbox, Tokyo Night, Solarized, GitHub, One, Kanagawa, Dracula) or the name of
a file in `~/.gray/themes`, so a theme written for the terminal works in the
window as well, and replaces a built-in theme of the same name. `dark_colors`
and `light_colors` change the `accent`, `background` and `text` of any theme,
and each theme keeps its own changes. Colors too faint to read are
strengthened. The default `text_font` is Gray Sans at size 16. Your own words
use `prompt_font`, which is Gray Serif unless you change it.
Without `mode` the window follows the system. `width` is `narrow`, `medium`,
`wide` or `full`. `keys` maps a command (`search`, `new`, `folder`, `model`,
`effort`, `theme`, `changes`, `sidebar`, `steps`, `settings`, `next`, `previous`, `stop`,
`quit`) or any slash command to a shortcut, and `null` removes one.

The session list is on the right. Each session that is working, waiting for an
answer, failed or finished since you last looked says so under its title. A
session can be pinned above the folders, a click on a folder folds its quiet
sessions, and the edge can be dragged; a double click on the edge resets it.

The marks on the left of the page are the steps of each turn: longer marks took
longer, thicker marks changed more lines, and red marks failed. Click one, or
press Up in an empty prompt, to read that step without unfolding the turn. Up and
Down then move between steps, Enter unfolds the turn there and Escape closes the
step. Ctrl+E unfolds every step of the last turn, and Ctrl+. stops it.

The Plugins page turns plugins on and off and shows the `settings` each one
declares in its manifest. The plugin named in `~/.gray/plugins/widgets.json`
draws above the composer, as it does in the terminal.

## `/reload`

Re-reads the theme, keybindings and prompt templates
without restarting.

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

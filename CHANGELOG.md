# Changelog

## [Unreleased]

### Added
- **Chats that need you stand at the top** of the desktop app's sidebar: first the ones that ask you something, then the ones at work, then the ones that have just finished, then the ones from today and yesterday that were cut off. The rest follow by date as before, and with nothing going on the list looks the same. The menu beside Chats can still group by date, by folder or not at all.
- **A subchat tree, as an optional plugin:** the open chat shows its subagents under it in the desktop app's list. Install it from `examples/plugins/subchats`.
- **Mark an unfinished chat as finished** in the desktop app, from the chat's menu. `Unfinished` goes away, in the terminal's `/resume` list too, until you write in the chat again and it is cut off again.
- **Copy and save buttons on pictures** in the desktop app. Point at a picture in a chat to see them. They do what the right-click menu already does.
- **Plugins reload while a chat is running.** Write, edit, install, update, enable or disable a plugin and the same chat uses it from its next step, with its history and background commands intact. A new version has to start and answer before it replaces the old one. When it fails, the old one keeps running and the agent sees the error, so it can fix its own plugin. A plugin that checks commands only changes when you type `/reload`. The chat mentions a reload only when a plugin fails, stops or waits for you.
- **Choose the tabs of the side panel** in the desktop app, from the menu beside them: Changes, Live, Browser, Chat and the ones from plugins. The side panel opens on the first one.
- **Pictures an agent looks at no longer fill the chat** in the desktop app. They stand large under the step while the agent looks at them, then shrink to the end of its line, where a click opens them. They stay there when the turn folds.
- **Plugins can draw live pages in the desktop app:** games, maps and instruments that move and take the mouse and keyboard. `docs/plugins.md` shows how.
- **Plugins can add to the chat list in the desktop app:** buttons on a chat, folded groups under the list, rows under the open chat, and archiving the chats in a group with an undo.
- **`gray plugin docs` prints how to write a plugin,** so an agent can look it up offline.
- **A usage tab, as an optional plugin:** plan limits, how full the chat is, memory and disk in the desktop app's side panel. Install it from `examples/plugins/usage`.
- **Settle, as an optional plugin:** put finished chats aside with one click and archive them together. Install it from `examples/plugins/settle`.
- **Idle chats take one line in the desktop app**, with the title and time. Running chats show the model and live activity on a second line. When a chat needs an answer, that line shows the question. Point at a chat to see its model and folder or archive it in one click. Settings > Layout > Sidebar brings back the second line for idle chats.
- **Plugin pages can show limits the way Settings > Accounts does:** the gauge, what is left and when it resets on one line, under a heading with the provider's logo. `docs/plugins.md` shows how.
- **Plugins can clear old command output from what the model is sent** with the `context/trim` hook. The saved chat keeps the full text.

### Changed
- **Answer a question your own way** in the desktop app. The question now sits on top of the message box as one piece, so you can pick an option, write your own answer, or do both, with pictures on each question. You can go back, skip a question or close them all. What you send names each question beside its answer.
- **Step labels in the desktop app stay up for at least a second,** so you can read what an agent does. Steps that are over sooner are skipped, and `Thinking` appears only when the thinking lasts.
- `/reload` also reloads plugins.
- **Cursor and Grok are one entry, Grok Build,** the name Cursor took in November. It uses your Grok or Cursor plan and shows how much of the limit is left.
- **The slash menu in the desktop app opens short:** four commands from plugins and four of Gray's own, the ones you run most first, and a row for all of them. Typing still searches every command.
- **A chat has the same right-click menu on its tab and in the sidebar** in the desktop app. Pin, rename, snooze and archive now work from the tab, and copy, export and fork from the sidebar.

### Fixed
- **Turning a part of a plugin on or off reaches new chats.** One that adds a command or a hook could stay as it was until the plugin was next updated.
- **Long Codex chats compact again instead of stopping with `Context exhausted`.** When the chat had grown past what Codex takes in one message, Gray did not see that as too long and gave up. It now clips long outputs and tries the summary again.
- **Replies glide up in the desktop app:** a long reply slides to its next line instead of jumping there, up to three lines at a time. It stays still when the system asks for less motion.

## [0.3.0] - 2026-12-31

### Added
- **A desktop app for Linux, macOS and Windows.** Chats with tabs and split panes, subagents, goals, routines, a Changes pane for staging and committing, and chats that work in their own Git worktree. The macOS app is not signed by Apple; the README says how to open it.
- **Open as many tabs as you like in the desktop app.** Opening a chat no longer replaces the one you were reading. Settings, Plugins, Search and pages such as Routines are tabs too: they stay open when you go elsewhere and come back after a restart. Ctrl+K still opens the quick search.
- **A small window in the corner of the desktop app** shows a subagent at work, pictures or a background job. A subagent's steps say what was read, run or changed, show the pictures it looked at, and open to the full path or command with its output. Drag or flick it and it settles in the nearest corner. "Keep in a corner" is on enlarged pictures, on picture files and on each background job.
- **Videos, music, PDFs and 3D models open inside the desktop app.** Click one in a reply and it plays in the browser pane, `.glb` and `.vrm` models included. Videos and music have their own player, with speed and keyboard controls, and full screen fills the whole screen, on web pages too. This needs Chrome, Chromium, Edge or Brave; without one, they open in their own app as before. HTML files have "Open as a page" in the right-click menu, and a picture in the side panel zooms with the scroll wheel or a click, moves when dragged, and has an Enlarge button.
- **The first message of a chat eases in** in the desktop app. It rises from the message box while the logo un-draws and the wallpaper dims. Turn off Motion to skip it.
- **Subscription plugins can let the vendor's own agent run the turn.** Its steps show up in Gray as they happen, `tool/before` hooks and narrowed grants apply to its tools, and `kit` works in its shell. `--max-cost-usd` and `--max-requests` count each of its steps. Pictures its tools look at appear in the chat. The Claude, Antigravity and Codex plugins use this and need this version of Gray.
- **Models made of several, such as Fusion, have their own entry in the desktop app's model menu.** It lists the provider that leads each one.
- **Chats on another machine offer the same providers as this computer** in the desktop app. Pick a model that is not set up there and Gray installs its plugin and connects it, or asks for the key, which you can copy from this computer. Subscription logins are never copied.
- **Closing the desktop app no longer stops background jobs.** A chat that waits for one stays running, picks up the result and carries on. Open the app again to follow it. A job that never ends, such as a dev server, keeps running until you stop it.
- **Plugin pages can open the terminal** with a `terminal` action, for setup that asks questions.
- **More settings in the desktop app:** the editor files open in, how long a reply must take before you are notified, new chats that start in a worktree, and keeping the cache warm in idle chats.
- **Gray picks up updates when idle.** An updated desktop app restarts when no chat is working or while you are in another window. Chats that are working carry on, and the chat you had open comes back. If only the CLI changes, the app replaces its worker without closing the window. The terminal keeps your unsent draft across the restart.
- **Ask a side question with `/btw` while Gray works.** With the essentials plugin enabled, the answer appears separately and stays out of the main conversation.
- **The wallpaper can switch to another one** every 15 minutes, hour or day in the desktop app. Settings > Appearance has the choice.
- **Right-click a file or link in a reply** in the desktop app to open it, open its folder, add it to your message or copy its path or address.
- **Steps in the desktop app fold into one line that says what was done**, like `2 thoughts, 5 commands, 3 files read`. It opens in place, and a finished reply shows the same counts as icons; point at them for the full sentence. Tools are folded by default, and Settings can list them instead.
- **Files named in a reply are links in the desktop app,** in plain text and in code quotes. A name is looked for in the chat's folder, in every folder the same reply mentions and in Downloads. Code, text and pictures open in the side panel, at the line if one was given, and Office documents open in their own app.
- **The desktop app shows which files a reply changed** and can undo them after asking.
- **Watch Gray write and run things in the side panel** of the desktop app. The Live tab follows the file or script while it is being written, then its output. Each step has a button that opens the file it changed, its page or its script there.
- **The side panel opens by itself when Gray writes code** in the desktop app and shows only the code, as it is typed. Close it and it stays closed until your next message. Turn it off with the switch at the top of the pane or in Settings.
- **Web links in replies open in the side panel** of the desktop app when Chrome, Chromium, Edge or Brave is installed. Settings can send them to your own browser instead.
- **Choose what the desktop app's browser pane searches with:** DuckDuckGo, Google or Bing.
- **Context size is a slider** in the desktop app. Click the context meter to set how much a chat holds before it is compacted.
- **One line called Background under the message box** in the desktop app shows that subagents or commands are running, and goes away when they end. Click it for a panel with each one, what it is doing and a Stop button.
- **Go through your messages in a chat** in the desktop app. The line above it names the message you are reading the reply to, with buttons for the previous and next one.
- **Snooze a chat in the desktop app** until later today, tomorrow or next week.
- **Set a half-written message aside with Ctrl+S** and bring it back later, even after a restart.
- **Open a project or file in your editor,** and add selected command output to your message.
- **Pictures the model looks at show in the chat.** The desktop app draws them under the step that opened them, live and in old chats. Click one to open it.
- **Antigravity models show the Antigravity logo** beside the message box, and the Claude and Antigravity logos are in their own colors.
- **Plugin timers in the desktop app take any number.** A setting with a time shows a box for it next to its switch.
- **The desktop app can run chats on another machine over SSH.** Choose the folder button, then "Add a machine". A turn keeps running there when the connection drops or the window closes, and the window catches up when it is back. The other machine needs this version of gray.
- **`gray serve` keeps those chats running.** The desktop app starts it over SSH when it is needed, it opens no network port, and it ends by itself when nothing is running.
- **Chats on another machine can be renamed, copied, exported, forked and given attachments,** and their subagents can be watched, messaged and stopped.
- **Plugins can fill an `@` list in the input box** with the `input/mention` hook. The essentials plugin uses it to pick files and folders.
- **Neon's AI Gateway works with tools.** OpenAI models use its Responses endpoint, and the other models use chat completions.
- **Plugins can start a new conversation** with `host/new_session`.
- **`gray -p --trajectory FILE` records the run** as an ATIF 1.7 file, the format Harbor and the Harness Leaderboard read. The file is replaced after every tool call, so a run that is killed keeps its steps.
- **The desktop app shows when an idle chat is kept warm.** A line under the message box says how often its cache was renewed.
- **Fast mode in the desktop app.** Models that offer it have a Fast switch in the Effort menu.
- **The desktop app draws the Gray logo while a chat loads.** Turn it off in Settings to get the small spinner back.
- **Hide any part of the desktop app you don't use.** Settings > Layout, under More, has a switch for each button in the message box, the lines around it, the logo, the folder row and the tab buttons.
- **The computer stays awake while the desktop app is running a reply.** The screen may still turn off, and the hold ends a minute after the last reply. Turn it off in Settings. Linux needs `systemd-inhibit` or `elogind-inhibit`.
- **Show or fold every step in a chat with Ctrl+Shift+O** (Cmd+Shift+O on macOS) in the desktop app. The shortcut can be changed.
- **Up and Down in the desktop app go through the messages of the chat you are in.** Settings can switch them back to the messages of every chat, and Ctrl+R still searches them all.
- **A very large paste becomes an attached file in the desktop app,** so the message box stays usable. This happens from 32 KiB, or when the message would pass 120,000 characters. Ctrl+Shift+V (Cmd+Shift+V on macOS) pastes the text into the box instead.
- **A project can have a setup command for new worktrees,** such as `pnpm install`. Set it from a chat's right-click menu or the palette under "Worktree setup command…". The desktop app runs it before the first message is sent, and Skip stops waiting for it.
- **Mermaid diagrams in replies are drawn in the desktop app,** in the colours of the theme. Choose Source under a diagram to read and copy its text.
- **The desktop app says what a monitor is watching.** A count of background jobs sits above the message box. Click it for each description, running time and output, and a Stop button.
- **See what your chats would cost in the desktop app.** Settings > Spend, or `/spend`, adds up tokens and an estimate at API prices by day, model and account, for 7, 30 or 90 days or all of it. It says how much of that a subscription covered, and shows a year of use. Every request is counted as it finishes, for every model, so a reply that was stopped or a subagent that was killed still shows up, and each request is priced with its own long-prompt and one-hour cache rates. Which account paid is only known for turns from this version on.
- **The hexagons in the desktop app move.** Gauges fill in when they appear and drift while they load, the effort dial drifts faster the higher it is set, and the Effort and Model menus rise into place. Turn it off with "Motion" in Settings > Appearance. It also stops when the computer asks for less motion.
- **New words fade in as a reply is written,** and light passes over the line that says what the model is doing.
- **Changing the theme spreads across the window in hexagons** from where you clicked.
- **Move the parts of the message box and the lines around it** with arrows under More in Settings > Layout, or with `order` in the settings file. A plugin's button can have its own place too.
- **More parts of the desktop app can be hidden:** the bookmark and Zen buttons, the worktree line and the changed lines beside the tabs.
- **`gray --dump-customization` prints the guide to changing Gray,** including what cannot be changed, so a model can read it before it edits anything.
- **A sound for replies and questions while the desktop app is in the background.** Turn it on in Settings > General.
- **Open project rules** in the desktop app's palette opens the `AGENTS.md` or `CLAUDE.md` that applies to the chat.
- **Another model can take over when a usage limit is reached.** List the models in order in Settings > Accounts. The list starts empty, so nothing switches unless you add one. Limited accounts can also switch before the limit where the plugin supports it.
- **Move a long command to the background** in the desktop app with "Run in background" on the running step.
- **Set the context limits from the message box in the desktop app.** Click the context figure to compact now, or to choose when a chat compacts and how large its context is.
- **Wallpapers in the desktop app can move.** Choose a video or an animated GIF in Settings > Appearance, or install a pack of them. They need `ffmpeg`, and they stop while the window is in the background or when Motion is off.
- **Math in replies is drawn in the desktop app.** Dollar amounts stay as text.
- **Point at a link in a reply to see its address,** and search the list in Settings > Shortcuts.
- **Steps that use a connected service show its logo in the desktop app**, for about 30 known names such as Neon, GitHub and Apify.
- **Plugins can add to more of the desktop app:** a tab in the side panel, a section under the chat list, something under an empty chat or a reply, an entry in a message's menu or the palette, and a section in Settings. Settings > Layout hides and moves them.
- **Plugins have their own page in the desktop app.** Open a plugin to sign in, switch accounts, see what is left of your usage and change its settings. A plugin made of several parts has a switch for each.
- **A reply in the terminal ends with the files it changed,** and `/undo` puts them back.
- **Links in replies have an icon.** Known sites such as GitHub show their logo, other sites a globe, and links to files the same icon as file names.
- **The desktop app shows what is left of your subscription** as a logo and a bar beside the message box. Right-click it to add the amount, account, limit or reset time.
- **The desktop app replaces itself when it is updated,** while chats keep working. It waits while you type, record or read further up.
- **Edit the sidebar in place.** Point at a row and press the minus to remove it. Add, under the rows, puts one back.
- **`/find` searches the chat you are in** from the terminal.
- **Plainer titles in the desktop app.** Steps that ran a `gray` or `kit` command are named after what they do, such as "Start Subagent", "Saved Output" or "Update Gray", and a command that needs your approval asks "Run this command?".

### Changed
- **One button opens the side panel** in the desktop app, and a second chat opens from its Chat tab.
- **Moving wallpapers use less of the processor** in the desktop app, because playing one no longer redraws the whole window.
- **A lost cache is a line in the chat** in the desktop app, and one spinner shows that a chat is working.
- **Provider errors say what to do next,** in words that match where you are reading them.
- **Videos are viewed and wallpapers played with `smear` when it is installed.** Gray asks `smear` and `smear-probe` first, and falls back to `ffmpeg` and `ffprobe` when it is not, so a computer with only ffmpeg behaves as before.
- **Gray does less work while it waits.** Open dialogs and the terminal redraw only when something changed.
- **Each turn starts and ends with less disk and Git work.** A turn that runs no tool no longer records an undo point, so `/undo` cannot take back edits you made by hand during it.
- **`gray -c` and `gray sessions list` skip chats of other folders sooner.** With 10,900 saved chats the list took 39 ms instead of 124 ms.
- **Claude, Gemini, DeepSeek and GLM models on Neon's AI Gateway answer about a second sooner** in a new chat, because Gray no longer tries the wrong address first.
- **A shared ChatGPT plan that has reached its limit stops at once.** Gray used to retry for about a minute.
- **`/copy` works without a clipboard tool.** It copies through the terminal, also inside tmux.
- **Failed commands are reported to the model as errors.** A non-zero exit, a kill or a timeout used to be marked as a successful call, with only the text saying otherwise. A search that finds nothing, a `diff` that finds a difference and a `test` that is false are answers and stay successful, also inside a pipe. The chat shows them as before.
- **Wrong arguments to `bash` say what is accepted.** `timeout: 0` used to become one second, and unknown arguments were dropped without a word.
- **A long line without a line break is no longer labelled "no output".**
- **Viewing a file that is missing or unreadable says so.** `cat shot.png` used to fall back to the plain shell command. The tool description now says that PDFs and images need no conversion, and that calls sent together must not wait for each other.
- **Cut-off output shows how to search the whole log**, and commands of 30 seconds or more tell the model how long they took. `pip` and `tqdm` progress bars are off.
- **Your own messages survive every summary word for word.** After a second summary they used to be left only as a paraphrase. The newest are kept first, up to 20,000 tokens.
- **Less waiting around each request.** Gray no longer waits for the disk or a slow plugin before it sends a message, and it reuses its connection to the model between steps. After a power cut, the last moments of a chat can be missing.
- **A `bash` timeout given in milliseconds is read as milliseconds.** `120000` used to become an hour. The result says how it was read.
- **Subagents stopped by a usage limit continue as soon as any account is free,** instead of checking every 15 minutes.
- **`/continue` stays in the same chat.** Earlier messages remain on screen, but only a short note is sent to the model from then on. The chat shows the command you typed; the note opens from the line below it, and it now includes your earlier requests and any steps taken since the last reply. In a blank chat it reopens the chat it continues. Needs the matching essentials plugin.
- **Running commands are easier to read.** A script is titled by the command it runs instead of the file it writes first, and a command that only writes a file reads `Wrote notes.md`. Live output sits behind a thin line in a lighter gray, and long times read `18m 40s` instead of `1120.8s`. The speed is hidden while a command runs, because the model is not writing then.
- **A subagent's report sits in its own box in the desktop app,** in slightly smaller, grayer text, so it no longer looks like Gray's own reply. Click its header to fold it.
- **Long chat lists and large chats open much faster.** Saved chat summaries are kept between runs instead of being read again from every file, and runs started by subagents are skipped after their first line.
- **Ctrl+B moves running commands to the background.** The turn carries on at once, and you hear when the command ends. `/jobs` now shows the command itself, opens its live output with enter and stops it with `u`.
- **`gray --bare` stops a command after 300 seconds unless it asks for longer.** There was no limit before, so one stuck command could hang a whole run.
- **Shortened output keeps more of the beginning.** One third now comes from the start and two thirds from the end, instead of one tenth and nine tenths, so first errors stay visible.
- **Images are saved as files next to the session, not as text inside it.** Each picture, video or audio clip goes into `~/.gray/sessions/<id>.media/` once, and the log points at it. Logs with images inside still open, and pruning a session deletes its media. Versions up to 0.2.62 cannot show images from logs written by this version.
- **`gray sessions list` stops reading once it has enough sessions.** It used to read every saved session before applying `--limit`. It now also leaves out sessions started by subagents, `-p` runs and other tools, as the resume picker does.
- **`gray --bare` says `bare` on the home screen,** where the plugin count normally is.
- **One-shot runs start faster.** Plugins that must be running at launch start together instead of one after another, and gray reads only the price fields it uses from the model catalog. Time before the first request went from about 285 ms to 236 ms with plugins, and from 82 ms to 47 ms with `--bare`.
- **Plugins can title shell commands.** A plugin can say that `cat shot.png` reads `Viewed shot.png` instead of `Ran cat shot.png`. gray on its own still says `Ran` for everything.
- **`bash` is the only tool the model gets.** Plugins could ask for up to three tools of their own next to it with `direct_tool`. That field is now ignored, and those tools run as `kit <name>` commands like every other plugin tool.
- **Plugin commands look like tools in the chat.** `kit web_search --query "rust news"` shows as `Searched "rust news"`, using the title each plugin already declares, and `kit` no longer appears. Web results show the title, link and a short snippet instead of raw JSON. This also covers commands that are piped, chained or given JSON.
- **MCP servers work like commands.** `kit photocraft` lists that server's tools and `kit photocraft doc_new --width 100` runs one. Lists and help use these names instead of `mcp__photocraft__doc_new`, which still works. A wrong tool name now shows what the server has.
- **The whole default system prompt is "You are gray. Be ambitious about the outcome, conservative about complexity."** This applies in normal mode and `--bare`. The working-style rules, editing example, model name, working directory and list of plugin commands that gray used to add are gone. Project `AGENTS.md` files and plugins still add their own context in normal mode, and a system prompt you edited yourself is kept.
- **The voice waveform is mirrored and has twice the detail.** It fades at both ends and glows brighter the louder you speak. With text already in the input box, it gets its own row below the text instead of being squeezed against the edge.

### Fixed
- **A long reply is no longer cut off a minute after a reconnect.** The time limit now runs from the last text received, not from the first failure.
- **A model that keeps hitting its output limit in the middle of a command stops after three tries,** where it used to repeat until the turn ran out.
- **Very long commands run.** Commands over about 128 KB failed on Linux because they did not fit in one argument.
- **Compaction keeps recent commands and their results,** and it no longer runs again and again when a chat is still large afterwards.
- **`/compact` in a short chat says why it did nothing.**
- **The model button no longer disappears for a chat on another machine.** It stays when the machine is slow, cannot be reached or runs an older Gray, and the menu says what is wrong.
- **An update no longer stops monitors and background commands.** The desktop app closed a chat's engine while they were still running and left "3 monitors" on screen with nothing behind it. A running monitor is now a line you can open.
- **You can right-click any picture** in a chat or the side panel to copy it, save it, copy its path or open it in another app. Before, this only worked in the full view.
- **JPEGs that store each color separately no longer turn green** when Gray shrinks them for the model. The desktop app's browser pane turned green the same way with Chrome 161.
- **You can select text in your own messages** in the desktop app, and in error and warning notices, by dragging or double-clicking as in replies. A selection can run from your message into the reply, and a right-click offers Copy and Add to message.
- **The limit card names the provider that hit the limit** and gives its reset time to the second. Before, switching models afterwards could rename it.
- **The desktop app can ask you for a secret.** An agent that needs an API key now gets a box you type it into, with a choice to save it or keep it for this session. Before, the question had no box or was refused.
- **Hiding secrets no longer breaks ordinary code.** Only the value is replaced, so quotes, commas and brackets around it stay, and code such as `token: String` or `config.api_key` is left alone.
- **Resizing the terminal no longer leaves duplicate progress lines** when the window quickly returns to its original size.
- **Long shell commands work on Windows.** Commands over about 32 KB failed to start, and some shorter ones arrived cut off. They now reach Git Bash whole.
- **`--stdio` exits on Windows when its input closes.** With plugins loaded it used to hang.
- **Adding an account has a button.** Each provider in Settings > Accounts ends with Add account, which asks for a name and starts the sign-in. It was hidden in a menu and left a half-typed command in the terminal. Connect another provider opens the list of ones you haven't connected.
- Signing in to an account happens in a window in the app, which opens the page in your browser, takes a code if there is one and says when the account is connected. The terminal panel has a close button.
- **`/cd` moves the chat itself.** In the app it opens a folder picker, or takes a path, and the chat carries on in the new folder. It no longer asks you to quit Gray and paste a command.
- **Chats on an API key no longer show a subscription's limits.** A reopened or followed chat could show Devin's usage when Devin offered a model with the same name.
- **Settings saved by PowerShell or Notepad load.** Both can add an invisible marker to the start of a file or save it as UTF-16, and Gray ignored such `config.json`, theme, keybinding and `AGENTS.md` files.
- **Images open from Git Bash paths on Windows.** `/c/...` and `/tmp/...` now work, as well as `C:\...`.
- **Subagents start on Windows when Gray is not on `PATH`.** Plugins are now told which Gray started them.
- **Background job notices on Windows can be used as written.** The stop command and log path now work inside Git Bash.
- **Two messages in one Gemini reply no longer run together.** Providers that come from a plugin now get a blank line between them, as the built-in ones do.
- **`/redo` works right after you resume a chat.** It used to say there was nothing to redo until you had sent a message.
- **Commands that leave a program running no longer hold up the reply for 30 seconds.**
- **A message sent with no model connected goes back to the message box,** and Stop returns queued messages in the order you sent them.
- **Very long provider errors show what the provider said** instead of only the status code.
- **`/plugin install` refuses plugins from unverified addresses.**
- **Parallel Bash commands no longer race to set the next working directory.** A single command still remembers `cd`. In `--bare`, every command starts in the original directory.
- **Restoring or deleting project rules updates the conversation.** Gray used to ignore a restored rule if it had appeared anywhere earlier in the chat.
- **`gray --bare -p` returns a quota error to the caller instead of waiting for a reset.** Temporary rate limits still retry.
- **Tables are redrawn when the window changes width.** Their borders used to be cut and wrapped.
- **Chats with many images no longer get stuck on "an image in the conversation could not be processed".** Images wider or taller than 2000 pixels are now shrunk before they are sent.
- **Multi-line pastes no longer auto-send every line.** Terminals that deliver pasted text as rapid keystrokes instead of a bracketed paste (such as Windows terminals) used to submit the first line and queue the rest as separate follow-up messages. Rapid bursts with newlines are now coalesced into a single paste.
- **Voice stays inside the input box.** The recording and transcribing row was painted across the whole window and covered the line above the box. The timer and waveform now take the placeholder's place, or the box's bottom row when you have typed something.
- **Commands that run at the same time each show their own duration.** Every card used to show the time of the slowest one.
- **Servers started with `&` keep working after the command returns.** gray closed their output pipe after 2 seconds, so a server that logs to the terminal answered once and then failed. They now also keep working after gray exits.
- Links in long chats stay clickable in Ghostty. gray used one link slot per letter and per image cell, so Ghostty ran out and dropped the rest.
- Links also work on text printed while a menu window was open, on wrapped lines that contain bullets or curly quotes, and on paths with a line number such as `main.rs:12`.
- Recap cards use the new width after the window is resized.
- **`sleep 9; cat shot.png` shows the picture** instead of printing the file's raw bytes. Only `&&` before the `cat` worked until now. gray also no longer shows an old picture while the command before it is still running.
- **You can sign in to Claude, Codex, Devin and Antigravity without leaving gray.** Picking one while signed out used to stop at a dead-end message. Press enter to sign in there, and setup continues by itself. A signed-out turn now says what to run instead of talking about API keys.
- **The claude, cursor, grok, muse and opencode plugins no longer start with every session.** Their manifest name differs from their install name, so gray ignored the cached manifest and started all five each time. They now start when you use them.
- **Plan mode and goal reminders reach the model.** Plugins send them through `agent/before_start`, which lean mode skipped, and lean mode was on by default.
- **Old session lock files no longer slow every message.** gray never deleted `<id>.open`, so a busy home collected thousands of them and every check for running sessions opened each one. They now go away when a session closes, and the resume picker clears leftovers. Plugins are also asked for their prompt notes together.
- **Command output, code and diffs refit when the window is resized.** They kept the line breaks of the width they were first shown at.
- **Vim mode works before the first message.** Plugins only saw key presses once a conversation had started.
- **The cache timer clears when the cache expires.** It used to freeze on the last second, and it did not notice when gray had refreshed the cache in the background. It also shows for ACP providers that report zero cached tokens.
- **`gray --bare` tells the model to start servers in their own command.** A timeout stops everything the stuck command started, and nothing warned the model to keep servers apart.
- **A long run survives when its summary does not fit either.** The request for the summary could overflow like the conversation it was meant to shorten, and the run ended. Long blocks in it are now cut until it fits.
- **`gray -p` asks again after an empty reply,** at most twice, instead of failing.
- **The chosen effort is kept when a provider rejects the extra reasoning fields.** Only those fields are dropped now, and `reasoning_effort` stays unless it is refused as well.
- **A long error from a plugin provider no longer crashes the turn** when it is cut in the middle of a character.
- **`/plugin install` no longer installs an unverified community plugin without asking.** It stops and names the command that accepts the risk.
- **The plugin scanner reads every file.** A plugin with many harmless findings could hide a serious one in a later file.
- **`/redo` repairs an `/undo` that failed partway,** so files that had already changed are put back.
- **Deleting or pruning a chat also deletes its saved system prompt and account name.**
- **A composer action that prints a lot no longer hangs.** Its output is read while it runs.
- **Programs that drive Gray over stdio get one final result for every request,** including commands and empty prompts sent during a turn.
- **Stdio clients are told when a compaction ends without a summary,** with a `compact_skipped` row, instead of waiting for ever.
- **`gray update` no longer says "updated" when the installer could not be downloaded.** It reports the error instead.
- **Compacting on a Codex plan no longer re-reads the whole chat without the cache.** Codex caches one thread at a time, so the summary is now asked for on the chat's own thread, between steps, instead of beside it.
- **A cache miss after compaction is labeled as one.** It used to say the history was rewritten.
- **Connected providers show in Settings on a new install,** and a failed connection says why.
- **Scrolling a long chat in the terminal is steady,** and dialogs no longer draw a second message box behind them.
- **A plugin command that hangs can be stopped with Esc or Ctrl+C,** and its error names the plugin and the command.
- **A chat's background process ends with it** after Gray is killed, instead of staying behind.

- **A command that finished is no longer thrown away when the connection drops.** When a provider cut the stream right after a complete command, Gray used to retry the whole turn five times and then fail; it now runs the command.
- **Switching model or effort during a turn takes effect at the next step,** instead of waiting for the turn to end. The Effort and Fast labels change as soon as you pick.
- **Gray's own commands look like tools in the desktop app.** `gray memory list` shows as Memory List with its own icon, the way `kit` calls already did.
- **`/restart` in the desktop app no longer blocks the chat.** It said nothing useful and every later message waited forever. It now says to restart Gray from the app.
- **`--max-cost-usd` still stops a turn after you switch models.** The switch used to drop the limit until the turn ended.
- **The logo fades evenly** as it appears and disappears. It was drawn as separate strokes, so the overlaps showed.
- **Esc on a confirmation in Settings closes only the confirmation,** not the whole settings window.
- **The hint under a permission question matches the option you are on.** Deny showed a scope hint even though it has no scopes.
- **A pipeline that ends with a blank line reports its exit codes** like any other, so `false | true` explains which part failed.

### Removed
- **Lean mode is no longer a setting.** It was already the default. `--lean` is still accepted and does nothing; the `lean` config field and `GRAY_LEAN` are ignored.
- **Environment variables that duplicated a flag or config field, or that nothing used:** `GRAY_BASH_TIMEOUT_SECS`, `GRAY_CONTEXT_KEEP`, `GRAY_CONTEXT_RESERVE`, `GRAY_FAST`, `GRAY_MAX_COST_USD`, `GRAY_MAX_TURNS`, `GRAY_NO_RESUME`, `GRAY_NO_SPILL` and `GRAY_REASONING_REPLAY`.

## [0.2.62] - 2026-12-20

### Fixed
- **ChatGPT plan authorization URL is no longer truncated.** The authorizing dialog now wraps `verification_uri` and sizes its height for the wrapped lines instead of clipping the URL after `client_id=dynamic_agent_client`.
- **Opening OAuth links on Windows no longer truncates at `&`.** `open_in_browser` now uses `rundll32 url.dll,FileProtocolHandler` instead of `cmd /c start`, which split query strings at `&` and caused ChatGPT sign-in to fail with `invalid_authorize_request`.
- **Adding a login in `/models` no longer freezes on Windows.** The embedded login PTY now replies to ConPTY cursor-position queries (`ESC[6n` / `ESC[?6n`), preventing the `portable-pty` 0.9 `PSEUDOCONSOLE_INHERIT_CURSOR` startup deadlock.
- **Thinking-only `EndTurn` replies no longer show a provider error.** When the model finishes with `StopReason::EndTurn`, thinking emitted, and no text or tool call, gray drops the empty assistant message and ends the turn cleanly instead of blaming the provider URL.

## [0.2.61] - 2026-12-19

### Added
- **Images and file paths in the transcript are clickable.** Every inline image preview links to its file, and any absolute or `~/` path that exists on disk links to that file, in tool rows, command output and replies. In Ghostty and other terminals with OSC 8 links, ctrl+click opens it with your system's default app for that file type; gray never picks the app.

### Fixed
- **Large images no longer push older ones out of context.** Images over 512 KB are scaled to 1568 px on the long edge, the largest size the model uses anyway, and re-encoded when that makes them smaller. A 1.6 MB screenshot now costs about 340 KB of the 20 MB request budget.
- **Launching a daemon doesn't cost a round.** A command like `(nohup app &)` used to be moved to the background, and the model then waited for a finish notice. It now returns at once with the running process group and the command to stop it.
- **Compaction summaries stop tagging correct lines.** Summaries were tagged `[check: …]` whenever they paraphrased a path or command, or cited a source line number such as L711. Only a line that claims success for a tool call that failed is tagged now.

### Removed
- **The transcript no longer has a special card for `request_user_input` results.** The tool itself is gone from the essentials plugin.

## [0.2.60] - 2026-12-19

### Added
- **`/undo` restores the files the turn changed, and Ctrl+Z runs it.** Before and after every turn, gray records the working directory in a separate git object store under `~/.gray/snapshot`, the way opencode does. Undo puts back every file the dropped turn touched, deletes files it created and puts your prompt back in the input box so you can edit and resend it. It only covers files inside a git worktree, never ignored files or untracked files over 2 MB, and it does nothing when gray runs in your home folder. Your repository's index, branches and commits are never touched. Effects outside files, such as commits, installs or running processes, are not reversed. Files are restored only for turns made since gray started, so after reopening a session `/undo` drops the messages alone.
- **`/redo` brings back a turn that `/undo` dropped,** with its messages and its files, until you send the next prompt.

### Fixed
- **`/undo` and `/retry` drop the whole turn.** They cut at the last message with the user role, which after any tool call was a tool result, so they removed only the final reply and left half the turn in context. They now cut at your last prompt.
- **Screenshots and other media from `kit` tools reach the model again.** Since 0.2.51 every plugin tool runs as a `kit` command inside `bash`, which kept only the text of the reply and dropped images, video and audio. They are now attached to the `bash` result, up to the latest eight images and eight media files per result.
- **Model spend reported by `kit` tools counts toward the turn.** The same path also dropped the usage a tool reports.
- **`~/.gray/running` no longer fills up with dead processes.** Headless runs that were killed left their row behind forever; each new run now removes the rows of processes that are gone.
- **`sidecar-stderr.log` rolls over at 10 MB,** keeping one older file.
- **Updated plugins are picked up on the next launch.** Gray compared its cached plugin manifests against the date of `plugin.sh`, which release tarballs ship with a 1970 date, so a plugin update could keep serving the old tool list and guidance indefinitely. The cache now also checks the plugin's binary.
- **Cut bash output comes with one correct command for reading the rest.** A leftover paging hint told the model to use `skip=N` with a `sed` command that has no such option.
- **ACP agents that report only their context size no longer show a false cache miss.**
- **`/context` counts only the tools the model actually receives.** It used to count the tools behind kit too, showing about 40k of tools and 0 of messages.
- **Resuming a session doesn't resend the kit menu** when the conversation already has it.
- **A background job's finish notice gives the job's own run time.** It used to measure until the notice was delivered, so a 3-second job that ended during a long call was reported as taking 9 seconds.
- **`/undo` only touches files in its own folder.** Snapshots of one worktree share a store, and a second session capturing a sibling folder during your turn made that folder's files look new, so undo could delete them.
- **Snapshots never write to an index chosen through `GIT_INDEX_FILE`,** which git hooks and some tools set. Snapshot staging and restores used to land in that index instead of gray's own.
- **Undo refuses file names it can't represent exactly** instead of approximating them, which could restore or delete a different file with a similar name.
- **Images from a `kit` tool aren't dropped when a turn starts mid-call.** A request could pick up the new turn with the old turn's number and have its attachments discarded as stale.
- **`kit <tool> --help` shows the fields inside nested arguments,** so a model can fill in `kit request_user_input` on the first try instead of guessing at the shape of each question.

### Changed
- **Gray no longer names any desktop tool.** The GUI instructions in the `bash` description pointed at a `kit` JSON tool that 0.2.51 removed. That guidance belongs to the plugin that provides the tools.
- **The kit menu is shorter and still says what each tool is for.** Tools that share a prefix with two or more others collapse to one line, such as `comms_{join, say, dm, ...}`, because their names explain them. Tools that stand alone or in pairs keep a one-line description, and MCP tools collapse to one line per server. On a machine with many plugins the menu went from 7.8k to 2.9k characters.
- **The kit notice tells models to prefer a kit tool over a raw shell utility** when one covers the job, and that images come back attached to the `bash` result.
- **A smaller gray with the same behaviour.** This release removes duplicated helpers and several niche extras. The agent loop, compaction, resume, plugins, kit, providers, logins, `/models`, headless mode and the stdio protocol work as before. `/model <id>` now shows the same receipt as the picker, including effort.
- **Bash results say only what the model can use.** A successful command returns its output and nothing else. A failure starts with `exit N`, and a pipe whose earlier stage failed names it, as in ``…`false` failed (exit 1)``. Run times, line counts and the log path are gone unless the output was cut, and the notes about background jobs and carriage-return output appear once instead of on every later result. The `bash` description is down to what the model cannot guess: calls run concurrently, a slow command moves to the background at its timeout, and the model is woken when it finishes.
- **Every bash call in one message runs concurrently.** Gray used to guess from the command text whether a call was read-only and ran the rest one after another, which serialised most real batches.
- **The turn loop no longer adds its own messages.** The warnings about repeated identical calls and the abort after twelve of them, the abort after twenty rounds of waiting on background jobs, the silent re-asks after an empty reply and the nudge for replies that sound like they promise a tool call are gone. In practice they fired mostly when the model was correctly waiting on a background job.
- **A plugin's long context lines are sent once per conversation,** even when other lines in the same block change from turn to turn.
- **Bash boxes in the TUI read `Ran <command>`,** with a failed exit flagged in the title and the model-only status lines hidden. The read, list and search titles and the second shell parser behind them are gone.
- **Idle cache warming needs prices.** For models without a known price, such as subscriptions, gray keeps the prompt cache warm only while a turn is running, instead of re-sending the conversation for up to thirty minutes after you stop.
- **OpenRouter is the only model catalog.** Context windows, prices and capability flags come from its 0.9 MB list. The models.dev and LiteLLM catalogs (11 MB together, mostly for models nobody runs) are no longer downloaded. The price tiers above 200k tokens, which only models.dev listed, are gone from cost estimates.

### Removed
- **The `--cache-read-price` and `--cache-write-price` flags.** With `--input-price`, cached and cache-write input tokens are now priced at the input rate. Without explicit prices, the model catalog prices them as before.
- **The `GRAY_NO_SOFT_ELIDE` and `GRAY_LAZY_PLUGINS` switches.** Soft elision and lazy plugin startup are always on, which was already the default.
- **The migration of `plugins/commands.json`,** a file that existed only between September 22 and October 5. It ran at the start of fourteen plugin commands.
- **Undocumented environment overrides.** `GRAY_BACKGROUND_COMPACTION` and `GRAY_COMPACTION_MODEL` are gone. Set these values in `config.json` instead. `GRAY_TURN_RETRY_DELAY_MS`, `GRAY_PROVIDER_STALL_SECS` and `GRAY_PROVIDER_RETRY_STALL_SECS` are gone too, and their built-in defaults apply.

## [0.2.52] - 2026-12-16

### Changed
- **Plugins choose their own direct tool.** Gray's only built-in JSON tool is `bash`. A plugin can mark one tool `"direct_tool": true` to have it sent to the model as a JSON tool, with at most three across all plugins; the rest stay behind `kit`. `/plugins` shows which plugins declare one. Versions of gray-essentials that do not mark `request_user_input` as direct serve it through `kit`. The older `"direct"` field that some plugins still set is ignored.
- **The answer card follows the shape of a tool call, not its name.** Any tool that takes `questions` and returns `answers` gets the card, also when a session is reopened.

## [0.2.51] - 2026-12-16

### Changed
- **Models get two JSON tools: `bash` and `request_user_input`.** The built-in file tools (read, write, edit, search and patch) and `--file-tools` are gone. Every plugin, MCP and host tool runs as a `kit <name> --flag value` command inside `bash`. `request_user_input` stays a direct call, so asking a question no longer triggers a bash permission prompt or the bash timeout.
- **The `bash` description carries GUI guidance only when desktop tools are loaded.** Headless, `-p` and `--bare` sessions and sessions without gray-desktop or gray-hands no longer receive xdotool, scrot and spreadsheet instructions. With desktop tools loaded, the description points at them instead of xdotool and scrot.

### Fixed
- **Reopening a session keeps its prompt cache.** The first turn saves the system prompt, and a reopened session on the same model reuses it. Changes such as a new git branch arrive as a context update at the end of the conversation instead of rewriting the system prompt.
- **Plugins keep their context on long Claude sessions.** Thinking blocks are shrunk to fit the plugin context frame and restored afterwards.
- **A hangup finishes saving the turn before Gray exits.** The dead-terminal watchdog used to force-exit after two seconds while cleanup was still running.
- **`/settings` and the compaction model picker report a failed save** instead of silently ignoring it.
- **`--bare --dump-manifest` prints an empty list.**
- **"cache warm disabled" is logged once** instead of on every agent build.

## [0.2.50] - 2026-12-14

### Fixed
- **Antigravity context-only usage ticks no longer trigger false "Cache miss" warnings.** Providers that omit cache counters are distinct from providers that report zero cache hits, OpenAI-compatible streams forward cache read and write counters, and the cold-cache footer points at `/continue`.
- **Recap cards leave a blank line after themselves and wrap paragraphs to the terminal width.**
- **`/models` and `/settings` open immediately during an active turn** and apply model, provider removal, or login changes once the turn finishes before draining queued inputs.
- **Queued image attachments survive turns started by idle subagent wakes.**
- **Headless print mode enforces `--max-requests`, `--max-turns`, `--max-wall-secs`, and `--max-cost-usd` uniformly across plain `-p` and `-p --json`** with cache-aware pricing, `budget_exhausted` error classification, and OpenAI reasoning telemetry under `accounting.provider`.
- **Windows stdio and prompt turns run with an 8 MiB stack and boxed entry futures** to prevent debug-build stack overflows.
- **The bottom bar, the input box and the status pill stay still while reasoning streams.** Every finished thinking line moved up into the transcript and left the area above the input box one row shorter until the next line began, so the bottom of the screen hopped each time the model paused after a line.
- **Deleting a custom endpoint keeps the saved key when another provider serves the same URL.** Removing a duplicate of a built-in provider, such as `api.z.ai` next to "Z.AI Coding Plan", no longer disconnects the built-in one.
- **Gray no longer takes down Ghostty 1.1 windows.** Ghostty before 1.2 runs out of memory reflowing rows that carry clickable links when the window is resized, and the window closes with the session inside it. Links stay plain underlined text on those versions; Ghostty 1.2 and later and other terminals keep clickable links.
- **A session file whose last record lost its trailing newline keeps that record.** Gray used to cut the unterminated line off before the next append; it now finishes the line when the record is complete. One session store is shared per process, so turns no longer race separate copies of the append state.
- **A `gray -p` run that fails after saving its session prints how to resume it.**
- **Replies no longer stall after a punctuation-only chunk.** Only the punctuation waits for the next text chunk.
- **Bash calls batch in parallel only when every stage of the pipeline is read-only** and the command has no `$(...)` or backticks.
- **The pre-expiry compaction is skipped when the prompt cache lives only a few minutes,** and refreshing logins reuses cached usage instead of refetching it.

### Changed
- **`cat` on image paths after another command shows the images,** and reading a binary file prints a notice instead of raw bytes.
- **The kit menu stays within a size budget** and points to `kit search` for the rest.
- **Tool-call progress streams by appending argument deltas** instead of copying the whole argument string on every chunk.
- **The desktop GUI has a redesigned chrome, timeline, panels and theme.**

## [0.2.45] - 2026-12-11

### Fixed
- **Ctrl+F in `/models` says "no fast mode for <model>" when the highlighted model has no fast variant,** instead of silently doing nothing. Claude subscription models do not offer fast mode.

## [0.2.44] - 2026-12-11

### Fixed
- **Typing a filter in `/models` keeps you on the provider you were in.** Short queries such as "op" also match provider names like Copilot and OpenCode, which used to throw the rail to the first match and never bring it back. The picker now filters the current provider's models when they match, still jumps when the query only names another provider, and returns to where you started when the filter is cleared.
- **Claude Opus 5.5 reaches XHigh and Max again on Claude subscription.** Antigravity serves the same model id capped at High, and its model list overwrote the subscription's effort levels once it loaded. The picker now reloads the levels of whichever provider you are viewing.
- **Print-mode errors say "via /models" instead of "via <path>".**
- **`--max-requests` help says it requires `--json`.**

### Added
- **`gray sessions list [--all] [--limit N]`** lists saved sessions, newest first.

## [0.2.43] - 2026-12-09

### Fixed
- **Text selection and wheel scrolling work at the prompt again.** Mouse reporting is now on only while the home strip or a completion menu is showing, so dragging selects text as usual. Clicking in the plain input box no longer moves the cursor.

## [0.2.42] - 2026-12-09

### Fixed
- **Mouse wheel scrolls your history again.** The first wheel tick at the prompt turns mouse reporting off so the terminal scrolls its own scrollback, and the next keypress turns it back on.

## [0.2.41] - 2026-12-08

### Added
- **Mouse clicks work at the prompt.** Click in the input box to place the cursor, and click a completion row to accept it. Mouse reporting stays on while the prompt is idle, so select text with Shift+drag.

## [0.2.40] - 2026-11-29

### Added
- **Goal and loop continuations render as cards.** The `/goal` status, list and show output, the goal and loop continuation lines, and plugin command receipts draw as the same cards as cron and background-job notices, with a progress bar and marked rows. Plugins send a structured `card` beside their plain `text`, so older hosts and headless runs still print text.

## [0.2.39] - 2026-11-29

### Changed
- **Tool cards show only the action.** Kit, plugin and MCP calls are titled by what they do (`Recall`, `Send`, `Fetch`, `Explore`) instead of `kit recall`, `comms_send` or `MCP codegraph codegraph explore`. Invocation names are unchanged.

### Fixed
- **The model picker's quota rows refresh properly.** A fresh usage reply now replaces the cached windows for each account instead of merging into them, so windows a provider stopped reporting and old rate-limit notes (`quota_event`, `quota`) no longer linger for 30 days. A window whose reset time has passed reads 0%.

## [0.2.38] - 2026-11-28

### Fixed
- **The startup logo keeps its proportions in every terminal.** The mark is rasterized at runtime from the pen geometry into Braille, sized from the terminal's real cell aspect, so it is no longer stretched on terminals whose cells differ from the one the old baked frames assumed.
- **The intro fills the whole screen with the theme background.** Rows below the logo no longer show the terminal's own background while the intro plays.
- **`kit` commands show their tool name.** A `kit recall` call renders as "Recall", the same way `gray` subcommands do.

### Changed
- **The logo is drawn in mid grey, with a glow at the pen tips while it draws.**

## [0.2.37] - 2026-11-28

### Fixed
- **The startup logo no longer renders as a solid block.** Blank cells in the Braille mark are drawn as spaces, so fonts that show empty Braille patterns as hollow dot grids no longer fill the whole logo rectangle.

## [0.2.36] - 2026-11-28

### Changed
- **`/continue` moved to the gray-essentials plugin.** The built-in command is gone; essentials 0.6.0 (default profile) provides it as the `continue` part with the same handoff text. `/new [first message]` is unchanged.

## [0.2.35] - 2026-11-28

### Fixed
- **Subscription limits stay visible and quota-blocked turns resume.** Account command output is collected without blocking on pipe capacity, cached usage survives a failed refresh, the Antigravity relay's quota warning is recognised, and structured reset hints reach auto-continue even after short retries run out.
- **`/continue` handoffs no longer show raw asterisks.** The quoted last request and reply drop markdown bold markers, which rendered literally in the plain-text user message.

## [0.2.34] - 2026-11-27

### Added
- **Masked ask prompts and fail-closed plugin hooks.** Plugins can ask the terminal UI for masked input through `host/ask` (`masked: true`) using the inline question panel, and manifests can declare `required_hooks` so a failed `tool/after` hook withholds tool output.
- **Claude Code plugins and provider presence.** Gray loads Claude Code plugins and tracks provider presence across sessions.

### Changed
- **Man-page help and stricter flag validation for `kit`.** `kit <tool> --help` now formats usage, required arguments, options, defaults, and stdin hints cleanly, rejects undeclared flags, errors on value-less flags, and supports repeatable list flags.
- **`kit` tool cards drop the `Ran` verb.** Tool cards now display `kit ...` directly, matching `gray <subcommand>` cards.
- **`/continue` always hands off into a fresh session.** Running `/continue` in an active chat now starts a fresh session carrying the last request, current state, and a `kit recall` command for earlier turns.
- **Cleaner pickers and ask prompts.** Pickers keep type-ahead and paste, ignore leading spaces in model and plugin filters, label the space key, and drop redundant `1-2 choose` hints and `value hidden` summaries from ask prompts.

### Fixed
- **Resize reflow capped at the last 1,000 rows.** Resizing a terminal or splitting a pane no longer replays the entire conversation history, preventing multi-second redraw stalls over Windows ConPTY.
- **ACP context accounting and tool-result images.** `gray-acp` prefers `usage_update` for single-call context sizing and attaches images returned by tools directly to the resolved MCP tool result.
- **Layout and popup polish.** The narrowed slash completion popup fits drawn matches, the plugin action banner reserves its own row above the composer, and pressing Enter on an unticked multi-select row ticks it before confirming.

## [0.2.33] - 2026-11-26

### Fixed
- **Login links open in full.** Long sign-in URLs wrap in the narrow login pane, so clicking one opened a truncated link. Ctrl+O now opens the complete URL, and the footer shows the key while a link is on screen.
- **Switching accounts takes effect mid-conversation for ACP providers.** `gray-acp` gains `Driver::reusable`, so a provider such as Antigravity retires a running session whose account no longer matches the current pick instead of serving the next turn from the old account.
- **The slash menu on the home screen fits its matches.** The dropdown below the input no longer pads itself with empty rows, and each command's description is cut to its first clause so usage syntax stays out of the menu.

### Changed
- **Bundle parts are picked with an arrow-key checklist.** `gray plugin install` for a bundle replaces the numbered prompt, which never showed the numbers, with an inline checklist: arrows move, space toggles, `a` toggles all, `d` restores the defaults, enter saves and esc cancels.

## [0.2.32] - 2026-11-25

### Fixed
- **Slash completion menu keeps a fixed height.** The menu above the input stays six rows tall while it is open, with matches next to the input, so the input no longer jumps as you type and the match count changes.

## [0.2.31] - 2026-11-25

### Fixed
- **Plugin `host/run` children are hidden workers.** Children spawned for plugins (such as context compaction summaries) now set `GRAY_HIDDEN_WORKER=1`, so they no longer show up as subagents or live sessions.

## [0.2.30] - 2026-11-25

### Added
- **Switchable bundle parts (`gray plugin parts`, `--parts`, `/plugins`).** Bundles expose toggleable parts in `$GRAY_HOME/plugins/parts.json`, with interactive part toggling in `/plugins`, `gray plugin enable|disable <bundle>/<part>`, and `gray plugin install <bundle> --parts a,b`.

### Changed
- **Index-driven plugin retirement and migration.** Retired standalone plugin names resolve dynamically from the live index, preserving previous enabled/disabled state, settings, and completions across bundle migrations.
- **Bundle-part CLI alias routing.** Running `gray <old-name>` forwards to the owning bundle with the part name prepended, and `gray update --everything` resolves its target command dynamically.

## [0.2.29] - 2026-11-23

### Added
- **Profile-aware plugin sync (`gray plugin sync`).** Installers now record a profile (`default`, `bare`, or `custom`) and sync the default plugin bundle from `gray.alignment.id/plugins/index.json`, respecting user tombstones and automatically retiring superseded plugins.

### Changed
- **Consolidated UX bundle (`extras`).** `quality-of-life`, `vim`, `themes`, `permissions`, and `questions` now map to `gray-extras`, preserving existing settings and `vim_mode` when migrating.

### Fixed
- **Restored the Logins strip in `/models`.** Multi-account subscription management, per-login usage, and pool strategy selection are back inside `/models` for Antigravity, Claude, and Devin subscriptions.
- **Duplicate and stale away Recap cards.** Away recaps no longer duplicate or persist stale cards across turns.

## [0.2.28] - 2026-11-21

### Added
- **Inline slash commands in the terminal composer.** Type `hello /skills` and press Tab to open Skills without losing `hello`. Enter still sends the draft. Run commands that take arguments on their own, for example `/sessions 2d`.
- **Subscription usage warnings** at 75%, 90%, and 95% of a usage window, scoped to the login serving the request.

### Changed
- Connected providers appear first in the model picker, and ChatGPT plan credentials migrate to the bundled Codex provider.
- Question dialogs support free-text questions, more options as screen space allows, and Shift+Tab to go back.
- Responses models receive attached videos as contact sheets. Host one-shot completions run in isolation.

### Fixed
- Toolbox run cards show the actual tool name, and sub-second tool times display in milliseconds.
- Live thinking no longer stalls on asterisks, and in-turn compaction no longer triggers a misleading cache-miss warning.
- Separate reasoning summaries render as separate paragraphs, and the intro uses the active theme background.
- The model picker clears its usage-refresh indicator when the request finishes. Plugin commands can declare their own completions instead of sharing the plugin-wide list.
- The Sessions picker keeps `Ctrl+D` visible on narrow terminals, and quota waits show one status line instead of repeated warnings.

## [0.2.27] - 2026-11-19

### Added
- **Tool run times.** Finished tool cards show `· ran for <duration>` in their header, including bash cards in resumed sessions, and the `Running …` row above the input shows a live timer. Background bash starts are skipped.
- **Session picker time window.** The picker scans newest-first within a time window; `^t` widens it, and `/sessions Nd` sets it directly.

### Changed
- **Resumed chats open at the latest message.** Gray finds the latest session newest-first and stops early, replays only the tail of a resumed chat, and paints it in one pass; a 116 MB session now shows its last messages after 1.8 s instead of 12 s.
- **Faster session lookup.** Session ids resolve from file names instead of summarizing every session, and existence checks no longer load a session twice.
- **The session picker previews the session name or its first message**, never the latest one, and keeps the original first message after compaction.
- **Presence reports raw time since last activity** when focus returns; recap logic now lives in the quality-of-life plugin.
- **Edit results are one line.** A successful edit reports the path and edit count without a diff, and bash output keeps mostly the tail.
- **Reasoning is stored exactly as streamed** and non-empty reasoning is replayed; `GRAY_REASONING_REPLAY=0` still opts out.

### Removed
- **The opt-in harness controls from 0.2.26:** `GRAY_PRUNE_TOOL_OUTPUT`, `GRAY_BASH_YIELD_SECS`, `GRAY_FINISH_CHECK` and `GRAY_ENV_SNAPSHOT`. `--file-tools` dialects stay, opt-in.
- **The directory listing on the session card.**

## [0.2.26] - 2026-11-17

### Added
- **Per-model file tool dialects (`--file-tools[=plain|claude|codex|auto]`, `GRAY_FILE_TOOLS`).** Exposes `Read`/`Edit`/`Write`/`Grep`/`Glob` in Claude Code shapes (`claude`), Codex's all-or-nothing `apply_patch` grammar (`codex`), or chooses per model family (`auto`).
- **Opt-in harness controls for long runs.** `GRAY_PRUNE_TOOL_OUTPUT=1` trims older tool results to head/tail with a spill file before compaction, `GRAY_BASH_YIELD_SECS=N` yields long commands to a background job, and `-p` gains `GRAY_FINISH_CHECK=1` and `GRAY_ENV_SNAPSHOT=1`.
- **Idle cache warming and verifiable compaction.** `cache_warming` keeps prompt caches warm while idle (off for `-p`, disarms on failed ping or cache miss), and compaction keeps the last 4 turns with `M`/`T`/`L` records and summary linting.
- **Anthropic adaptive thinking.** Uses adaptive thinking and `output_config.effort` on Claude 4.6+ and 5.x while keeping `budget_tokens` on older and non-Claude models.

### Changed
- **Toolbox is on by default and inline tool output grows to 32 KiB (`tool_inline_bytes`).** Keeps the plugin/MCP long tail behind `toolbox` while fitting larger inline tool results.
- **Harness loop reliability.** Adds cutoff recovery nudges, schema-guided tool-argument repair, per-call repeat nudges, context-edge output caps, gitignore-aware directory trees, and `~/.gray/prompt/custom.md` in the system prompt.
- **Home layout and Fast mode UI.** Pins home notice rows to the bottom of the screen with a single clickable notice strip under the prompt, and updates the model picker Fast mode toggle (`Ctrl+F`) and labels.

### Fixed
- **Responses API tool calls stay adjacent to their outputs.** Hoists each `function_call_output` directly after its `function_call` run and inserts in-place stubs for missing outputs so strict upstreams accept the turn.
- **Refreshed plugin manifests, cleaner resume, and explicit flag overrides.** Refreshes a cached `<name>-manifest.json` when the plugin binary is newer, records `.ended` sidecars and answers orphaned tool calls in place on resume, and honors explicit `--model`, `--provider`, and context flags over inherited pins or `--bare` defaults.
- **Cooling accounts and logins.** Treats cooling-account credential errors as quota waits, refreshes usage only after a successful account switch (`r` refreshes for real), pins long usage notes to a short fallback, and probes early on quota errors in `-p` mode.

## [0.2.25] - 2026-11-15

### Changed
- **Subagent cards show the full prompt.** Tool-card templates gain a `full` filter that renders a field's whole text, wrapped, and a dotted path into an array (`tasks.prompt`) joins every item, so a fan-out shows each child's prompt instead of the first line cut off.

### Fixed
- **Images viewed with `cat` show a thumbnail and an underlined path.** A `~/` path was joined onto the working directory, so the image was never found; the Viewed path now uses the same underlined path style as other file cards.
- **Subscription providers no longer time out while the sidecar checks its accounts.** `provider/chat` setup had 30s, which a cold probe of two pooled accounts already exceeds; it now has 180s, and the error says "provider unavailable" instead of blaming the credential twice.

## [0.2.24] - 2026-11-15

### Added
- **`/continue`.** Carries the current chat into a fresh chat, with its last request, where it left off and a `kit recall` pointer to the earlier turns. In an empty chat it picks up the latest chat from this folder. `/continue <session> <message>` continues a named session; a first word only counts as a session on an exact id match.
- **Plugins reload after an update without restarting gray.** When a plugin's binary is replaced on disk, the next request shuts the old process down, starts the new one and re-reads its commands and tools.
- **`/models` says when usage numbers are cached, and how old they are.**

### Changed
- **Quality-of-life conveniences moved into the `quality-of-life` plugin 0.2.0.** Recap, auto-continue, the break reminder, notifications, auto-title, suggestions, templates, issue links, the interrupted hint and session cleanup now run on the plugin host API instead of in core; core keeps only the generic host methods they need. Upgrading installs the quality-of-life plugin once so the moved features keep working; new installs can add it with `gray plugin install quality-of-life`.
- **The "you announced work but stopped" nudge only fires when the turn's last line announces work.**

### Fixed
- **Plugins get `GRAY_HOME`.** Plugin, command and provider processes now receive gray's home directory, so plugins on Windows resolve it; other child processes no longer inherit it.
- **A missing provider connection names the installed ones**, so a renamed plugin's new id is visible instead of guessed.
- **A failed plugin widget says why**, quoting the plugin's last output, and a plugin that writes a lot to stderr no longer hangs.
- **Interrupting a turn over `--stdio` stops it immediately** instead of retrying the provider until it gives up.
- **No `gray cron` polling for users without scheduled jobs**, and a failed check retries in 30s instead of every 5s.
- **Token-expiry retry, compaction failure counting and the plugin-boot timeout message** were replaced with root-cause fixes.
- **A composer action's message no longer runs into the text already on that row.** The banner above the prompt painted only its own inset, so a plugin notice or the home toast kept its first few characters to the left of the message (`pluginNo whisper model · enter to download`). It now blanks the whole row first.

## [0.2.23] - 2026-11-15

### Fixed
- **An installed plugin's commands carry their description in the slash menu.** The installer copied only what the plugin's own manifest declared, so 93 of the 154 registry plugins installed with no description and every one of their slash commands rendered blank; the index already published one for each of them. Install and update now fill a missing top-level `description` from the index entry, so `gray cmd list` and the slash menu show it.

## [0.2.22] - 2026-11-15

### Fixed
- **A plugin update keeps its lock entry and its manifest cache.** When the new build's `manifest` verb could not be read, the update still recorded the plugin — with an empty `argv`, no `cli_argv` and no `<name>-manifest.json` — and reported it as updated. A provider plugin like claude then disappeared from `/models` with "selected provider connection is not installed or enabled" until `gray plugin install <name>` repaired it. The update now writes the runnable argv and `cli_argv` the install path writes, keeps the previous manifest cache when the probe cannot run, and reports the plugin as failed instead of updated.

## [0.2.21] - 2026-11-15

### Added
- **`/settings`**, with rows a plugin declares for itself.
- **`/models` lists every provider account.** Provider logins sit under the model list with the Gray account above it, a signed-out Claude login can be signed in again from its row, and each account's quota state is cached so the picker shows it without a fresh call.
- **A usage-limited turn continues by itself.** The REPL resumes 30 seconds after the reset with a countdown you can cancel, `gray -p` waits the reset out and keeps going, and both can run without the prompt.
- **Plugins declare command descriptions in the manifest**, and the slash menu shows the declared description for commands and subcommands instead of the plugin name.
- **Plugin actions can run on `turn_end`** with the answer in `GRAY_TURN_TEXT`.

### Changed
- **Resuming a session replays its prompt rows, context updates and subagent notices** the way they appeared live.
- **Tool cards lead with one thing:** subagent spawn cards show each child's model and effort, `subagent_check` and spawn bodies render as rows, error and stop cards keep a single header line, and a bash card that runs a gray CLI invocation drops the Ran/Running verb.
- **The away recap is a card under the compaction card**, and it triggers from the first key press when the terminal sends no focus events.
- **The composer widget holds its last good snapshot** instead of flashing a poll error over a running turn.
- **A new stream tail no longer draws a blank seam row above it.**

### Fixed
- **Plugin sidecars survive Ctrl+C** (#316): they run in their own process group on Windows, and a sidecar interrupted by the signal restarts quietly instead of reporting a crash.
- **`gray plugin update` updates prebuilt plugins from the registry** (#317), and a plugin name that is not installed gets the close installed names suggested.
- **A plugin release names the builds it does ship** when the current platform has none, and a self-managed plugin binary is no longer counted as a failed update.
- **The agent nudges itself once** when a tool-free turn promises an action and then stops.
- **Only real auth failures read as login expired;** quota and payment answers do not.
- **Compaction sizes its pre-expiry check from the real API token count**, so a large `context_keep` no longer forces needless work before the cache expires.
- **Smaller fixes:** issue links, prompt suggestions and vim operator counts; deduped injected context; a chat/completions fallback for a model the Responses route rejects; `quinn-udp` bumped for RUSTSEC-2026-0538.

## [0.2.20] - 2026-11-12

### Added
- **Plugins can bind keys in the prompt.** A plugin declares composer actions with default keys, `keybindings.json` can rebind them live, and a plugin command can run one as its key would. A running action shows its status above the prompt and its key hints beside it, and can type text into the prompt as it goes (`insert\t` lines on stderr; Gray sets `GRAY_ACTION_INSERT=1`). Voice dictation uses this to type each phrase as you pause.
- **Plugin pickers** can open over a running turn, show a multi-line footer, capture a key, and leave a blank row above an item (`gap_before`).
- **`gray -p -c`** continues the latest session from the current directory only.

### Changed
- **Every list picker uses the /models style**, including /help, /sessions and /jobs, with descriptions in one shared column. Modals keep the home screen visible behind them.
- **A picked theme shows as a card** with its swatches and sample text, confirmed by a toast; the theme picker opens mid-turn instead of queueing.
- **Default plugins install `voice` instead of `fsearch`.**
- **The system prompt lists only plugins without their own tools as bash CLIs.**
- **Context management has one owner for the budget.** Compaction is billed, runs before the cache expires even with a large `context_keep`, cache-miss notices use the provider's cache TTL, and a warning appears when a pinned context window forces needless compaction.
- **Release builds are smaller:** stripped, thin LTO, one codegen unit.

### Fixed
- **Quota and payment errors** are reported as quota exhausted instead of an auth failure, and clock-form quota resets count as a quota window.
- **Failures that were swallowed are reported:** config writes, model-part writes, an unreadable `lock.json`, and a responses stream that ends without `response.completed`.
- **A wrong-platform plugin binary** is named instead of failing to start, and a plugin installed under an old or merged name updates to its index entry.
- **The OpenAI stall timer** (120s) now fires before the read timeout.
- **Unknown shell commands run serially;** only known read-only commands batch in parallel.
- **Inbox entries reach the running turn** instead of waiting until after it.
- **Markdown output** keeps non-ASCII characters in file links and drops color when stdout is not a terminal; `strip_ansi` no longer slices inside a multibyte character.
- **The token estimate** no longer counts opaque thinking blobs.

## [0.2.18] - 2026-11-10

### Fixed
- **Auto-updated plugins no longer vanish.** `gray update` and the background auto-updater now re-adopt every plugin they update, the same way `gray plugin update` does, so the plugin's manifest is rewritten and the provider list refreshed. Before, an auto-update deleted a provider plugin's manifest without restoring it, and providers like Claude subscription dropped out of the model picker until the plugin was reinstalled.
- **Capability grants no longer race plugin installs.** Granting a plugin capability now holds the plugin registry lock, so a concurrent install can't be overwritten.

## [0.2.17] - 2026-11-10

### Fixed
- **Windows `plugin.sh` sidecars no longer fail with "gave no manifest".** The plugin builder prefers the native platform leg over the shell wrapper on Windows, and `.sh` sidecars get the shell's own directory on PATH with stderr captured, so Git-for-Windows-style installs resolve correctly.

## [0.2.16] - 2026-11-10

### Fixed
- **Context updates no longer resend the whole plugin context.** Memory, skills and subagent listings are injected as separate context blocks, so writing a memory no longer re-sends the entire skills listing on the next request.

### Changed
- **Project rules load without `gray trust`.** Every `AGENTS.md` / `CLAUDE.md` at or above the working directory now reaches the model, outermost first, plus `~/.claude/CLAUDE.md` when it exists; before, only the nearest file loaded and only in a trusted project, so with an empty trust list rules never loaded at all. The first turn shows a `Rules` line naming the files in use. `--bare` still loads nothing; `gray trust` now only gates a project's `.gray/prompts`.

## [0.2.15] - 2026-11-07

### Fixed
- **`--bare` carries no token ceilings or request caps.** Saved or environment context settings (`context_window`, `context_reserve`, `context_keep`, `compact_at`), `with_compact_ceiling`, the `--json` `compact_ceiling` progress row, and the default 32-request `--json` cap are all skipped under `--bare`.
- **`gray-ide` renamed to `gray-tui`.** Package, binary, crate path, data dir (`.gray/tui`), and `GRAY_TUI_*` environment variables now use `gray-tui`.

### Changed
- **Explicit state machines across composer, stdio, ask, markdown, and gray-tui.** Replaced coupled boolean/Option state tuples with explicit state types (`StreamRoundState`, `BackgroundSlot`, `AskDriver`, `StdioTurnState`, `CatalogState`, `ActiveToast`, `CellStyleState`).

## [0.2.14] - 2026-11-06

### Added
- **Plugins can complete their own arguments.** A plugin may write `plugins/<name>-completion.json` (`{"completion": ["verb", {"arg": "name", "description": "…"}]}`) and the slash popup picks it up as soon as the file changes, so arguments that change after install, like installed skill names, complete with descriptions. With the skills plugin, `/skills be-am…` now completes to `/skills be-ambitious`.

### Fixed
- **`--bare` no longer offers or runs plugin commands.** The slash popup listed every installed plugin's commands (and provider login shortcuts) under `--bare`, and typing one still ran the plugin, so `/skills` worked in bare gray.

### Changed
- **Compaction now writes a checkpoint instead of a loose summary.** The summarizer is asked for goal, progress, decisions, files, verbatim details and next steps, carries earlier summaries forward, and preserves user instructions in their words. This should reduce post-compact drift and re-reading on long sessions.

## [0.2.13] - 2026-11-06

### Added
- **Enter twice to send on a cold cache.** When the prompt cache has gone cold and sending would re-bill at least $0.50, the first Enter keeps your draft and shows what it costs (`Cache cold after 12m idle: sending re-bills 180k tokens (~$0.62)…`); Enter again on the same draft sends, or run `/compact` first. Commands, queued messages, `gray -p` and subscription (plugin-credentialed) providers never ask. Set `cold_confirm_usd` in `config.json` to change the threshold; `0` turns it off.

### Fixed
- **Warm pings now count as cache activity.** With cache warming on, gray called the cache cold 5 minutes after the last real request even though warm pings had kept it alive, and masked old tool output on the next turn, which itself broke the warm cache.
- **Lean mode keeps your project rules.** The nearest `AGENTS.md` / `CLAUDE.md` in a trusted project now reaches the model under lean mode (the default) too; lean still skips plugin prompt extras, and `--bare` still loads nothing.

### Changed
- **Skills left gray.** Bare gray has no skills: no discovery, no listing, no `/skills`, no `skill` hub entries or `github:`/`url:` skill specs. `gray plugin install skills` adds them all back; `gray plugin enable skills --global` keeps the listing on under lean mode.
- **The skills plugin lists the way Claude Code does.** Every skill name always appears, descriptions share 1% of the context window (1,536 characters each at most), and the least-used skills lose theirs first. The model loads a skill by name through a `skill` tool. `skills_auto` and `disabled_skills` in `config.json` are no longer read; `/skills on|off` and `enable|disable` now live in `skills-state.json`.

## [0.2.12] - 2026-11-03

### Added
- **`gray --dump-models`** prints the `/models` provider rail (plugins included) as JSON, and gray's stdio protocol exposes the same catalog via `list_models`. gray-ide uses it to fill its model picker.

### Changed
- Merges the 0.2.11 fixes into the split-god-files refactor line.

## [0.2.11] - 2026-11-01

### Fixed
- **Strict OpenAI-compatible servers work (Groq).** A 400 that names `prompt_cache_key` as rejected now replays the request once without it, on chat and Responses paths (#293).
- **An explicit `--api-key`/`GRAY_API_KEY` beats an inherited plugin provider.** A nested `gray -p` started from a plugin-backed session no longer silently routes to the parent's plugin.
- **Compaction summaries no longer poison claude-sub sessions** (#293). They are marked as side requests (`x-gray-isolated`) for plugin relays; needs gray-claude-sub 0.2.5.

## [0.2.10] - 2026-11-01

### Fixed
- **Over-cap images can never reach the API raw again.** `fit_image` returns
  `Fits`/`Refit`/`TooLarge` instead of one `Option` that conflated "already
  fits" with "couldn't fit" — an oversized image that can't be decoded or
  shrunk now becomes a text placeholder instead of 9MB of raw base64 that
  broke the stream. `image/*` Media blocks route through the same fitting,
  BMP decodes, and fitting covers the OpenAI chat and Responses paths.
- **pulldown-cmark 0.13.5** (RUSTSEC-2026-0414).

## [0.2.9] - 2026-10-30

### Changed
- **One "Asked" card per question.** Every plugin's `host/ask` draws a
  single card with the full question and its answer; `request_user_input`
  shows every question in full. The `echo` flag and the duplicate
  `request_user_input` card are gone.
- **Plugin `installed_at` is Unix seconds**, matching gray-pkg.
- **Large files split into child modules** with no behaviour change:
  `composer/mod.rs`, gray-ide `app.rs`, `openai.rs`, `session_store.rs`,
  `model_modal.rs` and `context/providers.rs`.

## [0.2.8] - 2026-10-28

### Added
- **Compaction model in `/context`.** A new Compaction row picks the model
  that writes summaries (`compaction_model` in config,
  `GRAY_COMPACTION_MODEL` in the environment). If it errors or returns
  nothing, the summary is retried on the chat model.

### Changed
- **A growing draft pushes the transcript up** instead of covering it, and
  deleting lines slides the input band back down.
- **Pasted images land at the caret** rather than the end of the draft.
- **README** drops dead commands and marks the ones plugins own.

### Fixed
- No black strips around question prompts or the `/` and `@` menus; their
  rows are painted edge to edge.
- A question or approval that opens while you're typing no longer takes
  your keystrokes as answers.
- `request_user_input` waits for the user instead of timing out after five
  minutes, and its modal closes when the question is no longer pending.
- `gray memory` shell calls and the native memory tool read as
  Remembered/Recalled/Forgot rows.
- kitty/Ghostty image previews no longer flash as a black box.

## [0.2.7] - 2026-10-27

### Changed
- **Tool approval moved to the `permissions` plugin.** The built-in
  per-tool consent prompt is gone from the binary; `gray-permissions`
  owns the `tool/before` approval gate (`/permissions`,
  read-only/auto/full modes) and is seeded by default on fresh
  installs. The prompt mirrors Devin CLI: Allow with a
  Once/Session/Project/Always scope slider, Bypass mode, and Deny —
  Deny and Esc cancel the whole turn, `e` edits a bash command and runs
  it, and Project/Always persist allow rules to `.gray/permissions.json`
  in the project or the user's home. `tool/before` plugins can return a
  `cancel` verdict to end the turn.
- **Plugin and MCP tool cards show their output.** Recall, memory,
  subagents and `mcp__*` cards used to render as a bare header; every tool
  now gets the numbered result body (head and tail past 40 lines), except
  `read`, `skill`, `request_user_input` and `discord_ui_schema`.
- **Redesigned approval and question prompt.** Borderless in the picker
  style and theme colors: the tool and its full command or path (wrapped,
  never truncated), the working directory dimmed, numbered options with
  1-N shortcuts. Approvals have no Other row. Options can carry a scope
  slider (left/right cycles the value, it ships as `scope:`), and a
  question marked `editable` lets `e` open the subject inline, shipping
  the edited text as `edited:`.
- **No more capability-consent nags.** A plugin's manifest declaration
  is the grant: the "declares ungranted capabilities … grant with gray
  plugin capabilities" warning is gone, along with the pending-consent
  state. Calls to host methods a plugin did *not* declare still fail
  `capability_not_granted`; `gray plugin capabilities` keeps showing
  the declared set.
- **Experimental background compaction is on by default.** It was
  opt-in in 0.2.6; disable with `GRAY_BACKGROUND_COMPACTION=0` or
  `"background_compaction": false`.
- **`/theme` runs through the gray-themes plugin** and crates/gray-ide
  is the IDE — the in-process prototype was dropped.

## [0.2.6] - 2026-10-27

### Added
- **Experimental background compaction.** Off by default; enable with
  `--background-compaction`, `GRAY_BACKGROUND_COMPACTION=1`, or the
  `background_compaction` config key.
  The summary is written in the background once context reaches 85% of the
  compaction point and swapped in when compaction is due, so the turn no
  longer waits on it. Known costs: with the devin-sub provider the summary
  request moves the live Devin conversation, so the next turn resends the
  history once; and the swap keeps only the messages added after the summary
  started, which can be less recent context than inline compaction keeps.
- **Read-only plugin tools run in parallel.** A plugin tool that
  declares `"read_only": true` in its manifest is batched with other
  read-only calls, the same way read-only bash already is.
- **Consent prompt.** Allow (left/right cycles the scope: Once,
  Session, command, Project, Always), Bypass mode (no more prompts
  this session) and Deny (tab adds a reason).

### Changed
- **Faster session saves and listing.** Saves no longer re-read the
  whole session file to find the next entry id (about 200 ms down to
  under 1 ms on a 51 MB session), and listing reads only a bounded
  head and tail of each file.
- **Faster streaming code blocks.** Syntax highlighting resumes from
  the open code block instead of re-highlighting from the first line
  on every chunk.
- **`request_user_input`** shows its question instead of
  `questions=[1 items]`, and no longer sits behind a permission
  prompt.

### Fixed
- **No more futile overflow compactions.** When reported usage is far
  above the transcript (Fusion via devin-sub reported 338k on a 256k
  window for a 24k transcript), gray compacted every turn without
  ever fitting. Compaction now runs only when the tokens it can free
  cover the overshoot.
- **Hopeless errors fail fast.** Weekly or monthly quota errors with
  no short reset hint, and content-policy refusals, no longer go
  through the whole-turn retry loop (up to about 13 minutes of
  backoff before the same failure).
- **Shell output keeps code intact.** Redaction stopped turning
  values after secret-looking names into `<redacted>` when they are
  Rust paths, templates, `$VAR` references, placeholders, short
  numbers or null-like literals, and file paths are no longer
  rewritten to `<path>` just because the same output held a secret.
  Real secrets are still redacted.
- **Plugin updates across a layout change.** An update that moves a
  plugin from a single binary to a launcher script no longer leaves
  it pointing at a file the new archive doesn't have.
- **Plugin reinstall** drops a stale command path and manifest from
  the old install.
- **`install.sh`** skips fsearch on platforms other than Linux x86_64.
- **`--bare` runs** (plugin workers such as memory distill) no longer
  show up as subagents.
- Unknown plugin capability warnings print once per process.

## [0.2.5] - 2026-10-25

### Added
- **`compact/before` plugin hook.** Right before any compaction
  (automatic, overflow or `/compact`) gray sends claiming plugins a
  `compact/before` request and waits up to 20s, so memory can save
  what the summary is about to drop. Failures are logged and
  compaction continues. Used by gray-memory >= 0.1.2; gray-gateway
  0.2.2 now requires memory.
- **Claude Code plugin skills.** Skills shipped by installed Claude
  Code plugins (latest install of each) and `~/.claude/skills` are
  discovered in gray and the IDE; plugins turned off in
  `enabledPlugins` (`settings.json`, overridden by
  `settings.local.json`) are skipped.

### Changed
- **Welcome screen.** No blank line under the title.

### Fixed
- **Auto-update reaches `gray -p` users.** Print and structured-input
  turns (what the gateway and chat bots run) spawn a detached
  `gray update --auto run` when the 6-hour check is due. New
  `--auto run` verb runs a due check by hand.
- **Failed self-updates are visible.** A failed gray update shows in
  the auto-update notice and on the next interactive start until it
  succeeds, instead of only landing in `auto-update.json`.
- **No re-compaction every turn after a compaction.** Reported usage
  far above what gray actually sent (more than 4× its estimate plus
  64k) is no longer trusted as the context size.
- **Plugin installs.** Catalog names resolve from the index only,
  never a bare executable on `PATH`; `--yes` grants declared
  capabilities; default plugins seed on fresh installs only and the
  default set is trimmed to the essentials.
- **Plugin index freshness.** The cached index revalidates after 10
  minutes instead of 24 hours, and the stale copy is kept when
  offline.
- **Fusion footer.** The effort no longer repeats after a Fusion
  composite label.
- **`gray update` updates plugins too.** A manual update left plugins
  behind the new core (0.2.4 needs gray-gateway >= 0.2.1 for `/jobs`
  and `gray read`/`send`); it now runs the plugin pass as well, even
  when gray itself is current.
- **`/jobs` can't hang the REPL.** The `gray cron list`/`remove` calls
  are time-limited (5s / 15s), the footer poller runs them off the
  async runtime, and the wake list refetches on jobs.json changes or
  every 60s instead of spawning two processes every 5s.
- **Provider metadata can't be wiped by a bad fetch.** A fetched or
  cached providers.json with no catalog is rejected, and empty
  sections fall back to the built-in snapshot.

## [0.2.4] - 2026-10-25

### Changed
- **Cron fully moved to `gray-gateway`.** The core copy of the job
  store and schedule parsing is deleted; `/jobs` and session wakes
  read through the plugin's new `gray cron list --json` verb (cached
  on `jobs.json` mtime plus a 5s TTL) and removals route through
  `gray cron remove`. With no gateway installed `/jobs` shows
  nothing pending instead of reading a stale store. Requires
  gray-gateway >= 0.2.1 for the `list --json` verb.
- **Search index daemon and watcher moved to the `fsearch` plugin.**
  `search_serve`, `search_watch` and `search_shim` left `gray-tools`;
  the plugin already shipped the full stack. Core keeps a slim
  `search_answer` path so bare `grep`/`rg` in the bash tool still
  get index answers with no plugin installed.
- **Provider metadata loads at runtime.** The catalog, popular
  models, env-key map, local endpoints and key-check quirks moved
  out of compiled tables into a restructured `assets/providers.json`
  snapshot, overlaid by a fetched copy at
  `~/.gray/cache/providers.json` refreshed at REPL start
  (`GRAY_PROVIDERS_URL` overrides the source). New providers and
  model metadata stop requiring a release once the endpoint is
  served.

## [0.2.3] - 2026-10-24

### Added
- **In-TUI plugin marketplace** (`/plugins`): browse and search the
  served catalog, stage installs with a manifest probe and capability
  consent screen, and activate a freshly installed plugin without
  restarting the session.
- **`/accounts` panel + plugin account pools (auth.json v2).**
  Subscription plugins (claude-sub, devin-sub, …) can carry a pool of
  accounts; rotation, pin/clear and status live in the panel.
- **`gray send` / `gray read` forward to the gateway plugin** and accept
  a unique session-id prefix instead of demanding the full id.
- **Deferred tool loading.** Requests now carry the always-on set (bash,
  memory, request_user_input, web_search, web_fetch) plus a `load_tools`
  index; any other tool becomes available once the model loads or calls
  it. One test request went from 266 tools / ~680k chars of schema to
  6 / ~21k. `GRAY_DEFER_TOOLS=0` disables.
- **Prompt-prefix tracking with named cache-miss causes.** The agent
  fingerprints every request (provider, system, tools, per-message
  digests); when a request's prefix differs from the previous one the
  miss notice says why — `Cache miss (tool list changed)`, `(system
  prompt changed)`, `(older images dropped from context)`, `(history
  rewritten)` — instead of a bare `Cache miss`. The fingerprint persists
  in a `<session>.prefix` sidecar, so the first request after a restart
  can still name the change.
- **Auto-session titles, restored.** The titler stopped firing once a
  session had been saved mid-turn; the guard now relies on the claim
  lockfile instead of the saved-state heuristic.
- **In-keyboard-search preview while browsing history** — Up keeps
  walking older entries even when the recalled entry is multi-line,
  mirroring Down.

### Changed
- **`gray login` / `whoami` / `logout` / `cloud` / `cron` moved out of
  core into plugins** (`gray-account`, `gray-gateway`). Core resolves the
  verbs through manifest `commands` claims — exact plugin name still
  wins — across both `GRAY_HOME` and `GRAY_USER_HOME` installs; the same
  resolution applies to `/`-commands in the REPL. Uninstalled cores point
  at `gray plugin install account` / `gray plugin install gateway`. If a
  stale standalone `cloud` plugin is still installed, `gray plugin remove
  cloud` — its exact-name entry shadows `gray-account`'s `/cloud` claim.
- **Inline kitty image previews moved under `qol`.** Rendering unchanged;
  the protocol probe, transmit, and placeholder cells live in
  `qol::kitty` alongside the other quality-of-life subsystems.
- **Windows 10 is now a supported native target.** `install-native.ps1`
  admits build 10240+ instead of requiring Windows 11 (22000+), which
  also covers Windows Server 2016/2019/2022. No binary change was
  needed: the MSVC target's floor was already Windows 10 and every
  Windows API gray uses predates it. A windows-2022 CI leg runs the
  installer suite as sub-22000 evidence; GitHub hosts no Windows 10
  client runner.
- **Fusion moved out of core into the `gray-fusion` plugin** (`gray
  plugin install fusion`). The lead + persistent-sidekick `handoff`
  pair, the folded Fusion model row, and provider pairings ship as a
  plugin now, and it's opt-in rather than in the default install set.

### Fixed
- **Bash cards show the whole command.** The card only showed the first
  heredoc body, so steps before it, after its delimiter, or in a second
  heredoc never appeared, and multi-line or 80+ column commands lost
  everything past the header line. Now anything the header can't hold is
  shown; a lone `cat > f <<EOF` write still shows just its body.
- **The composer band now paints over transcript rows when the input
  box grows** (e.g. a multi-line history recall) instead of scrolling
  transcript rows into scrollback — which was what left a blank gap and
  dropped the text bar when pressing Down. Covered rows are repainted
  when the band shrinks.
- **Media-dump refusals inspect each command segment** (`;`, `|`, `&&`)
  separately instead of pattern-matching the whole line —
  `tail x.log; ssh maid 'ls ~/out/*.mp4'` no longer refuses, while
  `cat a.png | wc -c` still does.
- **A malformed `plugins/lock.json` entry no longer empties the
  registry.** Entries are parsed individually via
  `serde_path_to_error`; a bad one (e.g. `"hash": null`) is skipped with
  a `bad plugin entry <name>: <field>: <reason>` warning that reaches
  the TUI, and provider spawn failures now name the provider (`provider
  "x" failed to start: empty argv`).
- **A sidecar whose executable vanished backs off** (1s doubling to
  60s, gives up after 5) with one notice at first failure and one at
  give-up — instead of `respawn failed (os error 2)` on every hook call.
- **The session picker preview skips harness-inserted messages**
  (`[Context update]`, background-task notices) so rows show what you
  actually typed.
- **Wrapped list items in the transcript indent under the item text**
  instead of flushing to column 0.
- **System prompt and per-turn context slimmed:** the plugin inventory
  is a one-line summary, the batching paragraph is shorter, memory
  entries render as plain lines (no JSON/`Why:`), and the subagents
  blurb moved to `gray subagents --help` — roughly 8.6k → ~2k chars.

> The sibling `crates/gray-ide` app (excluded from this workspace) saw a
> large parallel overhaul in this range — monocode restyle, motion
> pass, palette/panes/approvals/diff view, notifications, skills panel —
> it versions separately.

## [0.2.2] - 2026-10-17

### Added
- **`gray login` / `whoami` / `logout` — account sign-in against
  gray.alignment.id.** A one-time enrollment code minted on the site
  bootstraps a registry token; the installers now ship the official
  account plugin by default so plugin-credentialed providers work out
  of the box.
- **`gray cloud` — your hosted Gray machine.** Provision it, check it,
  and chat with a Grayling seat from the CLI.
- **Prompt-cache + overflow machinery, ported from pi.** Provider
  `prompt_cache_key` support, compaction quarantine, cache-miss
  metering, a recoverable length-stop retry, and child/tool output that
  spills to a file and returns a bounded tail view (`gray spill`).
- **Installer flavors: `full` (default) and `core`.** Full installs a
  curated plugin set — account, memory, search, questions, subagents,
  mcp — on unix, WSL and the Windows path.
- **`/skills` menu: Enter invokes the highlighted skill.**
- **`GRAY_OFFLINE=1` — a master switch for unsolicited outbound
  requests.** Startup catalog fetches (models.dev, recommended model
  lists, litellm context windows, OpenRouter rates), the update check,
  and index hint lookups all stand down. Provider calls and explicit
  commands are unaffected. The startup fetches now also respect
  `--bare`, and `x-opencode-session` is sent only to opencode.ai/zen
  endpoints rather than every OpenAI-compatible provider.
- **`gray plugin install` accepts multiple specs** in one invocation,
  resolves command-owner hints from the served plugin index, and the
  PATH probe accepts unprefixed binaries (`questions`, not only
  `gray-questions`).

### Fixed
- **`login`/`whoami`/`logout`/`cloud`/`cron` live in their plugins now**
  (`account`, `gateway`) instead of gray core; both `gray x` and REPL
  `/x` dispatch through the manifest's claimed commands, including when
  the sidecar isn't running. The "N updated" launch notice now appears
  once per update instead of on every launch for 24h.
- **`gray update` no longer reinstalls when already current.** It
  checks the latest version first and reports `gray X is current`
  instead of re-downloading; and a debug build refuses to self-update,
  since that would overwrite the installed binary with a release build
  (`scripts/install-local.sh` is the dev path).
- **`gray --help` and every subcommand now document themselves.** All
  top-level options and every `plugin`/`gateway`/`cron`/`sessions`/
  `cmd`/`spill` subcommand gained `about`/`help` text and argument
  value names.
- **A stray positional after `-p`/`--json` is a usage error, not a
  plugin lookup.** `gray -p "prompt" file.txt` used to dispatch
  `file.txt` as an external plugin command and never ran the prompt.
- **The "no model configured" error works headlessly now.** It used to
  tell `gray -p` callers to run the TUI's `/models`, which the print
  scrubber then mangled to `<path>`; it now points at the picker for
  interactive use and `--model`/`--api-key`/`GRAY_MODEL`/`GRAY_API_KEY`
  otherwise.
- **Plugin index misses suggest a URL/path install, not `/plugin
  install`** — that slash command only exists inside the REPL.
- **`gray gateway status` explains the "service up, socket silent"
  state** instead of printing a bare `not running` next to a live pid.
- **`gray read`/`gray send` accept a unique session-id prefix**
  instead of demanding the full id; an ambiguous prefix errors and
  lists the matches rather than guessing.
- **Mid-stream turn failures retry.** A provider drop mid-reply used to
  fail the whole turn; the loop retries it, and silent-stall retries
  are capped with the cap shrinking after a recent stall.
- **Detached process groups survive a clean exit.** The shutdown sweep
  no longer kills process groups the user backgrounded and detached.
- **Gemini thought signatures are preserved across tool calls**, and
  text-markup tool calls no longer carry a `thought_signature`.
- **The stall watchdog no longer fires on plugin-relayed streams** —
  relayed providers stream on their own schedule.
- **Composer caret uses display width, not char index** — correct
  column around wide glyphs and attachment chips.
- **Compaction seeds the agent from pending history on resumed
  sessions** instead of losing the tail.
- **Prose tabs expand to 8-stop spaces** in pretty markdown render.
- **Connect surfaces plugin credential hints** and the status line
  wraps instead of clipping.
- **rustls updated to 0.23.46** (patched).

- **Pasted images no longer vanish for text-only models.** Models that
  can't take image input (swe-*, non-vision deepseek) used to get a
  silent `[image]` wire part the relay dropped; image blocks are now
  resolved to the same placeholder pi uses — `(image omitted: model
  does not support images)` for attachments, `(tool image omitted:
  model does not support images)` after tool results — and image
  payloads stop re-entering the request prefix every turn.
- **`cat`/`xxd`/`base64` on a media file is refused instead of dumping
  raw bytes into context.** The previous behavior ran the command and
  appended a "NOT attached" note after the damage; the command now
  fails fast with a hint pointing at `cat <file>` (vision attach) and
  the `modlens` skill (text-only models). Bare `cat file.png` still
  attaches the image as before.
- **Self-detached commands now register as background jobs.** A command
  that exits while its process group keeps running (`nohup ... &`,
  `cmd &`) used to report a clean exit and leave the group invisible:
  nothing in the status line or `/jobs`, and no wake when it died. The
  handoff now also triggers when the leader exits with a live group,
  and the job stays running until every member is gone.
- **Attachment markers render as chips in the transcript.** A pasted
  file echoed back as raw `[image: ...]` text; it now draws the same
  ` IMAGE ` chip the composer shows.
- **Agent-spawned sessions stay out of `/sessions`.** A `gray` launched
  inside another gray's bash tool inherits `GRAY_SESSION_ID`; it now
  records `origin: "nested"` so the picker hides it like subagent and
  print sessions.

## [0.2.1] - 2026-10-15

### Fixed
- **Attachment chips trail the draft instead of leading it.** Pasted
  images sat at the very front of the prompt whenever the caret was at
  position 0 — the natural paste-then-type flow — leading the message.
  The marker now appends at end-of-text and restores the caret, so
  chips always trail what has been typed; the chip row moves to the end
  of the last line, and the cursor==0 backspace special case is gone:
  markers are atomic elements and `prev_boundary` removes one in a
  single keystroke.
- **Dropped the blank pad row above the composer prompt.** `❯` now
  sits flush under the transcript instead of below a blank spacer line.

## [0.2.0] - 2026-10-12

### Added
- **Welcome intro on TUI start.** The home block plays a sweep over the
  gray logo, shows `gray` + version, a rotating tips row, and a plugin
  stats row (`N plugins · M loaded · K updated`).
- **`/plugins` manager.** An interactive panel lists installed plugins
  with loaded/local-build/index state, `/` filters, and update controls;
  Esc drops back to the prompt.
- **Live command-output tail.** While a bash tool call runs, its last
  five lines roll under the reply; assistant text streams paced instead
  of in bursts.
- **`gray cmd` registry.** `gray cmd list` / `gray cmd run <name>`
  expose the machine-readable command table gateways render — skills
  ride `/skills <name>` with autocomplete (no bare skill commands), and
  long command output is paged: `◀ Page x/y ▶` edits in place on
  Discord/Telegram, sequential pages or a file attachment elsewhere.
- **Headless steering.** `GRAY_STDIN_STEER=1` turns `gray -p` stdin into
  a JSON demux: `{"type":"steer","text":...}` lines inject mid-turn or
  queue as a follow-up turn in the same session (a `progress` row with
  `phase: "steered"` acknowledges), while ask-answer lines still route
  to pending asks.
- **Retract rows.** When a model leaks raw tool-call markup, gray emits
  `{"type":"retract","segment":N}` for the withdrawn segment, nudges the
  model, and the regenerated reply lands in a fresh segment — the final
  `result` carries only the clean text.
- **Global plugins.** `gray plugin enable <name> --global` marks a lock
  entry global; global entries boot in every `GRAY_HOME` (gateway
  conversation homes included), show `[global]` in `gray plugin list`,
  and their `prompt/context` hooks still run under the lean prompt —
  this is what makes memory universal across sessions.
- **Single binary, auto-update, update propagation.** One installed
  `gray` binary serves the TUI, `-p` and the gateway; `/update` installs
  a new build, and `gray plugin update --check` flags local builds whose
  source hash drifted so `gray plugin update` rebuilds them.
- **User themes.** `~/.gray/themes/<name>.json` overrides any of the
  palette's color roles; `/theme <name>` switches and saves, `/theme new
  <name>` writes the current palette as a starting point, `GRAY_THEME`
  overrides per run. Gray still ships one built-in palette.
- **Prompt templates.** `prompts/*.md` files become slash commands with
  pi's placeholders (`$1`, `$@`, `${1:-default}`, `${@:2}`). Read from
  `.gray/prompts` and `~/.gray/prompts`, plus pi's `prompts` and Claude
  Code's `commands` folders. Shown in completion and `/help`.
- **Keybindings.** `~/.gray/keybindings.json` in pi's format and action
  ids rebinds editor and app keys (`[]` unbinds); `"/cmd": "ctrl+shift+k"`
  binds a slash command. `/hotkeys` lists the live table.
- **Configurable footer.** `"status_line"` in `config.json` picks the
  left/right segments (context, cache, timer, model, effort, cwd, branch,
  plugin statuses, templates like `"⎇ {branch}"`) and can run a status
  command with a Claude Code–style JSON snapshot on stdin.
- **`/reload`** re-reads theme, keybindings, prompt templates and the
  status line.
- **Always-on gateway.** An optional agent brain runs in the gateway
  daemon with outbox delivery; the heartbeat is gone — cron fires reach
  chat-bound sessions through a spool any driver can deliver.
- **Plugin protocol 2.0/1.3.** Four mutating hooks (`input/submit`,
  `agent/before_start`, `context/build`, `tool/after`) plus live tool
  sets that refresh on `host/tools_changed` instead of only at spawn.
- **`provider/usage`.** Subscription providers can report quota windows
  (Claude's five-hour/weekly buckets, Devin's ACU monthly window) into
  `/usage`.
- **Agents panel.** A plugin's `agent_picker` outcome opens an
  interactive `/subagents`-style picker — browse runs, view transcripts,
  chat into a run, resume a finished one's session. Read-only mode works
  mid-turn.
- **Project trust** for per-directory consent, **auto-titled sessions**,
  and tool-style cards for cron/reminder/background-job wakes.
- **Provider command argv, subscription tool policy, stream-phase cache
  warming** (0.2.0 line): provider plugins declare `command/run` argv,
  subscription auth carries a per-provider tool policy, and cache warmth
  spans streaming, not just the request gap.
- **Custom endpoints are first-class connections.** `/connect` → Custom
  now offers a pick list of local OpenAI-compatible servers (Ollama, LM
  Studio, llama.cpp, vLLM, Jan, LiteLLM — live-probed, running ones
  badged), probes the typed URL before asking for a key, and saves each
  endpoint as its own row in the provider list — several customs can
  stay connected at once, each with its own key (`custom:<host[:port]>`
  in `auth.json`), model picker, and Shift+Enter removal. The legacy
  single `custom` key migrates on the next `/connect` open. Endpoints
  persist in `~/.gray/custom_endpoints.json`.
- **Skippable intro.** Any keypress skips the logo intro into the
  composer; `/intro enable|disable` persists the toggle.
- **Setup import from other agent tools.** At start gray stat-checks a
  declared set (Claude Code, Codex, opencode, Devin, Cursor, Windsurf,
  aider) and shows one dim home row for newly seen tools. `/setup [tool]`
  opens a checklist with previews: global rules appended as a marked
  AGENTS.md section, skill dirs symlinked into `$GRAY_HOME/skills`, MCP
  servers merged into `mcp.json` (written 0600; previews show env key
  names only). `/setup undo [n]` reverses whole runs, `/setup dismiss
  <tool>` silences a tool for good, `/setup scanned` lists the scan set.
  First run offers the same import. `"qol": false` turns it all off.
- **`/update everything`** (and `gray update --everything`): one confirm
  screen for the gray build, stale plugins and provider CLIs (npm/brew,
  skipping ones that are running), with a "Continue sessions after
  restart" checkbox and per-item results.

### Changed
- **Startup is instant again.** The intro no longer sits on the startup
  path, and the interrupted-sessions notice scans only the current
  directory's sessions (~530 ms → ~60 ms on a 1.5k-session store), so it
  lands with the first frame.
- The welcome row reads `gray ◆ <version>` on one line.
- **Images go to the model at original bytes, resolution and quality.**
  Attach/read/view paths no longer decode or re-encode image files —
  animated GIFs stay animated and EXIF metadata stays on the file.
  Anthropic's hard caps (5MB on the wire, 8000px edge) are enforced at
  request serialization for Anthropic-routed models only; other
  providers receive the original file, and any still-oversized image
  gets the provider's own error. A 20MB sanity ceiling refuses
  guaranteed-rejected files early.
- **Context management is staged: cheap elision before the LLM summary.**
  At 0.6 of the window, tool outputs over 8 KiB that sit outside the
  verbatim recent window (0.3 of the window, at least the last two
  rounds, or `--context-keep`) become citation stubs in place — no
  provider call, no message dropped. The summary pass still runs at the
  hard threshold, but far less often. This is the T4 policy from
  arXiv:2609.20804, the cheapest of five strategies at equal success.
  `GRAY_NO_SOFT_ELIDE=1` turns the stage off.
- **The loop guard warns before it stops.** Four identical tool calls in
  a row inject one reminder to change approach; the abort at six is
  unchanged. Previously the run ended with no warning.
- Ctrl+A / Ctrl+E / Ctrl+U / Ctrl+K act on the current line of a
  multi-line draft instead of the whole draft.
- **Bash tool is mini-swe-agent shaped** — `command` + `timeout` only;
  detached background jobs ride the supervisor instead of tool flags.
- **`/model` keeps running plugins.** A switch rebuilds only the model
  side and adopts the live tool surface; the same provider's sidecar is
  reused. First switch ~1.7 s cold, ~100 ms after — was ~15 s of serial
  sidecar respawns.
- **`gray plugin check` deepened**: probes `argv[0] manifest` for wire
  parity and exercises every claimed command, not just the first.
- **`provider_models.json` entries are stamped** (`{fetched_at, rows}`);
  keys older than 30 days drop on read. Bare-array entries still load.
- **Lower token burn per turn**: batched hint text, media stubs on the
  wire, and a scrubbed request payload.

### Removed
- **fff-search index removed; fsearch is the only resident file index
  (unix).** `GRAY_SEARCH_INDEX=fff` now means the default.
- **pi-extension leftovers removed.** `gray plugin remove` no longer
  looks under `plugins/pi/` and `pi` is no longer a reserved install
  name.

### Fixed
- **Streamed text draws above the `⬡ Working…` line**, not under it.
- Closing `/plugins` without changes no longer leaves a stale `❯ /plugins`
  echo in the transcript.
- **Attaching a PDF, audio or video file no longer makes the context
  jump to millions of tokens.** Non-image attachments ride inline as
  base64 `Media` blocks, and every estimator priced them at bytes/4 of
  the payload — a 6 MB file read as ~2M tokens the moment it was sent,
  which tripped pre-turn compaction and pinned the gauge until the
  provider's real usage report landed. Media now takes the same capped
  per-block price images already did.
- **Expired plugin credentials refresh instead of forcing a new login.**
- **ChatGPT usage-limit errors no longer retry** — the limit response is
  surfaced as-is instead of burning retries that cannot succeed.
- **A slow `plugin/tools` answer no longer stalls every spawn.** The
  first fetch is detached (sidecars announce via `host/tools_changed`),
  so one 30 s plugin can't serialize the whole spawn loop.
- **`context/build` past the 256 KiB frame cap** now elides the largest
  text/tool payloads into restorable stubs instead of failing the
  request — claiming plugins (cacheopt, pi-ext) used to go silently dead
  for the rest of any long session.
- **Assistant text around tool rounds is paragraph-separated** — a new
  `MessageBoundary` event ends the streaming block so the next round's
  reply never glues onto the previous sentence (`contain.I`).
- The credential-acquire error on plugin providers is carried instead of
  dropped; the `/connect` receipt names the real provider and matches
  `/model`.
- Windows test suite: file:// URL assertions are unix-gated and the
  no-op steering test writes into a tempdir, not `/tmp`.
- **`/plugins` filters as you type.** The manager no longer waits for
  `/` — letters go straight into the query (like `/models`), so typing
  a plugin name can't fire the old bare-letter shortcuts: `u` used to
  run an update mid-word, and closing the panel then reported "plugins
  updated" even when nothing was. Toggle moved to Tab, list update to
  `ctrl+u`, and `space`/`u`/`U` now act inside the Enter detail pane.
  An "up to date" result no longer counts as a change.
- **Modals no longer eat keystrokes queued before they paint.** A fast
  second Enter or a typed character landed on the modal's first
  `read()` — `/theme` flashed open and instantly applied a theme on a
  double-Enter; the same leak could open plugin detail panes or close
  pickers without a keypress ever reaching them. `open_modal` now
  drains the input queue before the modal's first poll.
- **`/theme` palette rows show each theme's color swatch.**
  `theme_row_swatch` gated on the completer's thread-local command,
  which is unset on threads that draw — so the swatch column never
  rendered. The gate now reads the row's own `theme <name>` shape, so
  every theme row carries the same 16-cell color strip.
- **The cron tick summary is a real notice now.** `⏰ cron · 2 fired ·
  0 errors` — the counts tint by status (green fired, red-bold errors
  when nonzero, dim when clean) and file-only deliveries list their job
  names. `host/say` gained a styled-line path (`queue_say_lines`); plain
  strings still render exactly as before (dim + indent), and multi-line
  frames stay ungapped.
- **The `/theme` picker is a flat panel.** The rounded border ring and
  the `:` query prefix are gone; the position counter moved to the top
  right of the filter row.
- **The built-in gray look is transparent again.** A new `window_bg`
  theme role owns the window background: the built-in palette leaves
  it `Reset` (the terminal's own black shows through, as before),
  while file themes default `window_bg` to their `surface_bg` so
  light palettes keep owning the whole window — including behind
  the transcript, scrollback inserts, and every modal's dimmed
  backdrop. Set `"window_bg": "default"` (or `"reset"`,
  `"transparent"`, `"none"`) in a theme file to opt back out.
- **The `/theme` picker reads like a panel, not a prompt.** "Themes"
  title at the top, wider side padding, filter row underneath,
  counter still top-right.
- **Local slash commands on the home screen no longer trip the
  transcript margin invariant.** `junction_blank_run` counted the
  welcome banner's leading centering rows as a doubled block margin, so
  any reflow replaying into an empty transcript (e.g. the `/plugins`
  echo retract) asserted "two blank rows between blocks" in debug
  builds. A document's leading blanks are a top margin, not a seam.

## [0.1.12] - 2026-10-07

### Added
- **Plugin protocol 1.3.** Sidecars can publish tools at runtime
  (`plugin/tools`, refreshed on a `host/tools_changed` notification) and
  return images/media from `tool/call`; the model's tool list is rebuilt
  every turn from the live set. First user:
  [gray-mcp](https://github.com/vstaln/gray-mcp).
- **The system prompt names the picked model.** A `Model: <label> (<id>)` /
  `Provider: <name>` block is appended after the stored instructions, so the
  agent reports the picker row the user chose — composite rows get their
  `Fusion · A + B` label, not the wire id a variant resolves to. `--bare`
  keeps its one-line prompt.
- **`gray plugin install` warns on unverified registry entries.** Plugins the
  index hasn't verified prompt for confirmation before installing;
  `--yes`/`--force` skips for scripts.

### Changed
- **Provider-declared cache TTL is honored.** A plugin can declare its real
  cache lifetime (`transport.request.cache_ttl_secs`); the cold-cache
  tracker, footer warmth timer and miss notices read it instead of the
  5-minute default. Relay providers also get `prefix_rewrite_ok = false`, so
  the cold-cache stale-output mask can't rewrite a prefix that would throw
  away the resumed native session.
- **Tool-call args parse tolerantly.** Raw control characters inside JSON
  string literals are escaped before parsing, and double-encoded arguments
  (a JSON string containing the real object) are unwrapped — models that
  emit either now produce usable calls instead of a string payload.
- **The resume hint prints once.** The Ctrl-C and SIGHUP/SIGTERM exits share
  a `claim_exit_hint` flag with normal teardown — a signal racing `/quit`
  no longer prints the hint twice.

## [0.1.11] - 2026-10-07

### Changed
- **Memory is a plugin now.** `gray-memory` carries the whole curated store —
  the markdown files under `~/.gray/memory/`, the per-session frozen snapshot,
  the ingest budgets, the `gray memory` CLI — as a wire-v1.1 sidecar instead
  of ~1.6k lines of core. The system-prompt block now arrives through the
  `prompt/context` hook per turn rather than being baked in at agent build
  (a `/memory`-era edit lands next turn), `/memory on|off` runs over
  `command/run` against a plugin marker seeded from the legacy `memory_auto`
  config key, and `session.id` rides `prompt/context`, `command/run`,
  `tool/before` and `event/notify` so the snapshot freeze keeps its
  session-pinned bytes. `GRAY_NO_MEMORY` still gates saves. Not installed →
  no memory block, same as `--bare`.
- **The `/model` picker owns effort, fast mode and reasoning visibility.**
  `/thinking`, `/effort`, `/reasoning` and `/fast` are gone as commands —
  effort moves on the arrow keys, fast mode on tab and reasoning visibility on
  ctrl+r, all inside the picker; the retired names alias to `/model` so typed
  muscle memory lands there instead of "unknown command". `/connect`'s bespoke
  model list is deleted: its model step hands off to the shared picker loop,
  so provider connect gets the same rows, meters, knobs and commit path as
  `/model`. The price gauge is absolute now — a 5-dot level on blended $/1M
  bands, shaded green→red, instead of the listed min/max spread that pinned
  every mid-priced model at the top — and a cache miss compares the
  effort/variant-resolved wire id, so it reads "after model switch" when an
  effort change re-bills the prompt exactly like one.
- **Read-only commands read as reads.** A bash tool card labels a read-only
  command `Viewed`, `Read`, `Listed` or `Searched` instead of a generic ran.

### Added
- **`--bare` (or `GRAY_BARE=1`) runs gray with nothing but itself.** Shaped like
  mini-swe-agent and dsh's minimal preset: a one-line system prompt ("You are a helpful
  assistant that can interact with a computer.", no runtime context), plain blocking `bash` (no
  job control) and no compaction. `~/.gray/AGENTS.md` (neither read nor created), memory, skills,
  project AGENTS.md/CLAUDE.md, plugins (`gray.yml`, installed, pi), cache warming and the update
  check are all skipped. Model and provider settings still apply. For benchmarks and reproducible
  runs, where whatever happens to be installed on the machine must not leak into the result.
- **`--json` streams the answer as it is written.** With `GRAY_STREAM_TEXT=1`, `gray -p --json`
  emits the assistant's prose as `progress` rows with `phase: "text"`: one numbered `segment` per
  run of prose between tool calls, complete lines as an append-only `delta`, the unfinished line
  as a provisional `tail` (the word still being typed held back, so a secret is never shown half
  written), and a `done` row that closes the segment. Both go through the same redaction as the
  final answer. A chat surface (the Discord plugin) edits its reply in place instead of posting it
  at the end. Opt-in, so existing consumers keep the rows they get today.
- **`--json` tool rows name the tool properly.** `tool_started`, `tool_ran` and `tool_finished`
  rows carry a `label`: the plugin's manifest label when it declares one, else the wire name
  humanized the way the TUI headers already show it (`discord_send` reads `Discord Send`; a single
  token such as `bash` stays as it is). Surfaces show that instead of the raw id.

- **`--json` can carry plugin questions.** With `GRAY_JSON_ASK=1`, a `host/ask` from a questions
  plugin goes out as a `progress` row (`phase: "ask"`, `ask_id`, `questions`) and its answer comes
  back as one stdin line, `{"ask_id":N,"answers":{"<id>":["<label>"]}}`. Whatever drives gray (a
  chat bridge, a harness) shows the question in its own UI. gray itself still has no question
  tool: nothing asks unless a questions plugin is installed. EOF or no answer within the usual 300s
  resolves empty, as before.
- **Background work is visible — and it can wake you.** The footer shows
  running jobs and the next scheduled wake (`1 job · wake in 28m`), `/jobs`
  opens a picker that can stop a job or delete a wake, headless listing
  exists, and the bash tool's description tells the model how to pause a run
  and be woken for it. A background-job wake no longer gives up after 24h.
  Quitting with jobs still running asks once (a 10-second window), and
  exiting — including by signal — stops the jobs first.
- **Model variants are first-class, and a plugin can open the picker on its
  own row.** Provider models declare named slots and options
  (`ModelSlot`/`SlotOption`), the `/model` picker folds composite rows and
  opens straight into slot selection, and effort clamps against the variant
  row rather than the concrete wire id. A `command/run` answer of
  `model_picker` drops the user on the command's folded model row — a plugin
  like devin-sub's `/fusion` opens the picker focused on the model it means.
- **Plugin providers can opt into cache warming.** The provider request
  policy gains `warm_replay` (wire default false): a plugin-credentialed
  provider whose transport is a real HTTPS endpoint the host calls
  directly — like codex-sub's pinned `chatgpt.com/backend-api/codex` —
  declares it and the warmer replays the last request verbatim during long
  tool runs, landing on the same `prompt_cache_key` shard. Relay sidecars
  that spawn per-turn CLI children (devin-sub, claude-sub,
  antigravity-sub) leave it off, so a host replay can't conjure real
  children. The flag skips serialization when false, so declarations that
  don't opt in keep their existing profile binding.

### Fixed
- **A turn that announces a step and then just stops no longer dies.** The model
  sometimes ends its turn with a text-only message whose tail still commits to an
  action it never ran — "Let me check the logs", "Two things to pin down: whether
  …", "Still need: …" — and the run ended on `Worked for …` mid-thought, leaving
  the user to type `.` to revive it. The same goes for a reply that carries raw
  tool-call markup instead of real calls (a funnel `gray_calls` block, native
  `<|…|>` tokens, or hallucinated `[User]`/`[Assistant]` turns): the model
  believed it called a tool. A tool-free ending like that now gets one
  continuation nudge per run ("take it now, or state that the task is complete");
  a repeat ending is honored as the answer. Questions to the user, a wait on a
  tool approval, "let me know" deferrals, instructional answers ("you can
  verify with …"), negated plans and plain summaries still end the turn
  untouched.
- **Empty sessions stay out of the resume list.** A session that never sent a message (`(no message yet)`, usually the `just now` row at the top) no longer shows in the `/resume` picker, headless lists, or `--last`. Explicit `resume <id>` still loads one.
- **The `discord_send` preview reads like the channel does.** The transcript echoed raw markdown (`**bold**` with literal asterisks) while Discord renders it. The row now strips paired markers (`**`, `__`, `` ` ``, `~~`); unpaired `*`/`_` and spoiler bars stay untouched.

- **No more 403s that only a restart cleared.** `/connect` writes the picked provider's base URL
  and key into the live session before the model step saves anything, so dismissing it left that
  pick in memory beside the old model. Every later agent rebuild (`/model`, `/thinking`, `/new`, a
  resume) sent it, and the provider answered `403 Authentication failed` until a restart re-read
  `~/.gray/config.json`. A dismissed or failed `/connect` now restores the session exactly. And an
  auth failure re-reads the key saved for the same endpoint: when another window's `/connect` or
  `gray login` changed it, the session adopts it and says so, and Enter retries with it.
- **Cache warming runs at any effort — including a Claude thinking effort.**
  Two gates used to kill the warmer. Any effort other than `off` disabled it
  outright; and for Claude the replay's one-token cap could not fit the
  thinking budget (sized from the output cap), and because Anthropic keys its
  prompt cache on `thinking.budget_tokens` a capped replay would have warmed
  a different entry — so warming stayed off and a long tool re-billed the
  whole prompt (~100k ≈ $0.50 a miss). Now reasoning efforts on every other
  model replay unchanged (pi's `isReplayable` rule), and for Claude the
  provider names the smallest cap that preserves the request's cache key —
  `Provider::warm_output_cap`: `budget + 1024` natively (re-deriving the same
  `budget_tokens`), `budget + 1` through an OpenAI-compatible host, 1
  everywhere else — and the warmer replays under it, charging the larger
  capped reply against the expected saving (a `max`-effort refresh still
  declines when it would cost as much as the miss it prevents). A model with
  no dollar prices (a subscription or free tier) is warmed once its prompt
  reaches 20k tokens and the provider has reported cache activity, and so is
  a cheap model whose saving is under $0.05. On api.openai.com the replay's
  cap goes out as `max_completion_tokens`, which its reasoning models
  require, and a chat replay at an effort leaves out a thinking budget that
  cannot fit under the cap.
- **The input box follows the transcript, the way codex's does.** The band (status dock, input
  box, footer) was pinned to the screen's last rows, so a short session (a fresh start, a
  dismissed `/resume`) showed the banner at the top, the input box at the bottom and a
  screenful of dead rows between them. The band is now codex's inline viewport
  (`composer::terminal`, ported from `custom_terminal.rs`, `insert_history.rs` and
  `tui/scrollback.rs`): it sits directly under the last transcript row and only reaches the
  bottom once the transcript fills the screen. A height change keeps its top (the slash popup
  opens downward and the banner never moves). History goes in through DEC scroll regions:
  while there is room the band is shifted down with reverse index, then line feeds at the
  bottom of a region ending just above it push the oldest rows into scrollback, so an insert
  never erases or repaints the band. Windows Terminal, whose partial regions drop rows, and a
  one-row history region take codex's whole-screen path instead.
- **No doubled `❯` after a modal.** Closing `/resume` (or any alternate-screen picker) rebuilt
  the terminal from a cursor probe. The probe landed on the old prompt row, the band overflowed
  the screen and scrolled it, and the old input box stayed painted above the new one. The band
  is now cleared and repainted where it already is, as codex restores its saved viewport, and
  a resize reflow starts it on row 0 instead of probing.
- **No stray blank rows above the dock when the band shrinks with nothing to print.** The band
  rides the screen bottom, so any shrink (a multi-line follow-up queued mid-turn collapsing the
  input box, the slash popup closing) slid it down and opened the rows it gave up between the
  transcript and `⬡ Thinking…`/`⬡ Working…`. `settle_band` only filled them when a row was
  inserted, so a paused thinking run or a slow first token showed three or four blank rows
  where one belongs. The band now keeps its top on every shrink: the rows it gave up sit
  below its footer and the next inserts spend them.
- **Live thinking rows never open with a space.** A thinking buffer that exactly filled a row
  was flushed whole, so the next chunk's leading space started the following row
  (` changed and whether…`). Rows now break after the boundary space, and a continuation's
  leading spaces are trimmed when painted (the stored text is unchanged, so reflow is too).
- **One margin rule for the whole transcript.** Blank rows came from seven places at once
  (51 hand-placed `ensure_gap` calls, the markdown renderer's paragraph blanks, the thinking
  stream's `\n\n`, card padding, the dock's seam, rows the band vacated, the turn footer), and
  wherever two met the margin doubled: two blank rows above `⬡ Thinking…` after a paragraph
  break, two under a tool card at 91-94 columns. Now a block boundary only *owes* a gap, and the
  gap is paid as the prefix of the next block, never left as a trailing blank. Blank rows at a
  block's edges become boundaries; blank rows inside one (a code block's) are content and stay.
  The transcript therefore always ends in content and the band's seam row is the one gap to
  the dock or the input box, idle or mid-turn. Live streaming, resize reflow, session replay
  and the setup screen's backdrop all lay blocks out through the same funnel
  (`transcript::margins::admit`), and debug builds assert no write ever stacks two blank rows.
  The band also settles its height before every insert (`draw::settle_band`), so rows it gives
  up are filled rather than stranded; the shrink hint and the seam-overwrite slack are gone.
- **A turn-ending error reads as an error.** A rate limit, auth failure or server error that
  outlived its retries was streamed as plain prose, in the same colour as the answer. Its
  headline (`✗ Rate limited (retryable): …`) is now in the theme's error colour and the hint
  under it is muted, as codex renders errors. The retries before it are unchanged:
  `⬡ Reconnecting…` in the status dock and one dim `└` row per distinct cause.
- **An interrupt says so again.** Since the "(interrupted — press Enter to continue)" line was
  dropped, an interrupted turn left nothing in the transcript, and the only hint was the
  "Please continue…" ghost in an empty composer, which typing hides. An interrupt now leaves a
  dim `■ Conversation interrupted` line in history, as codex does; the Enter hint stays in the
  idle ghost, the one place where it is always true. The ghost's gate was also armed with
  `try_lock` and silently skipped whenever a painter held the TUI; it now always arms.
- **No doubled gap under the turn footer.** `end_turn` cleared the status dock but committed the
  `Worked for` / `Thought for` footer before the band shrank, so the footer scrolled in above
  the still-docked band and the shrink left a stray blank row between its trailing gap and the
  input box (most visible after an interrupt). The band now drops the dock first, and the
  footer and gap land in the rows it gave up.
- **Margins follow codex's layout.** A card's painted padding row was counted as the gap
  between blocks, so prose and thinking sat flush against every tool and prompt card. The
  padding belongs to the card again, and one unpainted row separates every card from its
  neighbours, the way codex keeps a user cell's padding apart from the row `history_cell`
  inserts between cells. Prose, thinking, the `●` of a tool card and the `❯` of a prompt card
  all start in one column (a 1-column gutter), and wrapped rows keep one column clear at the
  right edge. Live streaming, resize reflow and session replay share one wrap budget
  (`prose_width`), so the three agree.

- **A card's margin is visible again.** The gap that separates a card from the paragraph
  around it was an unpainted blank row, and an unpainted row against the composer surface
  is invisible: the margin existed in the transcript and not on screen. Card margins are
  painted again - one row above, one below, edge to edge with real cells in the card
  background - and `transcript_row_is_blank` now judges a row by its glyphs rather than its
  background, so a painted margin counts as the blank row it is instead of asking for a
  second one. Exactly one margin per card side, and a card after a card still shows one.

- **A commit never strands a blank row above the band.** `Tui::atomic` batches its inserts
  and draws (which resizes the band) once at the end, so `insert_before` had already scrolled
  the screen for the band's OLD, taller height by the time it shrank. The rows it vacated
  stayed blank between the transcript and the band: a thinking commit that ended in a blank
  row stacked on the dock seam and left a second blank above it, and a tool result committed
  its card against a still-taller band and stranded the difference above the dock. An insert
  now overwrites the band rows that are about to disappear (`top_slack`, refreshed each frame
  from the dock seam; `shrink_hint`, declared by `remove_live_tool`), instead of pushing them
  down. Both are advisory — a wrong guess is corrected by the next `draw`.

- **"Press Enter to continue" stops outliving the turn it was about.** The interrupted
  line was streamed into the transcript, which made it permanent history: it kept
  sitting under the next turn's status pill, long after the resume it offered was moot.
  It is a property of an idle composer, so it now lives only in the idle ghost, which
  paints while the box is genuinely empty and no turn is running. The error path's
  permanent copy of the same line went with it.
- **A reasoning block keeps its carrier even with no thinking text.** A
  `ReasoningItem` whose summary deltas were empty was dropped whole, so the
  encrypted carrier never reached history and a same-model replay lost its
  cache-warm context. The block now attaches whenever a carrier exists; an
  empty text renders nothing.
- **Dialogs hug their content.** `/resume`, `/connect`'s confirm-remove and
  authorizing dialogs, and the context modal were fixed-height panels that
  painted dead rows under short content; each now sizes to what it shows.
- **Registry-installed plugins that speak CLI get `gray <name> …`.** Index
  and URL installs recorded the executable's sidecar argv but never
  `cli_argv`, so `gray account whoami` answered "'account' is a sidecar
  plugin, not a CLI command" until the binary was registered by hand. After
  an install — and again after every update — the installed executable gets
  the same `<bin> manifest` probe a native registration runs: answering
  plugins gain `gray <name> …` forwarding, completion and slash capture,
  the manifest's `sidecar_args` become the sidecar invocation vector,
  declared providers land in the `/connect` cache, the row keeps its
  registry hash so it still updates, and an update that drops CLI support
  clears the stale forwarding and manifest. The "local command" update-skip
  now means a registered executable (`cli_argv` with no index hash), so
  CLI-adopted index rows are no longer frozen out of `gray plugin update`.

### Changed
- **The in-repo `plugins/` dir and the `plugins-release` workflow are gone.** Plugins live in
  their own repositories under github.com/vstaln (see `docs/plugins.md`); the served plugin
  index comes from `vstaln/graysite`. The `echo` reference sidecar moved to
  `crates/gray-plugin/testdata/echo.sh`.
- **Account login moved to the
  [`gray-account`](https://github.com/vstaln/gray-account) plugin.** `gray login`, `gray whoami`,
  `gray logout` and the `/login` `/whoami` `/logout` REPL commands left core: install the plugin,
  then use `/login`, `/whoami`, `/logout` in the REPL or `gray account login|whoami|logout` in a
  shell. The existing `~/.gray/registry-token.json` is reused, so an earlier login keeps working.
- **The ChatGPT/Codex subscription plugin moved out of the gray repo** into
  [`vstaln/gray-codex-sub`](https://github.com/vstaln/gray-codex-sub), where it ships as the
  standalone `gray-codex-sub` sidecar. Install it, then `/connect` and sign in again —
  credentials stored under the old `codex-auth` plugin name are not reused.
- **CI waits on less.** `windows-runtime` gated every run at 9.5 minutes on a PR and 14.5 on
  main. It no longer builds a release binary: the installer tests run against the debug
  `gray.exe` the test build already made, and the downloadable preview ZIP is built by its own
  `windows-preview` job beside it. Tests run under `cargo nextest` (`.config/nextest.toml`,
  profile `ci`): every test in its own process, all binaries at once, each failure reported by
  name, so the sleep-bound shell lifecycle suites overlap instead of queueing binary by binary.
  That made the targeted Windows and macOS test steps and `cargo check --all-targets` pure
  repetition, so they are gone. The tool-call latency bench is `#[ignore]`d and runs once, in
  the Ubuntu test job, on the build that job already made. Docs-only changes skip the Rust jobs, a newer push cancels a PR's run in flight,
  only main writes the Rust cache, CI builds without dev debuginfo, and ripgrep installs without
  a package index refresh unless it needs one.
- **Plugins have one registry and one installer.** `commands.json` is gone: a `cli_argv` field on
  each `plugins/lock.json` entry carries the `gray <name> …` forwarding vector, and a legacy
  `commands.json` is folded in on first use and renamed `commands.json.migrated`. `gray install
  plugin` is removed — `gray plugin install <name|url|path>` is the one install path (index name,
  https tarball, or local executable; `GRAY_PLUGIN_PATH` still overrides). The foreign plugin
  arms (`npm:`, `git:`, `claude:`, pi-gallery `clawhub:`) are gone from `plugin install` — skill
  specs (`clawhub:…`, `github:…`, `url:…`) route to the skill installer as before and land in
  `~/.gray/skills`.
- **Discord setup moved out of core.** The app-setup flow, the pinned-catalog build, and the
  Discord-specific transcript rendering left `gray`; the Discord plugin owns `setup`, `doctor`,
  `register`, `run`, and service install. Install it from
  [gray-discord-plugin](https://github.com/vstaln/gray-discord-plugin)
  (`cargo install --git https://github.com/vstaln/gray-discord-plugin --locked`, so `gray-discord`
  is on PATH), then `gray plugin install discord` and `gray discord setup` replace the old
  `/gateway` wizard. `/gateway` now just lists installed apps and their declared subcommands.
- **The structured input protocol is `gray.input`.** The old `gray.discord.input` identifier
  still validates, so plugins that already emit it keep working.

## [0.1.10] - 2026-10-01

### Added
- **A native Anthropic provider.** A key on `api.anthropic.com` now speaks the Messages API
  instead of Anthropic's OpenAI-compatible endpoint, which has no prompt caching: every request
  re-billed the whole prompt. Requests carry `cache_control` breakpoints on the system prompt, the
  last tool and the last message; thinking blocks go back with their signatures; an overloaded 529
  or a rate limit retries before the stream opens.
- **Prompt-cache warming during long tool runs** (pi parity). On the native Anthropic provider,
  a tool that runs past the 5-minute cache lifetime no longer costs a full prompt re-write on the
  next request: at 90% of the lifetime the round's request is replayed with a one-token output
  cap, while the expected saving is at least $0.05, for up to an hour. Refresh usage is billed with
  the turn and never enters the conversation. Thinking budgets cannot be replayed safely, so it
  applies with thinking off; `GRAY_NO_CACHE_WARM=1` turns it off.
- Command output is compressed by what the command was, and truncation is no
  longer a dead end. `cargo`, `npm`/`pnpm`/`yarn`, `pip`/`uv` and `pytest`
  output loses its progress chatter (a 300-crate `cargo build` is 30 KiB of
  `Compiling …` lines and one `error[E0308]`), a generic rule collapses runs
  of identical lines for everything else, and the result says so before the
  body. The raw log stays on disk exactly where it was, so the squeeze costs
  the model nothing it cannot grep back. `GRAY_NO_SQUEEZE=1` turns it off.
- `gray spill` reads a tool result back. A result over the inline budget now
  keeps its preview *and* stores the full original under a content hash, with
  a `[spilled …]` footer naming the handle — so the middle that truncation used
  to amputate is recoverable: `gray spill grep <handle> <pattern>`,
  `gray spill head|tail <handle>`. It is a subcommand rather than a tool on
  purpose: the model has a shell, and a tool entry is schema every turn pays
  for. Handles are checked character by character, so one can never name a
  path outside the store; an evicted or unknown handle is an error that says
  what to do, never an empty result. `GRAY_NO_SPILL=1` turns the store off.
- Compression is metered, so the saving is a number instead of a claim.
  `gray spill stats` reports what was produced against what reached the model,
  broken down by rule and sorted by what each rule actually saved; `/usage`
  grows the same counterfactual as one line.
- A performance floor in CI (`scripts/perf-floor.sh`). Unique dependency
  count, crates with a C/C++ build step, workspace members and stripped binary
  size are down-only ceilings committed in `scripts/perf-baseline.json`. The
  numbers the README sells had no gate; raising one is a reviewable commit.
  Startup wall time is measured and printed but never enforced, because a time
  budget on a shared runner fails on load rather than on regressions.
- **`gray doctor` answers "is my setup OK?" in one command.** One pass/fail
  line each for the gray home (exists, writable), the provider credential
  (never its value), the selected model, the context window *and where that
  number came from*, the shell (Git Bash on Windows), the exec prefix, the
  gateway, and the installed plugins. `gray doctor --online` also does a
  `GET /models` against the configured provider — no tokens, but it leaves the
  machine, so it is opt-in. Exits non-zero when a check fails, so a setup
  script or CI can gate on it. Diagnose only: it never writes a config, starts
  the gateway, or installs anything.
- **Typing during a turn steers it.** Text typed while a turn is running used
  to wait for that turn to finish; it now joins the turn at the boundary before
  the model's next request, so a correction lands while the work is still in
  flight ("actually, skip the last step"). Steering only appends -- the turn
  keeps everything it has already done, and cancelling is still Ctrl-C/Esc. An
  input with attachments keeps them and still runs as its own turn afterwards,
  and whatever is left in the queue is sent once, after the turn, as before.
- **`/undo` and `/retry` step back inside a session.** `/undo` drops the last
  exchange — the last thing you said and everything the model said after it —
  from both the live context and the saved session; `/retry` is the same
  rewind with your message sent again. The rewind rewinds the *conversation*
  only: files the model wrote are untouched, and the pre-undo transcript is
  kept in `~/.gray/sessions/archive/`, so it is recoverable by hand. The cut
  always lands on a user turn, so no tool call is ever separated from its
  result.

- **`exec_prefix` runs the model's shell commands somewhere else.** One saved
  setting (`~/.gray/config.json`, or `GRAY_EXEC_PREFIX`) names a program that
  ends in a shell reading its script from stdin, so `docker exec -i dev sh -s`
  and `ssh box sh -s` cover both a local container and a remote box:
  ```json
  { "exec_prefix": "docker exec -i dev sh -s" }
  ```
  The command crosses as **text**, not as an argv the far side re-splits, so
  `$VAR`, globs, pipes, heredocs and quoting arrive exactly as written — the
  `ssh box sh -c 'ls'` trap cannot happen. Gray's non-interactive environment
  (`GIT_TERMINAL_PROMPT=0`, `GRAY_SESSION_ID`, `GRAY_CWD_REPORT`) is exported
  across the boundary too, because neither `ssh` nor `docker exec` forwards the
  client's environment. `current_dir` still applies to the local client, so a
  remote command starts in that account's login directory.

### Fixed
- **Windows installs work from one line.** `irm https://gray.alignment.id/install.ps1 | iex`
  failed three ways in 0.1.9: piped to `iex` there is no `$PSScriptRoot`, so `install.ps1`
  refused to run without a sibling `install-native.ps1`; that file was never published to the
  site anyway; and the native installer fetched a per-archive `.sha256` file the release never
  publishes, so every download-mode install died on a 404. `install.ps1` now fetches
  `install-native.ps1` from the same site over HTTPS and runs it as a script block (no
  execution-policy change), the release publishes it beside `install.ps1`, and the archive is
  verified against the channel's `SHA256SUMS-<channel>` file -- exactly one well-formed line for
  that zip, or nothing is trusted. The offline `-ArchivePath`/`-Sha256` route is unchanged.
- **The Windows installer defaults to stable**, like `install.sh`. `-Channel beta` still
  selects the per-commit build.
- **`-Wsl` no longer closes your PowerShell window.** Its two `exit` calls ran inside the
  user's session under `iex`; they now throw or return.
- The installers are ASCII-only: Windows PowerShell 5.1 decodes an uncharset `text/plain`
  response as Latin-1.
- **A provider error reads as a sentence, once.** A 429 printed its raw JSON envelope
  (`{"error": {"message": …, "type": …, "param": …}}`) on every retry row and again in the final
  error. HTTP errors now show the provider's own `error.message` (the full body still drives the
  classification), and a retry burst repeating the same cause is one row, not one per attempt.
- **Tool cards drop the log path.** Every bash card showed `log ~/.gray/shell/<session>/bash-<hash>.log`;
  the path stays in what the model reads (it pages the log back from it) but is gone from the
  card. A signal exit no longer says it twice: `exit 143 (SIGTERM) (terminated)`.
- **Claude caches again behind OpenAI-compatible routers.** The `cache_control` breakpoints were
  removed on 2026-09-23 on the theory that `prompt_cache_key` covers caching; Claude ignores that
  field and caches only at breakpoints, so Claude through OpenRouter re-billed the full prompt on
  every request. The breakpoints are back for Claude models.
- **Old reasoning no longer reappears under the answer.** When the band shrank at turn end, a
  refill reprinted remembered scrollback rows into the gap it left, and once the transcript had
  scrolled past the screen it picked the wrong ones: the first round's thinking showed up again
  below the final answer, above `Thought for`. The refill is gone; a shrink leaves blank rows that
  the next output fills.
- **The REPL composer rides the last rows of the screen from the first frame.** A fresh (or
  cleared) session used to park the input box and the footer right under the welcome banner, with a
  dead band of cleared rows down to the bottom of the screen: the pin only latched once the
  transcript had overflowed the viewport, and an explicit branch unpinned it again on every growth.
  The band is now positioned at `screen height - band height` unconditionally, so a shrink (status
  dock, live cards clearing at a tool result, end of turn), a growth and a resize all keep the
  footer's row the screen's last row and repaint what they vacate. Band budgeting makes the text
  area and the footer un-trimmable and sheds the most transient band first, so a busy screen loses
  the status dock before the transcript.
- **The input box keeps its top margin row.** 0.1.9 dropped the blank row the box owns above its
  `❯` row and leaned on the transcript's own trailing gap, so the prompt sat flush against whatever
  was above it. The pad row is back (and the caret follows the prompt row, not the pad), with
  `MIN_VIEWPORT_H` back at 4.
- **"Please continue…" no longer shows while the model is streaming.** The bare-Enter resume flag
  is armed when the REPL loop blocks on input, i.e. before the turn a bare Enter would continue is
  submitted, so mid-turn it was stale and the box kept painting the ghost over a live turn. It is
  dropped when a turn starts, and the hint is gated on the composer being idle.
- **A cron job added from the REPL comes back into that chat.** "Message me in a minute" fired,
  wrote its output under `cron/output/` and showed nothing in the conversation; the model polled
  with `sleep` to find out. A job added from inside a session (the bash tool's `GRAY_SESSION_ID`)
  now records that session as its origin, and whichever ticker fires it drops the result into
  `cron/inbox/<session>`. The REPL showing the session paints a `⏰ cron` card and, once idle,
  starts a turn with the result as a `[Cron delivery: <name>]` message. A background bash job that
  finishes while the REPL is idle starts a turn the same way, and queued `host/say` lines paint
  without waiting for the next keypress.
- **A parallel tool batch stops sitting in "Preparing tool" while it runs.** `tool_call_end` (the
  "args complete, executing" signal) fired for each member only after the slowest one finished; it
  now fires for every member before the batch starts.
- **A full-width numbered or diff row in a tool card stays on one row.** The card re-wrapped body
  rows two columns narrower than `tool_fmt` had already wrapped them, orphaning each full row's last
  word onto a continuation row.
- **A newline could smuggle a secret past the redactor.** The tokenizer splits on `' '` only, so
  `'\n'` glued neighbouring lines into one token: a secret below the first line of a shell chunk was
  written to the durable log and sent to the provider in the clear, and a secret that *did* fire armed
  the next glued token and deleted every line after it. Redaction is per line now, for every sink at
  once (bash output, `edit`, `write`, `grep`).
- **A secret split across a pipe read no longer leaks its tail.** The shell pump forwarded whatever
  each `read()` returned, so a token straddling an 8 KiB boundary was redacted in pieces. Readers
  now hold an unterminated line until its terminator arrives (4 KiB cap, flushed at EOF), per pipe,
  with the liveness stamp still taken on the raw read.
- **Concurrent credential writes can no longer erase each other.** The `auth.json` flock covered only
  the final write, so two gray processes updating the store (REPL plus cron fire, or two terminals)
  overwrote each other and the loser's credential was gone — a lost OAuth refresh meant a re-login.
  `/key` and provider removal took no lock at all on the same file; both now take it.
- **The plugin setup config is written through the repo's one private atomic writer.** The copy in
  `write_config` created the file at umask mode and chmod'ed it afterwards, and its fixed `config.tmp`
  name could be written through by a planted file or symlink.
- **The pinned self-update keeps no scratch directory behind.** `gray-installer-<pid>` under the
  shared temp dir (pre-creatable by another local user, removed only on success) is a private
  `TempDir` now, dropped on every exit including a checksum mismatch.

- **One blank row between blocks, and the card that owns none of it.** A tool card and a
  prompt card each shipped their own leading and trailing margin row *and* asked the
  transcript for a separating gap, so a card sitting between two paragraphs was fenced by
  two blank rows on each side (and a card after a card by four). Codex's rule is one blank
  row between blocks, contributed by the transcript alone: a block carries no outer
  margin of its own. The card formatters now emit their content only, and `ensure_gap` is
  the single owner of the separation, so a paragraph, a card and the next paragraph are
  always exactly one row apart.

### Changed
- CI and the release builds pass `--locked` on every platform, so a dependency edit without a lock
  update cannot ship from `main`.
- A bash result carries 12 KiB instead of 48 KiB (6 KiB head ++ 6 KiB tail),
  and what rides the wire is squeezed: color escapes are gone and a run of
  three or more identical lines collapses to one line plus a count. Every
  later request of the turn re-sends the whole history, so one big dump used
  to be re-billed for the rest of the session. Nothing is lost — the full log
  is on disk and the `Read more` hint names the exact byte window, now with
  4 KiB pages that fit the inline budget in one piece.
- Old tool output ages out of the context. A `ToolResult` of 8 KiB or more
  rides a request as a one-line citation stub once it is ten rounds old
  (arXiv:2607.25066 — masking costs about half an LLM summary and keeps the
  output addressable), and the mask moves in batches so the provider prefix
  cache stays warm between them. The stub names the tool-call id and this
  session's transcript file; the transcript itself keeps every byte. After an
  idle gap past the prompt-cache TTL the whole mask is applied at once instead
  — the next request re-bills the prefix either way, so the shorter prompt is
  free and is what gets cached from there on.
- `cat`/`sed -n`/`head`/`tail` of a file dedup like the `read` tool. The
  default profile is bash-only, so the repeated read that costs the tokens was
  the one with no dedup: an exact repeat of one of those reads, on a file whose
  mtime and size are unchanged, answers with a citation stub naming the
  command and the file — once, then the next repeat reads again. The ledger is
  the one `read`/`write`/`edit` already share, so the same file read through
  either surface dedups against the other, and `/new` and compaction keep
  their existing lifecycle. `GRAY_READ_DEDUP=0` still turns it off.
- The memory prompt and snapshot shrink. The keep/delete rubric moved out of
  the per-turn policy into `gray memory audit`, which already printed it, and
  the injected snapshot of each scope is capped at 4 KiB: newest entries
  first, with a line saying how many older ones were left out. ~700 policy
  tokens became ~500, and a memory that grew without bound can no longer grow
  the system prompt with it.

## [0.1.9] - 2026-09-30

### Fixed
- **The REPL composer stays on the last rows of the screen.** Once the transcript overflows the
  viewport, a latched `bottom_anchored` keeps the input box and the footer pinned to the screen's
  last rows instead of parking them above cleared rows; a shrink (status dock, live cards clearing at
  a tool result, end of turn) slides the viewport down and repaints what it vacated with the surface
  colour. Band budgeting makes the text area and the footer un-trimmable and sheds the most transient
  band first, so a busy screen loses the status dock before the transcript.

## [0.1.8] - 2026-09-30

### Fixed

- Heredocs survive the cwd-report suffix. `bash` appended
  `; __gray_rc=$?; printf ... ` to the command text, so a command whose last
  line was a heredoc terminator read `EOF; __gray_rc=$?` and the terminator
  never matched: the whole suffix landed inside the heredoc body — a shell file
  written with a garbage trailer, or a `SyntaxError` for an interpreter
  heredoc, silently (`rc=0`). Each piece of the suffix now sits on its own
  line, which also stops a trailing `#` comment from eating it and makes
  `cmd &` legal. 33 of 47 DeepSWE runs in the 2026-09-29 retro reported this;
  it cost each a wasted turn at best.

- The `windows-runtime` CI gate stops hanging on the search-index bench.
  Every `ci` run since the search-as-command merge (#145) died at
  `index_vs_spawn_tax` — "running for over 60 seconds", then silence until
  the job's 60-minute budget was spent. The hang had no reachable timeout:
  the bench's deadline assert lived inside its own poll loop, but the call it
  polled (`SearchPool::warm_picker`) never returned — it took the pool's
  `resident` mutex with a blocking `lock()`, and index construction held that
  same mutex across everything fff does, which on Windows stalled inside
  unbounded dependency waits (LMDB writer lock, git status, watcher init).
  The probe is now non-blocking (`try_lock` with a ~50ms budget, then "not
  warm" → fd/rg answers), construction runs with no pool lock held and is
  deduped by root, and every bench phase carries a hard timeout that fails
  naming the phase. A wedged build now costs one search its fallback lane —
  and costs CI a two-minute failure with a name on it — instead of a 60-minute
  silent hang. `windows-focused` takes a `test-path` input, so a native
  single-test iteration no longer means editing the workflow.

### Added
- `gray cron add "<schedule>" "<text>" --reminder` stores the text and delivers
  it verbatim at fire time. A reminder runs no agent turn, no pre-script, no
  skills and no tools, and its name (when `--name` is omitted) is a slug of the
  exact text — typos included, never rewritten. `--reminder` with `--script` or
  `--skills` is rejected. `cron_delivery` JSON lines now carry `kind`, `status`,
  `elapsed_ms` and `final_text`; `job_id` and `path` remain routing/log fields.
- A cron delivery is the final assistant message, not a transcript. The
  `[tool:…]` / `[result:…]` stream, the `Cronjob Response:` frame, the
  `(job_id:)` line, the dashes, the stop/manage footer and the output-file path
  are gone from the chat text, and the origin-session mirror no longer carries a
  tool log into the conversation. The full transcript still lands in
  `cron/output/<id>/<ts>.md` at mode 0600.
- A fire that failed before producing output now reaches the chat as a red
  `failed` delivery instead of silence.
- Cron transcripts are redacted before they are written to disk or shown:
  exact values from `<home>/auth.json` plus `gray_core::redaction`'s token
  shapes. Paths stay verbatim in a secret-free transcript. A length cap that cut
  an `<untrusted-output>` block open now closes it, so the transcript always
  carries balanced tags.

## [0.1.7] - 2026-09-29

### Added

- The composer keeps its place, and its footer stops flickering. A latched
  viewport floor (`latched_viewport_floor`) grows the frame by exactly what
  the pre-computed dock estimate short-cuts mid-stream, and the footer gauge
  paints on the frame's last row (`footer_paint_row`) instead of being pushed
  past the bottom and skipped for that frame — `Ω 223.8k/300k` and the pad band
  under it now ride out a mid-turn text wrap. Shrinking the viewport keeps its
  top edge fixed, so no blank scrollback is painted behind the box.

- Bare Enter continues. While the last turn is resumable, the empty input box
  shows a dim `Please continue…` ghost hint and submitting empty text continues
  the conversation; a box with text (or an attachment) still submits it.

- Streaming rows hold orphan punctuation. A lone `.`/`,`/`?` arriving as its own
  delta is held until the next chunk says whether it belongs to it, then
  released glued to what follows — no more a frozen lone-`.` transcript row at
  an interrupt.

### Fixed

- `~/.gray/provider_models.json` no longer accepts loopback base URLs. A local
  server's port changes on every start (and a unit test's is random) and
  nothing evicted old keys, so every one was a permanent dead entry — 43 had
  piled up. Remote providers still persist, so `/model` still paints its cached
  list instantly.

- The provider model-list fetch no longer rides the ambient Tokio runtime: a
  background refresh that outlives REPL shutdown used to kill its thread with
  `Tokio 1.x context ... being shutdown`. It runs in its own short-lived
  current-thread runtime.

- Binary detection in the read guard no longer magic-sniffs the first bytes —
  the NUL check decides — and a regular-file-to-FIFO swap between the guard and
  the open is now caught by an `O_NONBLOCK` open instead of hanging the turn.

### Changed

- Self-update hashing uses the `sha2` crate that is already a dependency
  instead of shelling out to `sha256sum`/`shasum` and writing the tarball to a
  temp file.

- gray-markdown drops the incremental open-block cache (its measured cost was
  maintenance, not reads) and the LaTeX-to-unicode stack — raw TeX shows as
  typed. Unicode repair uses a minimal Latin accent table instead of the
  `unicode-normalization` crate, so the dep count holds.

- The shell lane is one type carrying the live child, its process-group guard,
  the output pump and the liveness clock, instead of four parallel ones.

### Chore

- The internal working journal (superpowers plans, study notes, session
  records) is untracked from the public repo; reference and product docs stay
  tracked.

## [0.1.6] - 2026-09-28

### Added

- `/update` and `/restart` in the REPL, the two halves of landing a
  self-update. `/update` checks the channel, asks before installing, and says
  what to do next; `/restart` puts the running gray on the binary that is on
  disk — the gateway daemon first (it keeps running the build it started
  with), then this session re-exec'd into the new one, resuming the
  conversation with `resume --last`. Neither codex nor hermes has either: codex
  shows an update popup at startup and hands you a `brew upgrade` line, and
  hermes-rs's `restart` tears down LSP clients. A CLI that installs its own
  updates owes you a way to land on them.

  The gateway half distinguishes who owns the process. Installed under a
  supervisor, the supervisor restarts it. Running with nobody supervising it
  — a hand-launched `gray gateway run` — it is stopped *and* started again on
  the new build, because stopping without the relaunch would take a working
  gateway down and call it a restart.

- Foreign plugin packages work with zero per-plugin code: `gray plugin
  install <git-url>` now also takes a package's `commands/*.md` and
  `.opencode/command/*.md` prompt files, any installed package's `AGENTS.md`
  is served into every turn, and its command files become slash commands
  that run as prompts (ponytail's ruleset + six commands included). An
  optional package `gray.json` declares a state file so `/x mode`-style
  switches persist. Package code is still never executed: hooks, MCP
  servers, and lifecycle scripts stay out of scope.

### Changed

- The gray mark animates. `assets/logo-animated.svg` grows out of its own
  centre: the gem blooms first, then each of the 25 facet lines draws
  outward from the vertex nearest the centre, staggered by distance so the
  core lands before the outline. The source path — one path, nonzero fill
  rule, facet lines as windings that cancel — is reused verbatim as the mask
  the lines grow inside, so a line can only ever paint pixels the finished
  logo already has as line: the last frame is the logo, verified pixel for
  pixel. Pure CSS with no JS, it runs inside `<img>`, and it degrades to the
  finished mark when animation is unsupported or `prefers-reduced-motion` is
  set. `scripts/animate_logo.py` regenerates it (`--lines` for the
  transparent variant on dark surfaces, `--frames N dir` for previews);
  `assets/logo-grow.mp4` is the 1.9s preview.
- The startup banner is the gray ASCII logo again. The graychan art is
  `/hehe` only, and `/hehe` is a toggle: press it again to drop the art and
  get the logo back.

- The `/model` picker no longer waits on the network every open: the last
  fetched provider list is cached on disk and paints instantly, the live
  fetch refreshes it in the background, and a `─ recent ─` divider separates
  your recent models from the full list.

- `bash` takes `wait_ms` on `action:output` and `action:status`, so a single
  call can await a job instead of polling it once per turn. Capped at 600s,
  and every wait comes back with a liveness verdict: the log either grew
  while we waited (still producing) or stayed silent (possibly stuck — the
  agent's cue to inspect or cancel it).

### Fixed

- A command that goes silent no longer blocks its tool call forever. The
  blocking `bash` lane waited on `child.wait()` with no bound and reported
  nothing while it waited, so an external process that wedged at shutdown —
  a Playwright `browser.close()` race, reproduced in
  `docs/shell-hang-postmortem-2026-09-28.md` — held one call for 9m44s until
  the user cancelled, and the evidence that would have explained it (the
  job's log, finished at spawn time) was invisible until the call returned.
  A command that sets no `timeout` and emits no new output for 600s is now
  handed to a background job and the call returns immediately: `still
  running · job <id> · silent: no new output for 600s · log <path>`, not
  killed, with the agent's cue to inspect, await or cancel it. A chatty
  command is never touched — every output chunk resets the bound — and the
  reverted 30s/120s defaults stay reverted: this reports, it does not kill,
  because a long build and a wedged process have to stay distinguishable.
- The band between the last transcript row and the input box stops showing
  a stripe of the terminal's default background. Plugin-widget rows, the
  queued-follow-up preview and the ask modal were rendered as bare
  `Paragraph`s — transparent — so on a terminal whose default background
  differs from the theme they painted as a foreign block through the middle
  of the composer whenever a turn streamed (worst with a widget installed:
  its rows appear only while it has something to say). Those rows now carry
  the composer's own background like the live tool cards and the input box.
- The REPL composer holds its place. The inline viewport only re-anchored
  when its rows overran the bottom of the screen, so every viewport resize
  walked the input box and footer with it: a tool call grew them (status
  dock + live tool card) and the tool result shrank them again, leaving the
  footer parked above dead terminal rows while the turn kept streaming.
  Once the transcript has filled the screen the composer's fixed rows now
  stay on the screen's last rows, the dock/card rows above them scroll
  instead, and a shrink repaints the rows it vacated with the composer's
  own background. A transcript shorter than the screen still hugs the
  conversation, as before.
- The REPL footer's right segment stops walking across the bar mid-stream.
  Whether the reasoning-effort badge paints depends on a reasoning flag that
  background discovery keeps writing after startup (the provider's `/models`
  at `repl/mod.rs`, then models.dev), so on models whose two answers disagree
  — StepFun's own gateway reports `step-5-preview` as non-reasoning while
  models.dev marks it reasoning — the badge appeared and vanished a frame or
  two into a turn, shifting `Step 5 Preview · xhigh` eight columns. The
  visibility is now snapshotted once at the beginning of each turn, so the
  footer holds its shape while anything streams; the provider's converged
  answer still lands between turns.
- A 503 burst outlasting the provider's own 5-attempt budget no longer kills
  the turn the user is waiting on: the agent loop retries the whole request
  (up to 2 more times, short ramp, nothing streamed yet — a visible delta
  still ends the turn instead of replaying text you already read).
- `401` responses whose body says the model isn't supported (OpenRouter's
  `ModelError` shape) classify as a bad request, not an auth failure — no
  more "check API key" advice for a model problem.
- Empty tool-call padding deltas (gateways that append `{index}`-only
  entries to the final chunk) no longer materialize ghost fragments, so the
  `dropping tool call index N with empty name` warning spam is gone.
- `gray view` inside a compound shell command no longer reads as success with
  nothing attached: the bash tool appends a note that the image was NOT
  attached and how to re-run it bare, and the CLI fallback line says the
  terminal has no image protocol instead of a bare `viewed …`
  (`docs/bug-gray-view-compound-command.md`).
## [0.1.5] - 2026-09-26

### Changed

- The search index is a command, not a lane inside the `find` and `grep`
  tools. 0.1.4 left those two tools answering differently depending on the
  directory, the pattern and a decade of glob semantics — and a missed rule
  there is a wrong answer, not a slow one. `find` and `grep` are `fd`/`rg`
  again, unconditionally, and `gray find PATTERN [PATH]` / `gray grep PATTERN
  [PATH]` own the index: the same answer, served warm, with the fallback lane
  being the very tool the command stands in for. Both are claimed by bash like
  `gray view`, so a model reaches them without `gray` on its PATH.

  The policy is cost-first, which the tool placement had hidden: the index
  lives in process memory, so a fresh process holding none paid a full scan —
  1.4s against `fd`'s 20ms on a 20k-file repo, a "speedup" 70x slower than the
  shell it replaced. Now the first search in a process goes to `fd`/`rg` and
  starts the index in the background; every search after that is index-served.
  Cold `gray find` on that repo: 21ms. What the index is actually worth is
  grep on repeat searches (2.9x the tool lane); `find` is a wash.

- `cat` is no longer a second way to see a picture. It returned a
  full-resolution vision block while `gray view` capped at the shared 2000px,
  so the model had two paths with two answers and picked by habit. `gray view`
  is now the only one: `cat <media>` says so in one line instead of streaming
  binary into the context. Same text, same tool, one fewer thing to learn.

### Fixed

- A search cancelled before it starts now answers `cancelled by user`
  instead of racing the spawned `fd`/`rg` child's first line, which could
  return a finished result for a call the caller had already given up on.

## [0.1.4] - 2026-09-26

### Added

- `find` and `grep` answer from a resident file index instead of spawning
  `fd`/`rg` per call. A watcher-backed `fff-search` index is built lazily per
  search root, ranks hits by frecency, and serves the next search out of warm
  memory: measured on this repo, `find` 9.7ms against `fd`'s 17.8ms and `grep`
  17ms against `rg`'s 95ms, with identical result sets. The tool surface does
  not change — anything the index cannot answer exactly (a non-git root,
  `ignoreCase`, a negated or depth-anchored glob, an invalid pattern, a file
  target) falls straight through to the old lanes, and a cancel still stops at
  once instead of waiting out a cold scan. Design and decline rules:
  `docs/fff-search-index.md`.

- `gray view PATH...` shows an image file as an image (downscaled to the 2000px
  cap, the one shared with the `read` tool and pasted attachments). The `view`
  *tool* that 9ae15d3b deleted comes back as a command: bash's one vision path
  now claims `gray view <path>...` before the shell runs, alongside
  `cat <path>` (full resolution) — so an agent checking a rendered chart,
  screenshot or diagram gets an image instead of pixel soup, with no new tool
  in its toolset. Multi-path by design; a leading `~` is expanded, since
  nothing else would do it before the shell runs.

- `gray view movie.mp4` shows a contact sheet of sampled frames, so an agent
  can *see* a recording without shipping the whole file into the context;
  `--frames N` sets how many. Gemini and Gemma models get the native video
  instead of the sheet, and an oversized file says so rather than silently
  downscaling past the cap.

- `/gateway` is the connections picker: every installed app, its own status,
  and Enter on a needs-setup row runs *that app's* setup — the channel picker
  covers DMs, setup is token-first, the configs an app writes land in the
  user's home rather than gray's, and `gray gateway setup <app>` does the same
  headlessly for scripts.

- `gray --json progress` narrates a turn: `tool_started` / `tool_ran` /
  `tool_finished` rows carrying disclosed, bounded, redacted output plus the
  internal call id, and `thinking` phase rows. A front end can render live
  tool activity and a separate persistent tool card without parsing prose.

- Memory carries a turn: a one-sentence profile summary is injected with it,
  the prompt asks the model to show a memory's KEY before leaning on it, and
  the daily ingest is mechanical and bounded — append-only edits, daily caps,
  and no verbatim duplicates under a new key.

- Provider plugins join the plugin protocol at 1.2: host-owned credential
  refs, sidecar RPCs, cache/runtime roles, `/connect` plugin login, and an
  OpenAI dynamic provider profile. Codex/ChatGPT OAuth ships as a first-party
  optional plugin (`plugins/codex-auth`), so `/connect` discovers auth
  providers only when one is actually installed and enabled.

### Fixed

- An interrupted sidecar or provider stream no longer turns a usable partial
  answer into an error. A provider stream that ends without its completion
  marker is finished with a capped, nonfatal interruption notice rather than a
  `CoreError`, because the visible delta is already committed to history and
  replaying it would duplicate text the user read. On Windows a blocked pipe
  write is bounded by a worker task instead of stalling the runtime thread, so
  cleanup can actually terminate the child; child termination after a write
  timeout is bounded, and an already-exited child id no longer wedges cleanup.

- The default prompt points the agent at `gray view`, not `cat`, for images —
  `cat` still returns bytes, but the agent is told which one to reach for.

- Prompt caching drops two pieces of pi-parity over-engineering
  (`cache_control` masking and `x-session-id`), and `/resume` previews the
  latest message of a session rather than its opener.

- A 23-finding source audit landed with its sweep: drive-named archive entries
  refused on every platform, symlink-cycle and atomic-pid-claim guards,
  serialized config read-modify-write, a log-rotation guard that acquires
  before it opens, and the remaining secret-redaction gaps in tool output.
  Dispositions: `docs/audit-fixes-2026-09-22.md`.

## [0.1.3] - 2026-09-22

### Added

- Onboarding points at one place: a run with no model configured, and `/model`
  with nothing set, both say `run /connect to set up your provider & key` (with
  `/model provider/id` and `/help` as the alternates) instead of naming
  `/provider`, which `/help` never listed.

- Official plugins now ship in this monorepo under `plugins/` rather than a
  separate `grayplugins` repo, so `gray plugin install <name>` can never point
  at a repo that does not exist. Each directory is one sidecar — a single
  `plugin.sh` speaking protocol v1 NDJSON over stdio, with `echo/` as the
  reference implementation — and `plugins/index.json` is the catalog
  `gray plugin install` reads. Push tag `plugins-v<version>` (which must equal
  every manifest's `version`) to run `plugins-release.yml`: it syntax-checks
  each sidecar, tarballs the directories, and publishes a `plugins-v<version>`
  release with `SHA256SUMS-plugins`. `discord/`, `background/` and
  `permissions/` are scaffolds until the real bridge/runner/gate logic is
  ported in — each file's TODO says where.

### Fixed

- Compaction pinned the stable anchor by *value*: the retained tail was
  filtered with `retain(|m| m != &anchor)`, which deleted **every** message
  equal to the original intent — including a later turn that legitimately
  repeated the prompt — and left the request ending on an assistant message
  instead of a user turn. The walk now starts past `candidate[0]`, the
  anchor's own position, so only that one copy is excluded. As a side effect
  the anchor's tokens are no longer charged to both the pinned segment and
  the tail (arXiv:2512.22087).

- The context-overflow path compacted the *unscrubbed* history: a salvaged
  partial that the CCRM scrub (arXiv:2605.08563) had flagged rode the
  compaction trigger in full, so the failed trajectory was baked into the
  summary and reached every later request — exactly what the scrub exists to
  prevent. The scrub is now one view (`Agent::scrubbed_messages`) shared by
  the outbound request and the compaction input, so both carry the one-line
  marker. The persisted transcript still keeps the full text the user saw.

## [0.1.2] - 2026-09-22

### Added

- `/gateway` (alias `/gw`) opens a connections panel: one toggleable row per
  installed app (the merged plugin registry, so a transport appears the day it
  is installed), a rule, then one-line pointers at daemon, cron and memory —
  `gray gateway status`, `/cron` and `/memory` already print everything about
  those, so the panel names the command instead of restating its output. An app
  row carries what it still needs (`needs setup` when its default config file
  is absent — existence only, never the file, which holds the token) and the
  commands its own manifest declares; nothing is invented on its behalf.
  `space` flips an app's enabled flag through the same registry path
  `/plugin` uses, `/gateway on|off` still flips the persisted gateway master
  switch, and piped stdin prints the rows as text. `/gateway` and `/gw` are
  real commands again (they previously answered "the TUI gateway is gone")

- `gray login`, `gray whoami`, `gray logout` (and `/login`, `/whoami`,
  `/logout` in the REPL): enroll this machine with gray.alignment.id. The
  site's account page mints a one-time 5-minute code from a Supabase session;
  `gray login` exchanges it for a long-lived `gray_...` registry token stored
  in `~/.gray/registry-token.json` (mode 0600, same atomic writer as
  `auth.json`). Bare `gray login` prints the walkthrough and prompts for the
  code; `gray login <code>` is the non-interactive form the site's copy
  command emits. `gray logout` revokes the token server-side before dropping
  it, and logging in again revokes the token it replaces so a re-login never
  leaves a working credential the machine has forgotten. All three run before
  provider configuration, so a fresh machine can enroll before it can run a
  turn. `GRAY_REGISTRY_URL` points at a local registry
  (`pnpm backend:dev`); cleartext http is accepted only on loopback, since
  every call carries the token. Nothing in gray is gated on an account — the token
  only names the caller on registry calls — and the onboarding banner now says
  so instead of implying a login exists

- `/cron` and `/memory` are interactive on a TTY, riding the same picker loop
  as `/plugin` and `/skills`: `/cron` lists every job (name, id, schedule, next
  run, last status) plus the ticker's liveness row, and `space` pauses/resumes
  in place through `CronStore::set_paused`; adding and removing stay on the
  `gray cron` CLI. `/memory` lists every curated entry (key, scope, first
  line) read-only — forgetting stays `gray memory remove <key>`, because a
  picker must not make deletion a keystroke. Headless output is unchanged for
  both. The shared manager loop gained the axes these panels needed:
  per-row `read_only` (separators and pointers carry no switch), a
  `supports_remove` flag (listing panels leave removal to their command), and
  an `errors_tab` flag (package-install errors are noise on a cron listing)

### Changed

- Memory entries carry their latent reasoning. The policy now asks every saved
  entry to record the failure or correction that prompted it (quoted), whether
  it has recurred since, what was already tried and falsified, and the verbatim
  text of any entry it replaces — the keep/delete rule from arXiv 2608.11095,
  whose finding is that an instruction nobody can justify is an instruction
  nobody can safely delete, which is why prompt files only ever grow. A why
  without its outcome is worse than none. The rule itself: if an entry's failure
  has not recurred since the entry was added it is probably preventing that
  failure, so keep it; delete only when the failure kept recurring anyway or the
  entry duplicates another's target, and carry the removed entry's falsified
  attempts into its replacement
- `gray memory audit` reports which entries lack a why, which duplicate
  another's target, and which record a falsified outcome, with the rule above
  printed beside them. It deletes nothing — the paper's own warning is that
  automating the deletion emptied one prompt in eight and lost satisfaction on
  exactly those — so the decision stays with a human
- Repeated net growth with no removal (three consecutive saves) now prints a
  one-line warning pointing at the audit: unbounded growth is the disease, and
  it is visible in the entry count long before it is visible in behavior
- `AGENTS.md` / `CLAUDE.md` may carry `# r<n>: ...` rationale comments for a
  rule. They stay in the file for whoever edits it and are stripped before the
  rules reach the model, so rationale never costs the executor tokens — and
  the served block says so, so an editor preserves them. Files without such
  comments render byte-identically to before
- Windows installs natively by default. `dist/install.ps1` no longer routes a
  bare invocation into WSL: with no arguments it installs `gray.exe` into
  `%LOCALAPPDATA%\Programs\gray\bin`, verifies the archive checksum, extracts
  only `gray.exe` / `LICENSE` / `THIRD_PARTY_NOTICES.md` from the ZIP, and
  updates the user PATH. `-Wsl` remains an explicit compatibility route that
  pipes `install.sh` into a distro, and a native failure never falls back to
  it. The "experimental" and "acceptance pending" wording is gone from the
  installers and docs, and the README platform table lists Windows as native
  x86_64. Still documented as unsupported, unchanged by this: gateway and cron
  execution, self-update, Unix-shebang plugins, and ACL hardening of
  credential files

## [0.1.1] - 2026-09-21

- Windows builds ship with the release: `gray-<channel>-x86_64-windows.zip`
  alongside the four tarballs, checksummed into the same `SHA256SUMS` file.
  `install-native.ps1` installs it without elevation, probes the binary with a
  bounded 10s timeout, and replaces a running `gray.exe` through a staged
  copy-plus-backup rather than an in-place write. It is exercised in CI on
  windows-2025 under both PowerShell 7 and Windows PowerShell 5.1. The public
  `install.ps1` still defaults to installing inside WSL; native is opt-in via
  `-Native`
### Added

- Prompt-cache warmth timer + cache-miss warning in the composer. The
  footer carries a `◷ 4m` countdown next to the cache-hit percentage —
  how long the last request's prompt cache stays warm before an idle gap
  re-bills the whole prompt (Anthropic's `cache_control` and OpenAI's
  automatic prefix caching both expire after ~5 idle minutes), fading in
  the last minute and hidden entirely when the provider never reports
  cache activity. When a request re-bills tokens the previous one should
  have served from cache — an idle gap past the TTL, a model switch, or a
  provider-side eviction — the transcript gets a warning row
  (`⚠ Cache miss after 6m idle: 100k tokens re-billed (~$0.35)`) once the
  miss crosses 20k tokens or $0.10 over a full hit, so routine breakpoint
  noise stays silent. Detection is a port of pi's
  `packages/coding-agent/src/core/cache-stats.ts` (reference checkout
  under `reference/pi-mono`) onto gray's per-round `StepUsage` reports;
  compaction and `/new` reset the baseline, since a fresh summary is new
  content rather than re-billed content
- Remove a provider from the connect modal: `shift+enter` on a highlighted
  provider (the modal footer advertises it only for a row that holds a stored
  credential) opens a confirmation naming the provider and its endpoint, and
  `enter` deletes the credential — `auth.json` entry plus the active
  provider's second copy in `config.json`, so a removal cannot resurrect on
  the next start. `/provider` reloads the agent and reports the removal
  instead of announcing a connection
- Gateway daemon (`gray gateway ...`): the always-on host that fires cron with
  no REPL open. `run` is the foreground daemon (60s cron ticker with the same
  `HeadlessRunner`/`SaveLocalDeliver` as `tick`/`serve`, plus a control socket
  at `$GRAY_HOME/gateway.sock` answering `identify`/`status` — one JSON line
  in, one out, hermes wire shape); `install` writes a user service (runit
  `run`+`log/run` on Void, systemd `--user` unit elsewhere, `--print` previews,
  `--no-start` defers), `start`/`stop`/`restart` drive it, `uninstall` removes
  it, `status` reports daemon + service + ticker health (exit 1 when down).
  Process shape follows the hermes gateway: O_EXCL pid claim with
  `/proc` start-time against PID reuse, `gateway.state.json` recording why the
  last run stopped, socket-first liveness with pid-file fallback, 0600 socket,
  supervisor detected from the real init (never inferred outside-in), and a
  bounded 65s drain of in-flight fires on SIGTERM/SIGINT. `install`/`start`
  wait up to 10s for `runsvdir` to pick up a fresh service dir (it rescans
  every ~5s) instead of racing it, and `stop` tells runit-stopped vs
  tick-draining apart (was a `⚠ still running` either way).
- Cron in-chat firing: background REPL tick, `/cron` dashboard, delivery seam.
- Cron workstream B: `gray cron tick|serve|pause|resume|run`, job skills +
  pre-run scripts, local-file delivery (`cron/output/<id>/<ts>.md`).
- Cron ticker liveness: every tick pass writes a heartbeat
  (`$GRAY_HOME/cron/.last_tick`), and `gray cron list`, `gray cron add`, and the
  `/cron` dashboard report it — a store nobody is ticking now says so instead of
  printing a `next=` that will never arrive.
- Plugin system: `gray-plugin` crate with Plugin trait, builtin tools as profile-ordered plugins, `gray.yml` profile loader + sidecar entries, sidecar hook protocol over stdio with timeout/crash degradation
- Gateway daemon: `gray-gateway` crate (Telegram/Discord/Slack), real Discord adapter with slash commands, OAuth2 invite URL, full `/gateway` REPL suite, delegation durability
- Cron jobs: schedule/store/CLI + REPL, local wall-clock daily schedules, AI self-scheduling via `schedule_task`
- Dynamic context window via models.dev + disk cache (LiteLLM table, proportional reserve/keep), `/context` visual modal with suffix completion and thousand-separator parsing
- Usage/cost tracking: session cost from LiteLLM rates, footer + `/usage`, persisted session totals
- Skills: `skill` tool loading SKILL.md bodies, `/skills` command, discovery across opencode plugins/agents/claude skills
- Anthropic prompt caching always-on with cache hit-rate display; reasoning summaries on Responses API
- `request_user_input` tool (question overlay) so the agent can ask the user mid-turn
- Codex-style session resume (`--last`/`--all`, picker, transcript replay)
- `/effort` thinking-level selector and `/thinking` toggle
- Auto-compact on threshold/overflow; exploration-stall guard
- Noir space marketing site (landing/docs/pricing, favicon/OG/robots/sitemap) deployed to gray.alignment.id
- Multi-platform releases (darwin x86_64/aarch64, linux aarch64) with release channels (`RELEASING.md`)
- Startup update check + `gray update` subcommand
- Bulk hermes→Rust 1:1 port slices across core/cli/tui/tools/plugins/gateway/provider/sandbox/state/cron/acp
- Effort picker filtering: online models.dev capability filter with offline static ARM fallback
- Wire is_error flag, DeepSeek provider path, resume-replay, retention policy, and chat-shard routing
- Windows cfg gates for platform-specific code paths
- Resume messages for restored sessions
- Shift+Enter newline handling in composer
- Footer/badge/panel TUI chrome updates
- Attach guards for file attachment paths
- Glob tool for file pattern matching
- Session-ID threading across turns
- prompt_cache_key passthrough for chat requests
- `gray sessions prune --older-than-days N` for session-store GC; `persist_redacted: true` gateway option to scrub secrets from persisted gateway transcripts
- Verified installs: SHA256SUMS published per release, checked by install.sh (S1)
- `GRAY_NO_UPDATE_CHECK=1` and 24h update-check cache (L4)
- Gateway autostart defaults off; corrupt gateway.yaml warns instead of silently resetting (S2, S3)
- Safety / Subcommands / Platform / gateway docs in README (D2, S4)

- The connect modal's footer and the install manager's per-tab footers share
  extracted same-file helpers instead of repeating the render scaffolding
  three times each (-188 net lines across the two files). Behavior is
  unchanged, including the connect modal's conditional `shift+enter` hint,
  which only appears for a row that actually holds a stored credential
### Changed

- `gray plugin install discord` compiles the plugin from its pinned commit
  (`cargo build --release --locked`) instead of pip-installing a Python
  package, so installing a first-party plugin needs no interpreter. The
  catalog is Rust-only; user-written plugins stay language-agnostic
  (`GRAY_PLUGIN_PATH`, `plugin.sh`). A source pin must be a full commit ID,
  and the built binary has to answer `plugin/manifest` with the expected
  name before it is registered
- Clipboard/image paste is core again: `arboard` + `image` are always compiled in, no `--features clipboard` needed (kept as a no-op alias)
- Removed the native messaging gateway: deleted `crates/gray-gateway` (adapters, daemon, pairing, delivery, systemd), the `plugins/gateway` sidecar, `gray gateway ...`/`gray send`, and the `telegram`/`discord`/`slack`/`all-platforms` features. Chat returns as a plugin; `gray cron --deliver` targets are stored opaquely until a delivery backend exists. Dropped the `--all-features` CI checks.

- Multi-line input is no longer clipped by the inline viewport. The viewport
  cap was pinned near 14 rows regardless of terminal height, so a pasted
  paragraph that wrapped to 12 content rows lost its last row and anything
  longer was cut hard. The cap is the terminal height now (minus the shell
  prompt row); the idle 14-row transcript is unchanged
- The default tool surface stays bash-only, and `bash` now carries image
  vision: `cat <image>` returns the file as a vision block at full
  resolution (decode, EXIF orientation, re-encode at native size — no
  downscale, no halving) instead of the binary garbage a shell would
  stream. The claim is deliberately narrow — exactly `cat` plus one bare
  path — so flags, pipes, redirects, globs, and multi-file cats run
  normally, and missing or mislabeled files fall through to the shell's
  own error. A separate `view` tool was tried and removed the same day,
  on one principle: a capability the existing surface can carry does not
  need a new tool. `tools-minimal` is pinned bash-only by a test
- Project rules arrive without being asked for: the nearest `AGENTS.md` /
  `CLAUDE.md` above the working directory is served every turn as a
  self-describing `<project_context>` block (nearest ancestor wins, the
  gray-home file is skipped since it is the stored system prompt, 32K-char
  cap), so repo rules stay in the permanent prompt instead of arriving as
  prunable tool observations that can fall out of context mid-session
- An explicit `/skills <name>` invocation now pastes a binding directive
  ahead of the skill body — the instructions are binding for the current
  task, drop any conflicting plan — because a bare body pasted mid-task
  reads as background material and the model resumed its previous plan.
  The per-turn `<available_skills>` block gained the matching mid-task
  clause: stop and read a matching skill before continuing
- The default system prompt is 31 lines, down from 39: the three prose
  sections folded into workflow steps and two guideline bullets (both
  verify-contract sentences preserved verbatim), and the project-rules /
  skills narration deleted — both blocks explain themselves

### Fixed

- Tool headers no longer panic the REPL on multi-byte commands. The
  one-line command/arg preview byte-sliced at a fixed offset 80, so a
  command whose first line carried an emoji (or any wide char) straddling
  that offset — a pasted PR review's 🟠 merge-risk marker did exactly this,
  killing a live session mid-tool-call — crashed with `byte index 80 is
  not a char boundary`. The cap is now counted in display cells and cut on
  a char boundary (the repo's `text_width` helpers), so ASCII commands cut
  at exactly 80 as before and wide text fills the same 80 cells instead of
  a quarter of the way in. The same fixed-offset pattern was audited
  across the crates; the only other byte-slice site is ASCII-guarded
- Bash has no default timeout any more: commands run until they exit, and an
  explicit `timeout` is opt-in (clamped 1–3600 s) with the agent-level
  last-resort stop raised to 3660 s. The tool description used to promise
  120 s while the code killed at 30 s.
- A failing command piped into a pure text filter no longer reads as success.
  `sh -c` reports only the last stage's status, so `pytest -q | head -40`
  returned `exit 0`; the exit report now names the masked stage and covers
  `head`/`tail`/`cat`/`less`/`awk`/`sed`/`tr`/`cut`/`column`.
- Missing commands are explained instead of just failing: the result carries
  "`rg` is not installed here · use an equivalent you already have …".
- Truncated output names the omitted byte window and the offset of the next
  page, and pages are 16 KiB instead of 4 KiB.
- The shell inline budget is 48 KiB (was 12 KiB), the turn event cap is 500k
  (was 100k — long runs died on "turn event limit exceeded"), the loop guard
  nudges at 3 identical tool+args and only aborts at 6, and a dropped
  provider stream keeps complete tool args with a warning instead of killing
  the turn.
- Sampling is reachable: `GRAY_TEMPERATURE`/`GRAY_TOP_P` (env or saved
  config) are sent with every request and omitted when unset. Memory size
  caps are gone and `gray memory list/show/set/edit/remove/clear` exists.
- tps is now measured over streaming time only. Every rate (working pill,
  end-of-turn `Thought for … · N tps`, headless footer) divided by the
  whole-turn duration, so a turn that spent 40s in tool calls and 4s
  generating reported ~13 tps instead of ~125 — tool waits and inter-round
  gaps now never enter the denominator (`TurnStreamClock`). The `· 40s`
  duration next to it stays whole-turn on purpose
- Interrupted turns now save a complete transcript. The REPL gave a cancelled
  run 5s to clean up and then dropped it; a stall nothing can interrupt (a
  plugin `tool/before`/`pre_tool` hook, an in-flight compaction, a tool that
  ignores cancellation) skipped the loop's own cancel cleanup entirely, so the
  session stored an assistant `tool_use` with no `tool_result` — strict
  providers then 400 on resume and the session is bricked for good — and the
  partial text the user had already watched stream by was lost. The turn is now
  repaired on the way out (`Agent::repair_dropped_cancel`): unanswered calls
  get a synthetic `cancelled by user` result and the streamed text is
  salvaged, exactly once
- `plugin list` / `/plugin list` now show `install plugin` commands (e.g. discord): the list merges `commands.json` CLI entries with `lock.json` sidecars (CLI rows tagged `[command]`), and `enable`/`disable`/`remove` route to whichever registry owns the name (was `not installed`); `update <command>` warns and no-ops like other non-index sources. `gray plugins` (CLI) is pinned as the `gray plugin` alias by test
- Cancelling a turn no longer discards the in-flight tool's own report: both
  cancel paths (single dispatch, parallel join) abandoned the future on the
  same token the tool watches, so partial output and the process-group kill
  never ran and the turn answered with a bare synthetic `cancelled by user`.
  A cancelled tool now gets a bounded 3s window (inside the turn's own
  cooperative window) to report, then the turn ends with that output in
  history.
- Cron silence: `next=` rows look identical whether or not a driver (`serve`, a
  `tick` host, a REPL) is running, so jobs could sit due forever unnoticed.
  Overdue jobs are now named in `list`/`/cron`, and `add` warns at creation when
  no ticker has run inside the liveness horizon.
- Skills: folded (`description: >`) and literal (`|`) frontmatter now parse (were the bare marker) + `gray plugin install` accepts bare `https://github.com/<owner>/<repo>` URLs as git sources — `https://github.com/DietrichGebert/ponytail` installs all six skills, same as `npm:@dietrichgebert/ponytail`
- Project context: `AGENTS.md` / `CLAUDE.md` (cwd up to git root) now auto-attach as `<project_context>` hook context every turn — no more manual `cat`, and `/context` bills the exact block instead of showing `0 tokens`. `~/.gray/AGENTS.md` excluded (never double-billed); 16k chars per-file cap
- Modal backdrop: textarea copy pinned dim (box bg + text through the color map) with a universal regression test — no full-brightness composer surface may survive in any modal backdrop
- Dogfood (headless/pipe): bare `/thinking` and `/model` print status instead of a raw `No such device` error, bare `/resume` and `gray resume` (no TTY) list sessions as text, `/compact` with no model prints one line, exit-hint has no raw ANSI when piped
- Dogfood (plugin check): reference echo sidecar returns valid JSON on `{}` args — `tool/call` + concurrency checks pass
- `gray2` binary target (`cargo build` yields `gray` + `gray2`) + one regression test, zero warnings
- Dogfood (modal backdrop): input/footer text behind modals dimmed through the color map, not just SGR faint (was full-bright on terminals ignoring faint)
- Piped `/thinking` status lists the current model's filtered levels (same provider-driven filter as the modal), not the full catalog
-- `/thinking` levels: qualified models.dev entries (kilo/openrouter `meta/muse-spark-1.3-contributor` WITH `max`) no longer leak `max` into the bare contributor id via the suffix alias (gap-fill; exact provider keys stay authoritative) — the live picker showed `max` once the background models.dev fetch landed
-- Modal backdrop: transcript user cards now dim to near-black like the input box (the preserved full-gray card glowed through behind modals)
- Auto-compact UI (Codex parity): threshold/overflow/manual compaction raises a dedicated `Compacting context` status with its own clock before the summarization call; follow-up status writes can't obscure it, only the matching completion posts `Context compacted · {elapsed}`, and the input box stays mounted (viewport/transcript/textarea untouched)
- Bash-only tools with skills context: `tools-minimal` is `bash` + `shell_output` + `shell_kill` + `sleep` (no `skill` tool). The always-on context-only `skills` plugin appends the fresh `<available_skills>` list each turn and the model reads matches with bash (`cat <location>`); `/skills <name>` still pastes the skill visibly into chat before running it
- Working pill: clock anchors to the turn start (tool `Preparing tool:`/`Working` re-stamps no longer restart it at 0.0s) and the spinner carries no token estimate — exact counts stay in the footer gauge (context), the `Thought for · N tok` line (billed turn output) and `/usage` (session). Removes the chars/4 live estimator that read 2.5M on a 14s turn
- Skills: `/skills [name] [args]` (alias `/skill`) replaces the `/skills:<name>` colon form; bare `/skills` lists all discovered skills (global + project), not just `~/.gray/skills` installs, and no longer prints the text list on top of the TTY manager
- Synthesize tool outputs for orphaned function calls (unbricks sessions after mid-turn cancel)
- Classify upstream 5xx as ServerError; connection-safe errors with 10s timeout
- Detach bash tool with setsid to prevent password-prompt hangs; char-safe log preview (emoji byte-slice panic)
- SQLite session store WAL pragma; persist/restore token usage across resumes
- Legacy daily UTC crons auto-migrated to local wall-clock
- Continued TUI polish (card-box transcript/composer, alternate-screen modals, codex-style diffs, resize/reflow fixes)
- Ponytail cleanups: dropped mermaid renderer, vendored hermes port, rusqlite bundled feature, assorted dead code
- Modal dim fix for overlay backdrop rendering
- 429 backoff floor for rate-limit retries
- Billing-429 treated as terminal (no retry on insufficient credit/quota)
- 413 overflow handled as context overflow path
- Retry-After parsing for ms/date formats with cap
- REPL crash hardening against malformed input/panics
- Guard bypass batch 1+2 fixes
- Config strictness: reject unknown fields
- Popup restore on resize/refocus
- Unknown-tool fail-closed handling
- Clipboard async copy path
- History recall (Up/Down) while a turn is running, matching idle prompt behavior
- `Thought for` line and live status counter are per-turn (count from zero, final at turn end); session context stays in the footer gauge
- Log caps to bound disk/memory growth
- Transcript bound for long sessions
- Executor watchdog for hung tool runs
- Models-cache atomicity via atomic writes
- Markdown rendering fixes
- Cron: stale fire claims (>300s) from a crashed ticker are reclaimed instead of wedging the job forever
- Gateway: terminal adapter failures (revoked token, adapter not compiled) are parked until restart instead of re-entering the reconnect ladder forever
- Release: tarballs build with `--features all-platforms` (real adapters, not stubs); CI tests the all-platforms gateway code and asserts release artifact architecture
- Update: `GRAY_AUTO_UPDATE=1` auto-updates on the stable channel only; update trust model documented in SECURITY.md
- README: 0.x stability line, user-side rollback note, and raw-session persistence disclosure
- Manifests: gray-cron declared once in workspace.dependencies (GRY-003)
- README: default vs feature-gated source-build table; no blanket "ships in the binary" claim (GRY-004)
- Deps: gray-acp is an optional default-off `acp` feature (GRY-001); release builds use `--features all-platforms,acp`
- Deps: workspace Tokio declares explicit features instead of `full` (GRY-002)
- README demo GIF: dropped the 3.5s dead lead-in, stable 10fps, diff palette (2.3MB → 1.4MB, 12.8s → 9.5s)
- Stable update channel: `latest-stable.txt` now published; beta builds embed the beta channel (D1)
- Single-writer publish job: all four platform tarballs land atomically (D4, R2)
- Installer defaults to `~/.local/bin` (`--system` / `GRAY_INSTALL_DIR` for system-wide) (L3)
- Swapped unmaintained `serde_yaml` for `serde_yaml_ng`; `cargo audit` in CI (C2)
- Gateway `--help` names all three platforms (Telegram/Discord/Slack)
- TUI: bottom status line spans the full width; diff overlay extends fully to the right edge

### Known issues

- macOS binaries are not notarized (curl-install unaffected) (D3)
- Destructive-command guard is best-effort, not a sandbox — see README Safety (S4)

- `install.ps1` still installs through WSL by default; a native install
  needs `-Native`. Self-update refuses on native Windows rather than calling
  the WSL installer — close Gray and rerun `install-native.ps1`

### Added

- `GRAY_NO_JOBS=1` drops the managed-job surface: no `action`, `job_id`,
  `background`, `yield_ms` or `wait_ms` in the bash schema, those actions are
  refused with a message that says why, and the 600s-silence stall notice
  stops advertising an await it cannot perform. `timeout` stays — it is the
  anti-hang knob, not a jobs feature.

### Changed

- The default system prompt is 1,645 chars, down from 3,564 (~891 to ~411
  tokens on every turn). Cut: everything a capable model already does
  unprompted (`cat` is text, `rg`/`grep` exist, read the project's AGENTS.md)
  and everything the bash tool's own schema already states every request (the
  job API, "output is text"). Kept: every gray-specific fact (`gray view`,
  `gray find`/`gray grep`) and every discipline clause the benchmark retro
  measured (`your own passing check defines nothing`, `every public entry
  point`, `an error path nothing can reach is unimplemented`, one-shot probes,
  checklist-not-happy-path).

- The per-turn `<available_skills>` block: preamble cut from six sentences
  (~1,000 chars) to one (~400), and the list capped at 12 instead of 40. The
  descriptions and locations are untouched — those are the feature. A 40-skill
  install drops from ~24 KB to ~7 KB per turn.

## [0.1.7] - 2026-09-29

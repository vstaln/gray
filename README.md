<p align="center">
  <img src="assets/banner.webp" width="100%" alt="The word Gray in front of a black hole. The last letter bends with the light around it." />
</p>

<p align="center">
  <b>An AI agent that works on your computer, in a desktop app or in the terminal.</b><br />
  It reads your files, writes code and runs commands until the job is done. You choose the model.
</p>

<p align="center">
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="https://gray.alignment.id">Website</a> &nbsp;·&nbsp;
  <a href="https://gray.alignment.id/hub">Plugins</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a> &nbsp;·&nbsp;
  <a href="https://github.com/vstaln/gray/releases">Releases</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="assets/desktop-light.png" />
  <img src="assets/desktop-dark.png" width="100%" alt="The Gray desktop app. Gray has added a --json flag to a small Python tool and listed the two files it changed. A panel on the right shows the command it ran to check the result." />
</picture>

Open a file from Gray's reply to read it beside the conversation, or look at the command Gray ran to check its work.

## In the terminal

<p align="center">
  <img src="assets/terminal.gif" width="85%" alt="Gray in the terminal. It reads two files, edits them, runs the tool to check the change and reports what it did." />
</p>

| Command | What it does |
| --- | --- |
| `/models` | Switch provider, model or effort. |
| `/sessions` | Reopen a saved conversation. |
| `gray -c` | Continue the most recent session in this directory. |
| `gray -p "summarize this repo"` | Run one prompt and exit. Add `--json` for JSONL. |
| `gray plugin` | Manage plugins for skills, memory and scheduled jobs. |

Type `/` at the start of a new input to see the available commands. Tab inserts the selected one. To mention a slash command as text, put it in backticks.

## Review the changes

The Changes pane shows which lines Gray added or removed. Stage the files you want to keep and commit them without leaving the window.

<img src="assets/desktop-changes.webp" width="100%" alt="The Changes pane beside a finished chat. It shows the lines added to and removed from two Python files, with controls to stage, discard and commit them." />

## Diagrams and equations

Gray can draw a diagram, typeset an equation and lay out a table in the same reply.

<img src="assets/desktop-reply.webp" width="100%" alt="A reply that explains why there are two high tides a day, with a flow diagram, an equation and a table." />

## Chats side by side

Keep one conversation open for reference while you work in another. Each chat can also have its own tab.

<img src="assets/desktop-split.webp" width="100%" alt="Two conversations in separate panes of the same Gray window." />

## Make it yours

The desktop app comes with 12 themes, each in dark and light. You can write your own or import a color theme from VS Code, and you can change the keys. [Everything you can change](docs/customization.md).

<img src="assets/desktop-themes.webp" width="100%" alt="The same chat in six themes: Catppuccin, Everforest, Rosé Pine, Nord, Gruvbox and Tokyo Night." />

The wallpaper can be a picture or a video of your own.

<img src="assets/desktop-home.webp" width="100%" alt="A new chat in the Gray desktop app, with a black hole behind the message box." />

## Plugins

Memory, web search and subagents are plugins, and they come with a normal install. The [plugin page](https://gray.alignment.id/hub) has more, such as chat apps, scheduled jobs and a sandbox. You can also [write your own](docs/plugins.md) in any language.

<img src="assets/desktop-plugins.webp" width="100%" alt="The Plugins page in the desktop app, with a switch beside each installed plugin." />

## Install

### Terminal

On Linux and macOS:

```sh
curl -fsSL https://gray.alignment.id/install.sh | sh
```

On Windows 10 and 11 x64, in PowerShell. [Git for Windows](https://gitforwindows.org) supplies the shell.

```powershell
irm https://gray.alignment.id/install.ps1 | iex
```

Run `gray` in a project folder, then type `/models` to pick a provider and model. Use Claude, an OpenAI-compatible endpoint, or a local model through Ollama.

### Desktop app

| System | Download | Install |
| --- | --- | --- |
| Windows 10 and 11, x64 | [Zip](https://gray.alignment.id/dl/gray-gui-stable-x86_64-windows.zip) | Extract it and run `.\install.ps1` in PowerShell. Needs Git for Windows. |
| macOS 11 or newer | [Apple silicon](https://gray.alignment.id/dl/gray-gui-stable-aarch64-darwin.zip) or [Intel](https://gray.alignment.id/dl/gray-gui-stable-x86_64-darwin.zip) | Unzip it and move `Gray.app` to Applications. macOS blocks it the first time; the steps are below. |
| Linux x86_64, glibc 2.39 or newer | [Archive](https://gray.alignment.id/dl/gray-gui-stable-x86_64-linux.tar.gz) | Use the commands below. |

The Windows and Linux downloads install the terminal version too.

<details>
<summary>Commands for Linux</summary>

This installs the app and the matching `gray` for your user. Ubuntu 24.04 and Debian 13 are new enough.

```sh
curl -fLO https://gray.alignment.id/dl/gray-gui-stable-x86_64-linux.tar.gz
mkdir gray-desktop && tar -xzf gray-gui-stable-x86_64-linux.tar.gz -C gray-desktop
gray-desktop/install.sh
```

`gray update` keeps it current, and `~/.local/lib/gray-gui/install.sh --remove` takes it off.

</details>

<details>
<summary>Opening the app on macOS the first time</summary>

The app is not signed or notarized by Apple, so macOS blocks it. Try to open it, then choose Open Anyway under System Settings > Privacy & Security, or run:

```sh
xattr -dr com.apple.quarantine /Applications/Gray.app
```

`gray update` does not update the macOS app; download the new zip instead. If a link is missing, that release has no macOS app.

</details>

<details>
<summary>Offline, beta, WSL and source installs</summary>

For an offline Windows install, keep `dist/install.ps1`, `dist/install-native.ps1` and the zip together and run:

```powershell
.\dist\install.ps1 -ArchivePath .\gray-stable-x86_64-windows.zip -Sha256 <digest>
```

Beta and WSL installs are in the [Windows guide](docs/windows.md).

To build from source, run `cargo build --release -p gray` in this repo.

</details>

## Benchmarks

Gray is one Rust program, and when it waits for work it uses very little memory.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/memory-dark.svg" />
    <img src="assets/memory-light.svg" width="720" alt="Memory at idle: Gray 3.6 MB, ZeroClaw 43 MB, nanobot 189 MB, Hermes Agent 230 MB, OpenClaw 1,299 MB." />
  </picture>
</p>

<p align="center">
  <i>Memory used by five always-on agents over an idle hour, October 2026, with Gray 0.2.8. <a href="https://github.com/vstaln/gray-benchmarks/tree/main/harness-ram">Method and versions</a>.</i>
</p>

On coding tasks we compare it with Claude Code, using the same model and effort on both sides:

| Test | Model | Gray | Claude Code |
| --- | --- | --- | --- |
| Terminal-Bench 4.1, 20 runs | Opus 5.6, low | 12 solved, $8.17 | 12 solved, $8.64 |
| DeepSWE, 24 runs | GLM-5.3-Flash, high | 13 solved, 226M input tokens | **18 solved**, 319M input tokens |

Claude Code solved more of the DeepSWE tasks, and Gray read 29% fewer tokens. We have since changed Gray's default prompt. On eight other DeepSWE tasks, that took Gray from 16 to 21 solved out of 24, but we have not yet run Claude Code on those. More results and raw data are in [gray-benchmarks](https://github.com/vstaln/gray-benchmarks).

## Safety

Gray runs model-generated shell commands with your user privileges and no built-in sandbox. Use a container or VM for untrusted work. To report a security problem, see [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE), with [third-party notices](THIRD_PARTY_NOTICES.md).

*This project is generated with significant AI assistance.*

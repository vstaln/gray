<div align="center">
  <img alt="Gray logo" src="assets/logo-dark.svg" width="120" height="120" />
  <h1>gray</h1>
  <p>A terminal coding agent. One Rust binary, your choice of model.</p>
  <p><img alt="Gray building HorseTinder in the terminal" src="assets/gray-demo.gif" width="100%" /></p>
  <p><a href="https://gray.alignment.id">Website</a> · <a href="CHANGELOG.md">Changelog</a> · <a href="https://github.com/vstaln/gray/releases">Releases</a></p>
</div>

## Get started

**Linux and macOS**

```sh
curl -fsSL https://gray.alignment.id/install.sh | sh
gray
```

**Native Windows 10/11 x64** (Git for Windows supplies the shell). In PowerShell:

```powershell
irm https://gray.alignment.id/install.ps1 | iex
```

For an offline install, keep `dist/install.ps1`, `dist/install-native.ps1` and the zip together and run `.\dist\install.ps1 -ArchivePath .\gray-stable-x86_64-windows.zip -Sha256 <digest>`. Beta and WSL installs are covered in the [Windows guide](docs/windows.md).

To build from source, run `cargo build --release -p gray` in this repo.

**Desktop app, Linux x86_64** (glibc 2.39 or newer, such as Ubuntu 24.04 or Debian 13). This installs the app and the matching `gray` for your user:

```sh
curl -fLO https://gray.alignment.id/dl/gray-gui-stable-x86_64-linux.tar.gz
mkdir gray-desktop && tar -xzf gray-gui-stable-x86_64-linux.tar.gz -C gray-desktop
gray-desktop/install.sh
```

`gray update` keeps it current, and `~/.local/lib/gray-gui/install.sh --remove` takes it off.

**Desktop app, Windows 10/11 x64.** Download the [Windows desktop zip](https://gray.alignment.id/dl/gray-gui-stable-x86_64-windows.zip) and extract it. In PowerShell, open the extracted folder and run `.\install.ps1`. This installs both the app and the CLI for your user. Open Gray from the Start menu. Git for Windows supplies the shell.

**Desktop app, macOS** (11 or newer). Download [the Apple silicon zip](https://gray.alignment.id/dl/gray-gui-stable-aarch64-darwin.zip) or [the Intel zip](https://gray.alignment.id/dl/gray-gui-stable-x86_64-darwin.zip), unzip it and move `Gray.app` to Applications. The app is not signed or notarized by Apple, so macOS blocks it the first time. Try to open it, then choose Open Anyway under System Settings > Privacy & Security, or run `xattr -dr com.apple.quarantine /Applications/Gray.app`. `gray update` does not update it; download the new zip instead. If a link is missing, that release has no macOS app.

In Gray, type `/models` to pick a provider and model. Use Claude, an OpenAI-compatible endpoint, or a local model through Ollama.

## Everyday commands

| Command | What it does |
| --- | --- |
| `/models` | Switch provider, model, or effort. |
| `/sessions` | Reopen a saved conversation. |
| `gray -c` | Continue the most recent session in this directory. |
| `gray -p "summarize this repo"` | Run one prompt and exit. Add `--json` for JSONL. |
| `gray plugin` | Manage plugins for skills, memory, and scheduled jobs. |

Type `/` at the start of a new input to see available commands. Tab inserts the selected completion. To mention a slash command as text, put it in backticks.

## Benchmarks

Gray keeps its core harness minimal: a single Rust binary, a one-line default prompt, and a single `bash` tool in bare mode. That avoids first-request prompt bloat and unnecessary tool overhead while staying competitive with heavier harnesses on some coding and desktop tasks.

| Benchmark | Model & effort | Gray | Baseline / peers | Notes |
| --- | --- | --- | --- | --- |
| **Terminal-Bench 4.1** (matched coding tasks, excl. infra errors) | Opus 5.6 (low) | **12/20** (11/19 excl. safety refusal, **$8.17**) | Claude Code **12/20** (12/19, **$8.64**) | Tied overall at lower normalized cost; **7.82x–8.18x** speedup on `kv-live-surgery` vs Claude Code's 5.71x. |
| **Terminal-Bench 4.1** (matched coding tasks) | Sonnet 5.6 (medium) | **2/5** (`gray-vs-cc`), **1/3** (`normal-gray`) | Claude Code **1/5**, **0/3** | Solved `photonic-waveguide-routing` in **10.7m–24.3m** ($1.02) where Claude Code timed out at 150m; passed `music-harmony` in **1.1m / 3 tool calls / $0.14**. |
| **DeepSWE** (8 shared tasks × 3 reps) | GLM-5.3-Flash (high) | **13/24** (**225.9M** input tokens) | Claude Code **18/24** (**319.3M** input tokens) | December 27, before the current default prompt. On 8 other tasks that prompt took Gray from **16/24** to **21/24** with 9% fewer input tokens; Claude Code did not run on those. |
| **Desktop Computer Use** (3 GTK GUI tasks on X11) | Sonnet 5.5 1M (high) | **10.1s** total (**4.9s / 2.6s / 2.7s**) | Claude Code (scrot/xdotool) **58.0s** total (**18.6s / 17.2s / 22.2s**) | **5.7x faster** end-to-end by reading native accessibility trees via the Desktop plugin instead of screenshot-and-click loops. |

Why this matters in practice:

- **Lower prompt and cache overhead:** A short system prompt and minimal default tool surface keep context tight, reduce per-turn token spend, and preserve prompt cache hits.
- **Native speed when extending:** Plugins like Desktop, Recall, Subagents, and Voice run as local binaries instead of stuffing hundreds of MCP schemas into every request.
- **Model freedom:** Run the same lightweight harness across Claude, OpenAI/Codex, Gemini/Antigravity, Devin, OpenRouter, or local models via Ollama without rewriting your workflow.

[Plugins](docs/plugins.md) · [Themes and keybindings](docs/customization.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md)

**Safety:** Gray runs model-generated shell commands with your user privileges and no built-in sandbox. Use a container or VM for untrusted work.

[MIT license](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

*This project is generated with significant AI assistance.*

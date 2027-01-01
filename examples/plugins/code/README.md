# Code

Lets an agent ask the language servers you already have, the same ones an editor
uses. It gets every use of a function instead of every line that has the same word
in it.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/code/gray-code
```

It needs Python 3, and a language server for each language you want:

| Language | Server | How to get it |
|---|---|---|
| Rust | `rust-analyzer` | `rustup component add rust-analyzer` |
| Python | `pyright`, `basedpyright` or `pylsp` | `npm install -g pyright` |
| TypeScript, JavaScript | `typescript-language-server` | `npm install -g typescript-language-server typescript` |
| Go | `gopls` | `go install golang.org/x/tools/gopls@latest` |
| C, C++ | `clangd` | [clangd.llvm.org](https://clangd.llvm.org/installation) |

It never installs one itself. When one is missing, the agent is told how you can get it.

## What the agent gets

| Tool | What it answers |
|---|---|
| `code_uses` | Every place a name is used. |
| `code_definition` | Where a name is defined, with its type and documentation, also inside libraries. |
| `code_symbols` | Functions and types of the project, by part of their name. |
| `code_errors` | Errors and warnings in some files, or in the ones git shows as changed. |

The first question about a project waits for the server to read it. That can take
longer than Gray lets a tool run, and then the agent is told to ask again. The
server keeps running and is stopped after ten minutes without a question.

## Good to know

- **Servers can run code of the project.** `rust-analyzer` runs build scripts and
  macros, as `cargo check` does. Don't use this on a project you would not build.
- **They take memory,** in large projects gigabytes. At most four run at a time in a chat.
- It only reads. Renaming and editing stay with the agent's own tools.
- Python finds the packages of a virtual environment only when the project's
  settings or the shell you started Gray from point to it.

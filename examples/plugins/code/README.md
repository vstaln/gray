# Code

Lets Gray ask the language servers you already have: where a name is used, where
it is defined, and what an edit broke, without a full build.

![A chat that finds every use of a function](assets/chat.png)

```sh
cargo build --release
gray plugin install ./plugin.sh
```

| For | It uses |
| --- | --- |
| Rust | `rust-analyzer` |
| Python | `basedpyright`, `pyright` or `pylsp` |
| TypeScript, JavaScript | `typescript-language-server` |
| Go | `gopls` |
| C, C++ | `clangd` |

It never installs a server. When one is missing, the agent is told how you can get
it. A server starts with the first question, which can take a moment on a big
project, and stops after ten idle minutes.

`rust-analyzer` runs a project's build scripts and macros, as `cargo check` does.
Don't use it on a project you would not build.

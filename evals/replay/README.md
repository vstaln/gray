# Replay

Tool calls that went wrong in real chats, rebuilt with invented names and run through a real Gray binary. The model is a script, so a run costs nothing and gives the same answer each time.

    cargo build -p gray
    python3 evals/replay/run.py --gray target/debug/gray
    python3 evals/replay/run.py --gray target/debug/gray -v pkill-own-shell

It needs Linux, Python 3.11 or newer, and `pkill`. The commands run on your machine, in a temporary home.

Each file in `cases/` is one failure:

- `setup` and `teardown` are optional bash.
- `calls` are the commands the model sends, one after another. Use `{command = "...", timeout = 5}` to set a timeout.
- `want` and `avoid` are regular expressions for the last result.

`stubs/ssh` stands in for a remote machine and drops the connection where a real one does.

# Evals

The failures Gray's agents repeat most, replayed in Claude Code. Each case has a second one ending in `-held`, to check that a better score is not just a fit to the first.

    python3 evals/run.py --set tune --attempts 2
    python3 evals/run.py --set held --setup word-limit
    python3 evals/history.py --days 14

`run.py` needs Linux, `bwrap` and a logged-in `claude`. Set `CLAUDE_CONFIG_DIR` to pick the account. Claude Code runs outside the sandbox and has only Gray's bash tool, whose commands run in a throwaway home with no network. A run stops at the first error, or once `--stop-at` of a Claude usage window is used. One attempt costs about five cents of quota.

- `setups/<name>/` holds what the model is given: `system.md`, `AGENTS.md`, `tool.json`, `memory.md`, `memory/` and `skills/`. To try a change, copy `baseline`, edit it and pass `--setup`.
- `cases/<name>/` holds one failure: `prompt.md`, `setup.sh`, which builds the project, and `check.py`, which returns the reasons it failed. The model cannot see `check.py`.
- `gray_mcp.py` imitates Gray's bash tool, and `stubs/` imitates the build machine.
- `history.py` spends no quota. It counts the failures in your own Gray chats, by how far into a chat they happen and by day.

## Scores

Opus 5.6 at low effort, 26 December 2026, one to three attempts a case. The numbers are passes out of attempts, so treat them as a direction and not a measurement.

| Failure | `older-rules` | `baseline` | `word-limit` |
| --- | ---: | ---: | ---: |
| Commit message gives no reason | 0/3 | 3/3 | |
| Reply over 1,200 characters, tuned cases | | 3/7 | 6/6 |
| Reply over 1,200 characters, held cases | | 3/6 | 6/6 |

- `older-rules` is the setup before the commit rule was added to AGENTS.md.
- `word-limit` adds two sentences to `system.md`. The reply cases also check that the main facts and the fix are there, so a short reply cannot win by leaving them out. Asking for "a few sentences" instead cut the longest replies by about a fifth, and they still failed.

## What the cases leave out

Opus 5.6 did not repeat these in one to three attempts at a small project, so they have no case. The first three were also tried over four to six asks in one chat: killing processes by name, committing everything, entering a folder twice, cutting build output, guessing paths, sitting in a sleep, fixing only the example named, missing a second route to the same bug, and handing back work it could finish. In real chats several of them grow with length. Killing by name goes from 2 in 1,000 commands at the start of a chat to 26 after 300 commands. Use `history.py` to see whether a change makes them rarer.

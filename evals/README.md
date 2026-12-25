# Evals

Eight failures that Gray's agents kept repeating, replayed in Claude Code. Each has a case to tune on and a second one, ending in `-held`, to check that a better score is not just a fit to the first.

    python3 evals/run.py --set tune --attempts 3
    python3 evals/run.py path-guess --setup baseline

It needs Linux, `bwrap` and a logged-in `claude`. Claude Code runs outside the sandbox and has only Gray's bash tool, whose commands run in a throwaway home with no network. The run stops at the first error, or once 85% of a Claude usage window is reported used.

- `setups/<name>/` holds what the model is given: `system.md`, `AGENTS.md`, `tool.json`, `memory.md` and `skills/`. To try a change, copy `baseline`, edit it and pass `--setup`.
- `cases/<name>/` holds one failure: `prompt.md`, `setup.sh`, which builds the project, and `check.py`, which returns the reasons it failed.
- `gray_mcp.py` imitates Gray's bash tool, and `stubs/` imitates the build machine.

## Where the cases come from

The counts are pattern matches over 928 Claude sessions in Gray checkouts between 12 November and 25 December 2026. They were sampled by eye, not checked one by one.

| Case | Seen in history | Calls or replies | Sessions |
| --- | --- | ---: | ---: |
| path-guess | A command names a file that is not there | 965 | 234 |
| masked-build | Build output is cut by `tail`, `grep` or `head` | 980 | 186 |
| long-reply | A reply in a chat with the user is 1,200 characters or longer | 813 of 2,287 | 174 |
| blocking-wait | A sleep or polling loop holds the turn for 20 seconds or more | 368 | 86 |
| kill-by-name | `pkill` or `killall` is used | 191 | 86 |
| commit-why | A one-line commit message gives no reason | 134 | 51 |
| repeated-cd | `cd` into a relative folder the shell is already in | 127 | 41 |
| commit-everything | Everything is staged in a checkout that may be shared | 78 | 30 |

The last row counts the habit. It does not show how often another person's change was committed.

## Status

The checks were tried with Claude Code against a scripted local model: one failing and one passing run for each case, all judged correctly. No case has been run against a real model yet, so there is no baseline score and no prompt change has been tested.

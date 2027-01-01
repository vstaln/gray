# Watch

Say "watch PR 12 and fix what fails" or "tell me when this desk gets cheaper" in
any chat. The chat is woken when there is news. Looking costs no tokens.

![A chat that watches a pull request](assets/chat.png)

```sh
cargo build --release
gray plugin install ./plugin.sh
```

It needs the `gateway` plugin running (`gray gateway status`), which does the
looking. Pull requests also need [GitHub's `gh`](https://cli.github.com), signed
in. Gray does not run scheduled work on Windows itself yet.

- **Pull requests** are looked at every five minutes. News is a check that fails,
  all checks passed, a review or a comment, a conflict, and the merge or close
  that also ends the watch.
- **Pages and feeds** are looked at every half hour. A feed gives each new entry,
  a page the lines that went and came. Name words to stay near, such as "the
  lines around Price", because busy pages change all the time.

Say what you want done with the news. Without that, Gray tells you and changes
nothing. Open the plugin in Settings, Plugins to see and stop what is watched.

## What it leaves out

- **Comments by people and bots who can't write to the repository.** Their text
  would reach an agent that can run commands. You get a count. Ask to include
  everyone to change that for one pull request.
- **Your own comments,** because Gray posts under your name too.
- **More than 20 wakes a day** for a pull request, or 6 for a page. The rest waits
  until tomorrow.
- **What a page's scripts add,** and anything behind a sign-in. You are told at
  once when that leaves nothing to watch.

If a site refuses three looks in a row, or does not answer for a day, the chat is
told once.

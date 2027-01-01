# Watch

Say "watch my pull request" in any chat. The chat is woken when the pull request
needs it, and nothing runs in between: the looks cost no tokens.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/watch/gray-watch
```

It needs Python 3, [GitHub's `gh`](https://cli.github.com) signed in, and the
`gateway` plugin running (`gray gateway status`), which does the looking every
five minutes. Gray does not run scheduled work on Windows itself yet.

## What wakes the chat

- a check fails, or all checks pass
- someone reviews it or comments on it
- it stops merging cleanly
- it is merged or closed, which also ends the watch

Say what you want done with the news, such as "watch PR 12 and fix what fails".
Without that, Gray tells you what happened and changes nothing.

With the app closed, news for a chat waits until you open that chat. It all
arrives then, in one message.

## What it leaves out

- **Comments by people and bots who can't write to the repository.** Anyone can
  comment on a public pull request, and their text would reach an agent that can
  run commands. You get a count with the next news. Ask to include everyone to
  change that for one pull request.
- **Your own comments,** because Gray posts under your name too.
- **More than 20 wakes a day** for one pull request. The rest waits until tomorrow.

## When something is wrong

The **Watching** page in the sidebar shows every watched pull request, when it
was last looked at, and a button to stop. If GitHub refuses three looks in a
row, the chat is told once. Being offline is not reported.

Each watch is a folder in `~/.gray/watch`. `gray plugin remove watch` leaves
them, and a watch whose plugin is gone says so once.

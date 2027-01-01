# Watch

Say "watch my pull request" in any chat, or "tell me when this price drops". The
chat is woken when there is news, and nothing runs in between: the looks cost no
tokens.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/watch/gray-watch
```

It needs Python 3 and the `gateway` plugin running (`gray gateway status`), which
does the looking. Pull requests also need [GitHub's `gh`](https://cli.github.com),
signed in. Gray does not run scheduled work on Windows itself yet.

## Pull requests

Looked at every five minutes. The chat is woken when:

- a check fails, or all checks pass
- someone reviews it or comments on it
- it stops merging cleanly
- it is merged or closed, which also ends the watch

Say what you want done with the news, such as "watch PR 12 and fix what fails".
Without that, Gray tells you what happened and changes nothing.

## Pages and feeds

Looked at every half hour, or as often as you say, down to five minutes. An RSS or
Atom feed gives news for each new entry. A web page gives news when its text
changes, with the lines that went and the lines that came.

Busy pages change all the time. Name the words to stay near, such as "watch the
lines around Price", and the rest of the page is left alone.

Pages are read without a browser and without your sign-ins, so text that a page's
scripts add later is missed. You are told when you set the watch if that leaves
nothing to see.

## With the app closed

With the app closed, news for a chat waits until you open that chat. It all
arrives then, in one message.

## What it leaves out

- **Comments by people and bots who can't write to the repository.** Anyone can
  comment on a public pull request, and their text would reach an agent that can
  run commands. You get a count with the next news. Ask to include everyone to
  change that for one pull request.
- **Your own comments,** because Gray posts under your name too.
- **More than 20 wakes a day** for one pull request, or 6 for one page. The rest waits until tomorrow.

## When something is wrong

The **Watching** page in the sidebar shows everything that is watched,
when it was last looked at, and a button to stop. If a site refuses three looks in
a row, or does not answer for a day, the chat is told once.

Each watch is a folder in `~/.gray/watch`. `gray plugin remove watch` leaves
them, and a watch whose plugin is gone says so once.

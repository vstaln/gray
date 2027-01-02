# Settle

Puts finished chats aside in the desktop app. Point at a chat and press the tick,
and it moves to a folded Settled row under the list. The box on that row archives
them all, after asking, and can be undone. A settled chat that gets a new message
comes back by itself.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/settle/gray-settle
```

`gray plugin remove settle` takes it away again, and your chats return to the list.

It needs Python 3.10 or newer, on Linux or macOS.

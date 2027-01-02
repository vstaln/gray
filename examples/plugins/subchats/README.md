# Subchat tree

Shows a chat's subagents under it in the desktop app's list while the chat is
open: the ones at work first, then the newest, five at most. A failed one is
orange. Click one to read it beside the chat.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/subchats/gray-subchats
```

`gray plugin remove subchats` takes it away again.

It needs Python 3.10 or newer and the Subagents plugin.

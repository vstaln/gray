# Usage

A tab in the desktop app's side panel: how much of each plan is left and when it
resets, how much room the open chat has, and the memory and disk of the computer.
It looks like the limits in Settings > Accounts.

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/usage/gray-usage
```

Then press Ctrl+K and type `usage`, or open the side panel and pick the tab.
`gray plugin remove usage` takes it away again.

It needs Python 3 and sends nothing anywhere. Plan limits are the ones Gray last
heard from the provider (`~/.gray/usage-cache.json`), so a plan shows once it has
been used. Memory shows on Linux only.

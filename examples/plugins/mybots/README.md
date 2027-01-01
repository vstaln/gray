# My bots

A page in the desktop app where your bots have a name, a job and a look. Each
one is a small brutalist monument: heavy blocks of colored concrete, in real 3D,
with one bright part and no face. Change it by hand, or say what you want and
let the AI build it.

![The page with seven bots, each with its own shape](screenshot.png)

It is off until you install it, from a copy of this repository:

```sh
gray plugin install examples/plugins/mybots/gray-mybots
```

Then open **My bots** in the sidebar. `gray plugin remove mybots` takes the page
away and leaves your bots on disk.

**What works now** is the roster and the looks. The bots do not run by
themselves yet: a bot here has no chat, memory or schedule of its own. This is
also not the Bots page of the `mcp` plugin, which connects assistants such as
Hermes and OpenClaw.

## Changing a look

- **By hand:** 12 forms, 8 marks, 8 tops, 6 feet, 6 rooms and any color. Each
  choice is shown on your own bot. Shuffle picks for you and Undo goes back.
- **By asking, on the page:** type "a lighthouse" and press Ask AI. It runs one
  request with the model and account Gray already uses, so it counts as normal
  use. It can build shapes that are not in the lists.
- **By asking, in any chat:** "make Scout blue and put a crane on it". The agent
  has `kit bot_list`, `bot_guide`, `bot_make` and `bot_change`, and the open page
  follows within a few seconds.

A new bot with a job gets a shape that fits it: a slot for mail, a crane for
building, an eye for keeping watch. It is never the shape of another bot while
there are shapes left.

Drag the large bot to turn it. It turns once when something changes and then
stands still, so a page that is left open costs next to nothing.

What the AI builds is a list of solids: blocks, wedges, discs, drums and balls,
which can also cut holes in each other. The plugin checks each one and never
runs anything the answer contains.

## Beside a chat

Open the side panel of a chat and choose **Bot**. One of your bots stands there and
does what the chat does:

| The chat | The bot |
|---|---|
| thinks | turns a notch at a time |
| reads or searches | looks left and right |
| writes or runs something | stamps |
| has a step that fails | rocks hard, and its bright part turns red |
| waits for your answer | faces you and knocks |
| is done | turns all the way round |
| is quiet for ten minutes | stands in the dark |

![A chat with a bot beside it, and four things it does](beside.png)

Click it and it rocks. The arrows choose another bot. With reduced motion on, only
the light and the words change.

It reads the chat's own file, like the app does for a chat that is open in another
window. It costs no tokens and can't slow a turn down. It shows what kind of step is
running, not what is in the chat. A command that waits for your approval still
shows as running.

## Where it is kept

One folder for each bot, in `~/.gray/mybots/<id>/bot.json`:

```json
{"version": 1, "id": "scout", "name": "Scout", "job": "Watches prices",
 "created_at": "...",
 "look": {"form": "disc", "mark": "eye", "top": "none", "foot": "block",
          "room": "plaster", "color": "#c2492e"}}
```

Keys the plugin does not know are kept. Remove moves the folder to
`~/.gray/mybots/.removed`, so a bot can be brought back by moving it out again.

It needs Python 3 and nothing else. The text boxes take typing only: the app
keeps Ctrl shortcuts such as paste for itself.

The shapes and their code were made for Gray. Ideas came from looking at
[Yugoslav monuments](https://www.themarginalian.org/2011/07/05/spomenik-jan-kempenaers/)
and [Liliana Ovalle's cast sculptures](https://www.dezeen.com/2016/12/18/liliana-ovalles-mini-concrete-sculptures-brutalist-buildings/).

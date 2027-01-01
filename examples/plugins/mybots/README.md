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

This is not the Bots page of the `mcp` plugin, which connects assistants such as
Hermes and OpenClaw.

## Putting a bot to work

![A bot's chat with two answers it left while Gray was closed](chat.png)

- **Its own chat:** press Open chat. A bot has one chat for good, under its name
  in the list of chats, and it knows its job there.
- **By itself:** click "Works only when you ask" and type when: `every 1h`,
  `daily 9am`, `weekdays 9:00`. Its answers wait in its chat. Empty the line to
  stop it. Every run uses your model, as a message from you would.
- **Up to 24 times a day:** click the line under it and type another number. The
  last answer of the day says that the bot stops, and it starts again at midnight.
- **By asking, in any chat:** "make a bot that checks my disk every morning".

A bot works in your home folder, with the same permissions as any other chat.
Working by itself needs the `gateway` plugin, running: `gray gateway install`.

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

## Where it is kept

One folder for each bot, in `~/.gray/mybots/<id>/bot.json`:

```json
{"version": 1, "id": "scout", "name": "Scout", "job": "Watches prices",
 "created_at": "...",
 "look": {"form": "disc", "mark": "eye", "top": "none", "foot": "block",
          "room": "plaster", "color": "#c2492e"},
 "when": "every 1h", "session": "<its chat>", "wake": "<its job in gray cron>"}
```

Keys the plugin does not know are kept. Remove moves the folder to
`~/.gray/mybots/.removed`, so a bot can be brought back by moving it out again. It stops
working, and its chat stays as an ordinary one.

It needs Python 3 and nothing else. The text boxes take typing only: the app
keeps Ctrl shortcuts such as paste for itself.

The shapes and their code were made for Gray. Ideas came from looking at
[Yugoslav monuments](https://www.themarginalian.org/2011/07/05/spomenik-jan-kempenaers/)
and [Liliana Ovalle's cast sculptures](https://www.dezeen.com/2016/12/18/liliana-ovalles-mini-concrete-sculptures-brutalist-buildings/).

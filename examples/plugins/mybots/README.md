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

Concrete is one of two styles. The other is thread: taut colored thread on hoops and
bars of brass, like old mathematical models. Give it to one bot or to all of them
under Style. Nothing is lost when you change back.

![The same bots in thread](thread.png)

## Changing a look

- **By hand:** 12 forms, 8 marks, 8 tops, 6 feet, 8 rooms and any color. Each
  choice is shown on your own bot. Shuffle picks for you and Undo goes back.
- **In thread:** the same 12 forms, 4 weaves, 3 stands, 8 rooms and two colors of thread.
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

The large bot is rough concrete: sand, flecks, stains, seams between two pours and
the holes that held the mould. The shadows it throws on itself and on the ground
move as you turn it. In dark mode it is night. An app from before live pages could
show pictures draws it smooth.

What the AI builds is a list of solids: blocks, wedges, discs, drums and balls,
which can also cut holes in each other. The plugin checks each one and never
runs anything the answer contains.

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
[Yugoslav monuments](https://www.themarginalian.org/2011/07/05/spomenik-jan-kempenaers/),
[Liliana Ovalle's cast sculptures](https://www.dezeen.com/2016/12/18/liliana-ovalles-mini-concrete-sculptures-brutalist-buildings/)
and the Science Museum's [string models](https://collection.sciencemuseumgroup.org.uk/objects/co59720/hyperbolic-paraboloid-string-surface-model).

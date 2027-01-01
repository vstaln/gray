# My bots

A page in the desktop app where your bots have a name, a job and a face. Change
a face by hand, or say what you want and let the AI draw it.

![The page with five bots, the first one a toaster](screenshot.png)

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
- **By asking, in any chat:** "make a bot that checks my disk every morning".

A bot works in your home folder, with the same permissions as any other chat.
Working by itself needs the `gateway` plugin, running: `gray gateway install`.

## Changing a look

- **By hand:** 12 bodies, 8 pairs of eyes, 8 mouths, 11 hats, 8 patterns, 8
  backdrops and any color. Each choice is shown on your own bot. Shuffle picks
  for you and Undo goes back.
- **By asking, on the page:** type "a grumpy toaster" and press Ask AI. It runs
  one request with the model and account Gray already uses, so it counts as
  normal use. It can draw bodies and details that are not in the lists.
- **By asking, in any chat:** "make Scout purple and give it a crown". The agent
  has `kit bot_list`, `bot_guide`, `bot_make` and `bot_change`, and the open page
  follows at once.

What the AI draws is a list of simple shapes. The plugin checks each one and
never runs anything the answer contains.

## Where it is kept

One folder for each bot, in `~/.gray/mybots/<id>/bot.json`:

```json
{"version": 1, "id": "scout", "name": "Scout", "job": "Reads the news", "made": "...",
 "look": {"body": "cat", "color": "#3da9ff", "eyes": "pills", "mouth": "smile",
          "hat": "antenna", "pattern": "belly", "backdrop": "stars"},
 "when": "every 1h", "session": "<its chat>", "wake": "<its job in gray cron>"}
```

Keys the plugin does not know are kept. Remove moves the folder to
`~/.gray/mybots/.removed`, so a bot can be brought back by moving it out again. It stops
working, and its chat stays as an ordinary one.

It needs Python 3 and nothing else. The text boxes take typing only: the app
keeps Ctrl shortcuts such as paste for itself.

The characters and their code were drawn for Gray. Ideas came from looking at
[Hermes Bot Mode](https://github.com/NousResearch/Hermes-Bot-Mode),
[Open Bot Avatar](https://github.com/DominikScholz/open-bot-avatar),
[Aora Bot](https://github.com/sam70361/aora-bot),
[BoopFace](https://github.com/CX-ArtLab/BoopFace) and
[Bloub](https://github.com/jeremy-prt/bloub).

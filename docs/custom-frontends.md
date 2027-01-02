# Custom Frontends

Gray lets you build and run completely custom web interfaces — React apps, Vite dev servers, dashboards, or Three.js and WebGPU 3D worlds — on top of your live Gray daemon. Your custom frontend shares the exact same running agents and sessions as the native desktop app and terminal, so you can keep `gray-gui` and your custom UI open side by side.

> **Only use code you trust.** A custom frontend talks directly to your local Gray daemon with your permissions. It can read chats, inspect files, approve actions, and run prompts or commands through Gray.

## Quick Start

Start the local HTTP and WebSocket bridge with `gray serve web`:

```sh
# Open the built-in starter custom frontend in a standalone app window
gray serve web --open

# Serve a built static frontend folder containing index.html
gray serve web ./my-frontend/dist --open

# Connect to a live Vite or framework dev server
gray serve web http://localhost:5173 --open
```

You can also configure and launch a custom frontend directly inside `gray-gui`:

1. Open **Settings -> General -> Custom frontend** or run **Use custom frontend…** from the command palette.
2. Paste a local folder path containing `index.html` or a dev server URL such as `http://localhost:5173` (or leave it empty for the built-in starter).
3. Choose **Trust and open**. Your choice is saved in `~/.gray/gui/settings.json` under `"custom_frontend"` and can be opened in a standalone window or inside Gray's browser pane.

## Connecting From Your Frontend

`gray serve web` serves a zero-dependency ES module client at `/gray/client.js` and TypeScript declarations at `/gray/client.d.ts`.

When opened with the tokenized launch URL printed by `gray serve web` (or launched from `gray-gui`), `connectGray()` automatically reads the WebSocket URL and token from the URL, persists them to `sessionStorage` so reloads and Vite HMR keep working, and strips the token from the address bar.

```js
import { connectGray } from "http://127.0.0.1:4729/gray/client.js";

const gray = await connectGray();

const { sessions, open, asking } = await gray.sessions();
const { entries: subagents } = await gray.subagents();

const chat = gray.attach({
  cwd: gray.greeting.home,
  session: sessions[0]?.id ?? null,
});

chat.on("snapshot", (row) => console.log("history", row.items));
chat.on("text", ({ delta }) => console.log(delta));
chat.on("tool_call", ({ name, args }) => console.log("tool", name, args));
chat.on("ask", ({ ask_id, questions }) => console.log("approval needed", ask_id, questions));
chat.on("turn_end", (row) => console.log("done", row));

await chat.ready;
await chat.prompt("Summarize the recent commits in this repo");
```

When serving a folder directly with `gray serve web ./dist`, you can import from the relative path `"/gray/client.js"`.

## Endpoints

| Endpoint | Purpose |
| --- | --- |
| `GET /ws` | Full bidirectional JSONL-over-WebSocket bridge to `gray serve` |
| `POST /gray/rpc` | One-shot authenticated HTTP JSON call for non-streaming ops (`sessions`, `files`, `read`, `diff`, `subagents`, `folders`, `query`, `rename`, `fork`, `export`) |
| `GET /gray/file?cwd=...&path=...` | Authenticated workspace and attachment file serving (images, assets, text) |
| `GET /gray/client.js` | Built-in ES module SDK |
| `GET /gray/client.d.ts` | TypeScript declarations for the SDK |
| `GET /gray/health` | Unauthenticated liveness check (`ok`, `version`, `mode`) |

## Authentication and Network Access

By default, `gray serve web` binds to `127.0.0.1` (port `4729`, or an ephemeral port if busy), generates a random 256-bit bearer token per launch, and restricts browser `Origin` headers to loopback origins plus the configured dev server origin.

Clients authenticate with any of:

- Query parameter: `ws://127.0.0.1:4729/ws?token=<token>`
- Header: `Authorization: Bearer <token>`
- WebSocket subprotocol: `Sec-WebSocket-Protocol: gray-token.<token>`

To access the bridge over Tailscale or a trusted LAN, pass `--host`, `--token`, and `--allow-origin` as needed:

```sh
gray serve web ./dist --host 0.0.0.0 --port 4729 --allow-origin https://my-dev-box.ts.net
```

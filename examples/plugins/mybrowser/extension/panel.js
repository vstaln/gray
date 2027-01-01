const main = document.querySelector("main");
const foot = document.querySelector("footer");

function put(tag, text, to = main) {
  const e = document.createElement(tag);
  e.textContent = text;
  to.append(e);
  return e;
}

function button(label, press, to = foot) {
  const b = put("button", label, to);
  b.onclick = press;
  return b;
}

async function draw(ask) {
  const now = await chrome.runtime.sendMessage(ask);
  main.replaceChildren();
  foot.replaceChildren();
  put("h1", now.stopped ? "Gray is stopped" : !now.connected ? "Gray is not connected"
    : now.chats.length ? "Gray is working here" : "Gray is ready");
  if (!now.connected) put("p", "In Gray, open Plugins, Your browser, and press Set it up. Then open this again.");
  for (const chat of now.chats) put("p", `${chat.name}: ${chat.sites.map((s) => s.replace("https://", "")).join(", ")}`);
  if (now.always.length) put("h2", "Always allowed");
  for (const site of now.always) {
    const row = put("div", "");
    row.className = "row";
    put("span", site.replace("https://", ""), row);
    button("Remove", () => draw({forget: site}), row);
  }
  if (now.stopped) button("Let Gray work again", () => draw({again: true})).className = "main";
  else if (now.chats.length) {
    button("Stop Gray", async () => {
      await chrome.runtime.sendMessage({stop: true});
      draw({panel: true});
    }).className = "main";
  }
}

draw({panel: true});

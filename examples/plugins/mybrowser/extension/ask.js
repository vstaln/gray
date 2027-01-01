const n = Number(location.hash.slice(1));
const $ = (q) => document.querySelector(q);
const clean = (site) => site.replace(/^https:\/\//, "");
const answer = (said) => chrome.runtime.sendMessage({answer: n, said});

function button(label, main, press) {
  const b = document.createElement("button");
  b.textContent = label;
  b.disabled = true;
  if (main) b.className = "main";
  b.onclick = (e) => e.isTrusted && press();
  setTimeout(() => (b.disabled = false), 500);
  $("footer").append(b);
}

(async () => {
  const w = await chrome.runtime.sendMessage({window: n});
  if (!w?.kind) return window.close();
  const say = (title, text, small = "") => {
    $("h1").textContent = title;
    $("p").textContent = text;
    $("small").textContent = small;
  };
  if (w.kind === "site") {
    say(`Let Gray use ${clean(w.site)}?`, `It can read the site and press things there, signed in as you. Chat: ${w.name}`,
      `Opening ${w.address.slice(0, 300)}`);
    const go = async (said) => (await chrome.permissions.request({origins: w.origins})) && answer(said);
    if (w.known) button("Allow in this chat", true, () => go("always"));
    else {
      button("Allow in this chat", true, () => go("chat"));
      button("Always allow this site", false, () => go("always"));
    }
    button("Don't allow", false, () => answer("no"));
  }
  if (w.kind === "press") {
    say(`Press "${w.label}"?`, `On ${w.place}. Chat: ${w.name}`, w.text ? `What is filled in: ${w.text}` : "");
    button("Press it", true, () => answer("yes"));
    button("Don't", false, () => answer("no"));
  }
  if (w.kind === "turn") {
    say(`Your turn${w.place ? ` on ${w.place}` : ""}`, w.why, "Gray can't see the page until you are done.");
    button("Carry on", true, () => answer("done"));
    button("Show the tab", false, async () => {
      const tab = await chrome.tabs.update(w.tab, {active: true});
      chrome.windows.update(tab.windowId, {focused: true});
    });
    button("Stop Gray", false, () => chrome.runtime.sendMessage({stop: true}));
  }
})();

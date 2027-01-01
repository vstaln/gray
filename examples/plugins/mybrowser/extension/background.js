const HOST = "id.alignment.gray.browser";
const TURN_MS = 10 * 60_000;
const ASK_MS = 4 * 60_000;
const SETTLE_MS = 600;
const LOAD_MS = 20_000;

const chats = new Map();
const jobs = new Map();
const windows = new Map();
let port = null;
let stopped = false;
let nextWindow = 1;
let queue = Promise.resolve();

class No extends Error {}
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const ready = chrome.storage.session.get("stopped").then((kept) => (stopped = !!kept.stopped));

function connect() {
  if (port) return;
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener(heard);
  port.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    port = null;
    for (const chat of [...chats.keys()]) leave(chat);
  });
  const brands = navigator.userAgentData?.brands.map((b) => b.brand) ?? [];
  const browser = brands.find((b) => !/not.?a.?brand|^chromium$/i.test(b)) ?? "Chromium";
  port.postMessage({hello: browser, version: chrome.runtime.getManifest().version});
}

chrome.alarms.create("connect", {periodInMinutes: 0.5});
chrome.alarms.onAlarm.addListener(connect);
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
connect();

async function heard(said) {
  if (said.gone) return leave(said.gone);
  if (said.cancel) return jobs.get(said.cancel)?.abort();
  const job = new AbortController();
  jobs.set(said.id, job);
  let answer;
  try {
    await ready;
    const chat = chats.get(said.chat) ??
      {id: said.chat, tabs: [], sites: new Set(), refused: new Set(), tab: null, known: false};
    chats.set(said.chat, chat);
    chat.name = said.name || "A chat";
    chat.signal = job.signal;
    if (!VERBS[said.verb]) throw new No(`There is no ${said.verb}.`);
    check(chat);
    answer = {text: await VERBS[said.verb](chat, said.args ?? {})};
  } catch (why) {
    answer = {error: why instanceof No ? why.message : `The browser refused: ${why.message}`};
  }
  jobs.delete(said.id);
  port?.postMessage({id: said.id, ...answer});
}

function check(chat) {
  if (stopped) {
    throw new No("The person stopped Gray in this browser. Don't try again. They can let it work again " +
      "from the Gray button in the browser's toolbar.");
  }
  if (chat.signal.aborted || !chats.has(chat.id)) throw new No("Stopped.");
}

async function stop() {
  stopped = true;
  await chrome.storage.session.set({stopped});
  for (const job of jobs.values()) job.abort();
  for (const chat of [...chats.keys()]) leave(chat);
}

function leave(id) {
  const chat = chats.get(id);
  if (!chat) return;
  chats.delete(id);
  for (const [n, w] of windows) if (w.chat === id) answerWindow(n, null);
  for (const tab of chat.tabs) chrome.tabs.ungroup(tab).catch(() => {});
  for (const tab of chat.tabs) inPage(tab, "bar", {show: false}, null).catch(() => {});
  badge();
  setTimeout(tidy, 1000);
}

async function tidy() {
  const keep = new Set([...(await always()), ...[...chats.values()].flatMap((c) => [...c.sites])].flatMap(origins));
  for (const w of windows.values()) if (w.site) origins(w.site).forEach((o) => keep.add(o));
  const {origins: have = []} = await chrome.permissions.getAll();
  const extra = have.filter((o) => !keep.has(o));
  if (extra.length) await chrome.permissions.remove({origins: extra}).catch(() => {});
}

const always = async () => (await chrome.storage.local.get("always")).always ?? [];

function siteOf(address) {
  let url;
  try {
    url = new URL(address);
  } catch {
    return null;
  }
  if (!/^https?:$/.test(url.protocol) || !url.hostname) return null;
  return `${url.protocol}//${url.hostname.replace(/^www\./, "").replace(/\.$/, "")}`;
}

function origins(site) {
  const [scheme, host] = site.split("//");
  const plain = /^[\d.]+$|^\[|^localhost$/.test(host);
  return plain ? [`${site}/*`] : [`${site}/*`, `${scheme}//www.${host}/*`];
}

const shown = (site) => site.replace(/^https:\/\//, "");

async function allow(chat, address) {
  const site = siteOf(address);
  if (!site) throw new No("Only http and https addresses can be opened.");
  if (chat.refused.has(site)) throw new No(`The person said no to ${shown(site)} in this chat. Don't ask again.`);
  const known = (await always()).includes(site) && (await chrome.permissions.contains({origins: origins(site)}));
  if (chat.sites.has(site) || (known && chat.known)) {
    chat.sites.add(site);
    return;
  }
  const said = await show(chat, {kind: "site", site, address, known, origins: origins(site)}, ASK_MS);
  check(chat);
  if (said === "no") chat.refused.add(site);
  if (said !== "chat" && said !== "always") {
    throw new No(said === "no" ? `The person said no to ${shown(site)}. Don't ask again.`
      : `Nobody answered whether you may use ${shown(site)}. Tell the person what you need and stop.`);
  }
  if (!(await chrome.permissions.contains({origins: origins(site)}))) throw new No("The browser did not allow it.");
  if (said === "always") await chrome.storage.local.set({always: [...new Set([...(await always()), site])]});
  chat.known = true;
  chat.sites.add(site);
}

function show(chat, what, patience) {
  const turn = queue.then(() => showNow(chat, what, patience));
  queue = turn.catch(() => {});
  return turn;
}

async function showNow(chat, what, patience) {
  check(chat);
  const n = nextWindow++;
  let done;
  const answer = new Promise((r) => (done = r));
  const entry = {...what, chat: chat.id, name: chat.name, done};
  windows.set(n, entry);
  badge();
  const timer = setTimeout(() => answerWindow(n, null), patience);
  const quit = () => answerWindow(n, null);
  chat.signal.addEventListener("abort", quit);
  try {
    const main = await chrome.windows.getLastFocused({windowTypes: ["normal"]}).catch(() => null);
    const width = 470, height = what.kind === "turn" ? 250 : 330;
    const place = main?.width ? {left: Math.max(0, main.left + main.width - width - 24), top: main.top + 90} : {};
    const made = await chrome.windows.create({url: `ask.html#${n}`, type: "popup", width, height, focused: true, ...place});
    entry.window = made.id;
    if (!windows.has(n)) chrome.windows.remove(made.id).catch(() => {});
    return await answer;
  } finally {
    clearTimeout(timer);
    chat.signal.removeEventListener("abort", quit);
    answerWindow(n, null);
  }
}

function answerWindow(n, said) {
  const w = windows.get(n);
  if (!w) return;
  windows.delete(n);
  w.done(said);
  if (w.window) chrome.windows.remove(w.window).catch(() => {});
  badge();
}

chrome.windows.onRemoved.addListener((id) => {
  for (const [n, w] of windows) if (w.window === id) answerWindow(n, null);
});

function badge() {
  const text = stopped ? "off" : windows.size ? "!" : chats.size ? "on" : "";
  chrome.action.setBadgeText({text});
  chrome.action.setBadgeBackgroundColor({color: windows.size ? "#c2410c" : "#57534e"});
}

async function group(chat, title) {
  const tabs = [];
  for (const id of chat.tabs) if (await chrome.tabs.get(id).catch(() => null)) tabs.push(id);
  if (!tabs.length) return;
  const first = await chrome.tabs.get(tabs[0]);
  const id = await chrome.tabs.group(first.groupId > -1 ? {tabIds: tabs, groupId: first.groupId} : {tabIds: tabs});
  await chrome.tabGroups.update(id, {title, color: "orange"});
}

chrome.tabs.onCreated.addListener((tab) => {
  for (const chat of chats.values()) {
    if (!chat.tabs.includes(tab.openerTabId) || chat.turn) continue;
    chat.tabs.push(tab.id);
    chat.tab = tab.id;
  }
});
chrome.tabs.onRemoved.addListener((id) => {
  for (const chat of chats.values()) {
    chat.tabs = chat.tabs.filter((t) => t !== id);
    if (chat.tab === id) chat.tab = chat.tabs.at(-1) ?? null;
  }
});

async function loaded(chat) {
  await sleep(SETTLE_MS);
  const until = Date.now() + LOAD_MS;
  while (Date.now() < until) {
    check(chat);
    const tab = chat.tab && (await chrome.tabs.get(chat.tab).catch(() => null));
    if (!tab) throw new No("No tab is open. Use browser_open first.");
    if (tab.status === "complete" && !tab.pendingUrl) break;
    await sleep(150);
  }
  await sleep(SETTLE_MS / 2);
}

async function mine(chat) {
  check(chat);
  const tab = chat.tab && (await chrome.tabs.get(chat.tab).catch(() => null));
  if (!tab) throw new No("No tab is open. Use browser_open first.");
  const site = siteOf(tab.url);
  if (!site) throw new No("This tab shows a page of the browser itself, or nothing. Use browser_open.");
  if (!chat.sites.has(site)) {
    throw new No(`The tab is now on ${shown(site)}, which you may not read. If it is a sign-in, use ` +
      `browser_hand_over. If you need that site, browser_open it and the person is asked.`);
  }
  return tab;
}

async function inPage(tab, verb, args, sites) {
  const target = {tabId: tab};
  await chrome.scripting.executeScript({target, files: ["page.js"]});
  const run = chrome.scripting.executeScript({
    target, args: [verb, args, sites], func: (v, a, s) => globalThis.grayPage(v, a, s),
  });
  const late = sleep(15_000).then(() => {
    throw new No("The page does not answer. It may be showing a message of its own, which is for the person.");
  });
  const [{result} = {}] = await Promise.race([run, late]);
  return result;
}

async function page(chat, verb, args = {}) {
  const tab = await mine(chat);
  const said = await inPage(tab.id, verb, args, [...chat.sites]);
  check(chat);
  if (said?.moved) throw new No("The page changed to another site while you were working. Look again.");
  if (said?.error) throw new No(said.error);
  return said ?? {};
}

async function look(chat, args = {}) {
  await loaded(chat);
  const tab = await mine(chat);
  await group(chat, "Gray");
  badge();
  await page(chat, "bar", {show: true});
  let said = await page(chat, "look", args);
  if (said.blocked) {
    await hand(chat, "check", "The site wants to know that you are a person.");
    said = await page(chat, "look", args);
    if (said.blocked) throw new No("The site is still checking that a person is there. Tell them and stop.");
  }
  const at = chat.tabs.indexOf(tab.id) + 1;
  return JSON.stringify({tab: at, tabs: chat.tabs.length, title: said.title, url: said.url,
    lines: said.lines, more: said.more, need: said.need});
}

const WHY = {
  check: "The site wants to know that you are a person.",
  "sign-in": "Sign in, or type the code it asks for.",
  payment: "A payment is yours to make. Check it, then pay or leave it.",
  file: "Choose the file yourself.",
};

async function hand(chat, kind, why) {
  const tab = await chrome.tabs.get(chat.tab);
  await group(chat, "Your turn");
  await inPage(tab.id, "bar", {show: false}, null).catch(() => {});
  await chrome.tabs.update(tab.id, {active: true});
  await chrome.windows.update(tab.windowId, {focused: true});
  chat.turn = true;
  let over = false, seen = false, clear = 0, n = null;
  const watch = (async () => {
    while (!over) {
      await sleep(700);
      n ??= [...windows].find(([, w]) => w.kind === "turn" && w.chat === chat.id)?.[0];
      const now = await chrome.tabs.get(chat.tab).catch(() => null);
      if (!now) return n && answerWindow(n, null);
      if (kind === "payment" || kind === "file" || !n || now.status !== "complete" || !chat.sites.has(siteOf(now.url))) {
        clear = 0;
        continue;
      }
      const said = await inPage(now.id, "need", {}, [...chat.sites]).catch(() => ({need: "?"}));
      seen ||= !!said?.need && said.need !== "?";
      clear = said?.need ? 0 : clear + 1;
      if (seen && clear >= 3 && !over) return answerWindow(n, "done");
    }
  })();
  let said;
  try {
    said = await show(chat, {kind: "turn", why, place: shown(siteOf(tab.url) ?? ""), tab: tab.id}, TURN_MS);
  } finally {
    over = true;
    chat.turn = false;
    await watch;
  }
  check(chat);
  await group(chat, "Gray");
  if (said === "done") return;
  throw new No("The person has not finished their part. Tell them in the chat what is needed and stop. " +
    "When they say that it is done, use browser_look.");
}

async function act(chat, verb, args) {
  let said = await page(chat, verb, args);
  for (let n = 0; n < 2 && said.confirm; n++) {
    const tab = await mine(chat);
    await chrome.tabs.update(tab.id, {active: true});
    const sure = await show(chat, {kind: "press", label: said.confirm, text: said.text, place: shown(siteOf(tab.url))}, ASK_MS);
    check(chat);
    if (sure !== "yes") {
      throw new No(`The person did not agree to pressing "${said.confirm}". Don't try another way. Ask them in the chat.`);
    }
    said = await page(chat, verb, {...args, sure: said.confirm, text_sure: said.text});
  }
  if (said.confirm) throw new No("The page keeps changing what it wants pressed. Look again.");
  if (said.person) {
    await hand(chat, said.person, WHY[said.person]);
    return "The person took over and is done. Check what happened before you go on.\n" + (await look(chat));
  }
  if (said.go) return VERBS.open(chat, {url: said.go, here: true});
  return look(chat);
}

const VERBS = {
  async open(chat, {url, here}) {
    const address = /^[a-z][a-z0-9+.-]*:/i.test(url) && !/^[\w.-]+:\d+(\/|$)/.test(url) ? url : `https://${url}`;
    await allow(chat, address);
    if (here && chat.tab) await chrome.tabs.update(chat.tab, {url: address});
    else {
      const main = await chrome.windows.getLastFocused({windowTypes: ["normal"]}).catch(() => null);
      const tab = main?.id > -1 && main.type === "normal"
        ? await chrome.tabs.create({url: address, active: false, windowId: main.id})
        : (await chrome.windows.create({url: address, focused: false})).tabs[0];
      chat.tabs.push(tab.id);
      chat.tab = tab.id;
    }
    return look(chat);
  },
  async look(chat, args) {
    if (args.tab) {
      if (!chat.tabs[args.tab - 1]) throw new No(`You have ${chat.tabs.length} tabs.`);
      chat.tab = chat.tabs[args.tab - 1];
    }
    return look(chat, args);
  },
  click: (chat, args) => act(chat, "click", args),
  type: (chat, args) => act(chat, "type", args),
  pick: (chat, args) => act(chat, "pick", args),
  scroll: (chat, args) => act(chat, "scroll", args),
  async hand_over(chat, {why}) {
    if (!chat.tab) throw new No("No tab is open.");
    await hand(chat, "sign-in", String(why || "Gray needs you here.").slice(0, 200));
    return "The person is done. Check what happened before you go on.\n" + (await look(chat));
  },
  async close(chat) {
    if (chat.tab) await chrome.tabs.remove(chat.tab);
    return "Closed.";
  },
};

chrome.commands.onCommand.addListener((name) => name === "stop" && stop());

chrome.runtime.onMessage.addListener((said, from, reply) => {
  const ours = from.id === chrome.runtime.id && from.url?.startsWith(chrome.runtime.getURL(""));
  if (from.id === chrome.runtime.id && said.stop) stop();
  if (!ours) return;
  (async () => {
    if (said.window) {
      const {done, ...w} = windows.get(said.window) ?? {};
      return w;
    }
    if (said.answer) return answerWindow(said.answer, said.said);
    if (said.again) {
      stopped = false;
      await chrome.storage.session.set({stopped});
      connect();
      badge();
    }
    if (said.forget) {
      await chrome.storage.local.set({always: (await always()).filter((s) => s !== said.forget)});
      for (const chat of chats.values()) chat.sites.delete(said.forget);
      await tidy();
    }
    return {connected: !!port, stopped, always: await always(),
      chats: [...chats.values()].filter((c) => c.sites.size).map((c) => ({name: c.name, sites: [...c.sites]}))};
  })().then(reply);
  return true;
});

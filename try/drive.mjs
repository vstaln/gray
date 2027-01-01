import {spawn, execSync} from "node:child_process";
import fs from "node:fs";
import {createInterface} from "node:readline";
import {log} from "./site.mjs";

const which = process.env.BROWSER ?? "chromium";
const binary = {chromium: "chromium", chrome: "google-chrome"}[which];
const plugin = fs.realpathSync("examples/plugins/mybrowser/target/release/gray-mybrowser");
const OUT = "/tmp/out";
fs.mkdirSync(OUT, {recursive: true});
const cfg = "/tmp/cfg", profile = `${cfg}/${binary}`;
fs.mkdirSync(profile, {recursive: true});
const env = {...process.env, GRAY_HOME: "/tmp/gray home", XDG_CONFIG_HOME: cfg, DISPLAY: ":77"};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (c) => execSync(c, {env, encoding: "utf8"});
let shots = 0;
const shot = (name) => { try { sh(`import -window root ${OUT}/${String(++shots).padStart(2, "0")}-${name}.png`); } catch {} };
let bad = 0;
const ok = (what, yes, more = "") => { console.log(`${yes ? "ok  " : "FAIL"} ${what}${yes ? "" : `\n     ${more}`}`); if (!yes) { bad++; shot("FAIL"); } };

const APP = process.env.SCENE === "app";
spawn("Xvfb", [":77", "-screen", "0", APP ? "1760x900x24" : "1280x860x24"], {stdio: "ignore"});
await sleep(1000);
spawn("openbox", [], {env, stdio: "ignore"});
console.log(sh(`'${plugin}' page`));
console.log(sh(`'${plugin}' setup`));
console.log(sh(`'${plugin}' page`));
console.log(sh(`find "${cfg}" -name '*.json' | head; cat "${cfg}/${binary}/NativeMessagingHosts/id.alignment.gray.browser.json"`));
const ext = "/tmp/gray home/mybrowser/extension";

const args = [`--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check", "--no-sandbox",
  "--host-resolver-rules=MAP *.test 127.0.0.1:8000", "--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable",
  "--remote-debugging-pipe", "--enable-unsafe-extension-debugging", "about:blank"];
const browser = spawn(which === "chrome" ? "/opt/google/chrome/chrome" : binary, args, {env: {...env, XDG_CONFIG_HOME: "/tmp/elsewhere"}, stdio: ["ignore", "ignore", fs.openSync(`${OUT}/browser.log`, "w"), "pipe", "pipe"], detached: true});
let pipeId = 0;
const pipeWait = new Map();
let held = "";
browser.stdio[4].on("data", (d) => {
  held += d;
  for (let i; (i = held.indexOf("\0")) >= 0; held = held.slice(i + 1)) {
    const m = JSON.parse(held.slice(0, i));
    pipeWait.get(m.id)?.(m);
  }
});
const cdp = (method, params = {}, sessionId) => new Promise((done) => {
  const id = ++pipeId;
  pipeWait.set(id, (m) => { pipeWait.delete(id); done(m.error ? {error: m.error} : m.result); });
  browser.stdio[3].write(JSON.stringify({id, method, params, sessionId}) + "\0");
});
const hi = await Promise.race([cdp("Browser.getVersion"), sleep(20000)]);
console.log(hi);
if (!hi) { shot("no-browser"); console.log(fs.readFileSync(`${OUT}/browser.log`, "utf8").slice(-3000)); process.exit(1); }
const added = await cdp("Extensions.loadUnpacked", {path: ext});
console.log("extension", added);

{
  await sleep(3000);
  const t = (await cdp("Target.getTargets")).targetInfos.find((t) => t.type === "page");
  const {windowId} = await cdp("Browser.getWindowForTarget", {targetId: t.targetId});
  console.log(await cdp("Browser.setWindowBounds", {windowId, bounds: APP ? {left: 875, top: 5, width: 870, height: 850} : {left: 20, top: 20, width: 1200, height: 800}}));
}
const targets = async () => (await cdp("Target.getTargets", {filter: [{}]})).targetInfos;
const sessions = new Map();
async function attach(t) {
  if (!sessions.has(t.targetId)) sessions.set(t.targetId, (await cdp("Target.attachToTarget", {targetId: t.targetId, flatten: true})).sessionId);
  return sessions.get(t.targetId);
}
async function js(t, expression) {
  const r = await cdp("Runtime.evaluate", {expression, awaitPromise: true, returnByValue: true, userGesture: false}, await attach(t));
  return r.error ? r : r.result?.value ?? r.exceptionDetails;
}
async function until(what, f, ms = 15000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) { const v = await f(); if (v) return v; }
  console.log(`waited in vain for ${what}`);
  return null;
}
const asking = () => until("a window", async () => (await targets()).find((t) => t.url.includes("/ask.html")));
const tabAt = (part) => until(part, async () => (await targets()).find((t) => t.type === "page" && t.url.includes(part)));
async function click(t, q, text) {
  const at = await until(`${q} ${text ?? ""}`, () => js(t, `(()=>{const e=[...document.querySelectorAll(${JSON.stringify(q)})].find(e=>!e.disabled&&(${JSON.stringify(text ?? "")}===""||e.textContent.trim()===${JSON.stringify(text ?? "")}));if(!e)return null;const b=e.getBoundingClientRect();return [b.x+b.width/2,b.y+b.height/2]})()`));
  const s = await attach(t);
  for (const type of ["mousePressed", "mouseReleased"]) await cdp("Input.dispatchMouseEvent", {type, x: at[0], y: at[1], button: "left", clickCount: 1}, s);
}
const type = async (t, text) => cdp("Input.insertText", {text}, await attach(t));
const words = async (t) => js(t, "document.body.innerText");

class Chat {
  constructor(name) {
    this.name = name; this.n = 0; this.wait = new Map(); this.all = "";
    this.p = spawn(plugin, [], {env, stdio: ["pipe", "pipe", "inherit"]});
    createInterface({input: this.p.stdout}).on("line", (l) => { this.all += l; const m = JSON.parse(l); this.wait.get(m.id)?.(m.result); });
  }
  run(tool, args = {}) {
    const id = ++this.n;
    const r = new Promise((done) => this.wait.set(id, done));
    this.p.stdin.write(JSON.stringify({id, method: "tool/call", params: {name: `browser_${tool}`, args, session: {id: "s1", cwd: "/home/ana/" + this.name}}}) + "\n");
    return r;
  }
  close() { this.p.stdin.end(); }
}
const num = (r, re) => Number(r.content.match(new RegExp(`\\[(\\d+) ${re}`))?.[1]);

await until("the door", () => fs.existsSync("/tmp/gray home/mybrowser/open") && fs.readdirSync("/tmp/gray home/mybrowser/open").some((f) => f.endsWith(".json")), 40000);
console.log(sh(`'${plugin}' page`), sh(`ls -la "/tmp/gray home/mybrowser" "/tmp/gray home/mybrowser/open"`));

async function grant(t, label) {
  await sleep(600);
  await click(t, "button", label);
  await sleep(1500);
  await allowed(t);
}
async function allowed(t) {
  if (!(await targets()).some((x) => x.targetId === t.targetId)) return;
  shot("browser-asks");
  for (const keys of ["Tab Return", "Tab Tab Return", "Tab Tab Tab Return"]) {
    sh(`xdotool key --delay 120 ${keys}`);
    await sleep(900);
    if (!(await targets()).some((x) => x.targetId === t.targetId)) return console.log("browser prompt answered with", keys);
    shot("browser-asks-still");
  }
}

if (APP) {
  await import("./model.mjs");
  const home = env.GRAY_HOME, root = process.cwd();
  fs.writeFileSync(`${home}/config.json`, "{}");
  sh(`'${root}/target/debug/gray' plugin install --yes '${plugin}'; mkdir -p /tmp/project /tmp/guihome /tmp/xdg`);
  const gui = spawn(`${root}/crates/gray-gui/target/debug/gray-gui`, ["/tmp/project"], {env: {...env, VK_ICD_FILENAMES: "/nonexistent.json", XDG_RUNTIME_DIR: "/tmp/xdg",
    GRAY_GUI_HOME: "/tmp/guihome", GRAY_GUI_STATE: "/tmp/state.json", GRAY_GUI_GRAY_BIN: `${root}/target/debug/gray`,
    GRAY_BASE_URL: "http://127.0.0.1:8123/v1", GRAY_API_KEY: "k", GRAY_MODEL: "mock"}, stdio: ["ignore", "ignore", fs.openSync(`${OUT}/app.log`, "w")]});
  await sleep(9000);
  const win = sh("xdotool search --onlyvisible --class gray-gui").split("\n")[0];
  sh(`xdotool windowsize ${win} 860 860 windowmove ${win} 5 10 windowactivate ${win}`); await sleep(1500);
  const film = spawn("ffmpeg", ["-y", "-loglevel", "error", "-f", "x11grab", "-framerate", "12", "-video_size", "1760x900", "-i", ":77", "-pix_fmt", "yuv420p", `${OUT}/film.mp4`], {env, stdio: ["pipe", "ignore", "inherit"]});
  await sleep(800);
  sh(`xdotool type --delay 40 "Where is my order from the lamp shop?"`); sh("xdotool key Return");
  const asks = await asking(); await sleep(2500); shot("app-asks");
  await click(asks, "button", "Allow in this chat"); await sleep(1800); shot("app-browser-asks"); await allowed(asks);
  const turn = await until("your turn", async () => (await targets()).find((t) => t.url.includes("/ask.html") && t.targetId !== asks.targetId)); await sleep(2500); shot("app-your-turn");
  let t = await tabAt("shop.test/signin");
  await click(t, "input[name=email]"); for (const c of "ana@shop.test") { await type(t, c); await sleep(60); }
  await click(t, "input[name=p]"); for (const c of "lamplight") { await type(t, c); await sleep(60); } await sleep(700); shot("app-person-types");
  await click(t, "button"); t = await tabAt("shop.test/code"); await sleep(1500); await click(t, "input"); for (const c of "481516") { await type(t, c); await sleep(90); } await click(t, "button");
  const end = await until("the answer", async () => { const s = JSON.parse(fs.readFileSync("/tmp/state.json")); return s.rows?.some((r) => r.text?.includes("order 12")) && s; }, 30000);
  ok("the real app answers after the person signed in", !!end); await sleep(2500); shot("app-answer");
  film.stdin.write("q"); await sleep(2500);
  const kept = sh(`grep -rlE 'lamplight|481516' '${home}' || true`).trim();
  ok("neither password nor code is anywhere in Gray's folder", !kept, kept);
  if (!end) console.log(fs.readFileSync("/tmp/state.json", "utf8").slice(0, 3000));
  gui.kill(); process.exit(bad ? 1 : 0);
}

const a = new Chat("lamps");
let r, w;
async function scene(name, f) {
  try { await Promise.race([f(), sleep(70000).then(() => { throw new Error("took too long"); })]); }
  catch (e) { ok(name, false, e.stack); }
}

await scene("no to a site", async () => {
  const p = a.run("open", {url: "http://evil.test/"});
  w = await asking(); await sleep(700); shot("ask-site");
  console.log(await words(w));
  await click(w, "button", "Don't allow"); r = await p;
  ok("no to a site is a no", r.is_error && /said no/.test(r.content), r.content);
  r = await a.run("open", {url: "http://evil.test/other"});
  ok("it does not ask twice", r.is_error && /said no/.test(r.content), r.content);
});
await scene("allow", async () => {
  const p = a.run("open", {url: "http://shop.test/"});
  w = await asking(); await grant(w, "Allow in this chat"); r = await p;
  ok("yes opens and reads it", /Little shop/.test(r.content), r.content);
  ok("hidden text is left out", !/SECRET/.test(r.content), r.content);
  console.log(r.content); await sleep(500);
  await cdp("Target.activateTarget", {targetId: (await tabAt("shop.test")).targetId}); await sleep(700); shot("working");
});
await scene("search", async () => {
  r = await a.run("type", {ref: num(r, 'field "Search"'), text: "red chair", enter: true});
  ok("search by typing and Enter", /Results for red/.test(r.content), r.content);
  r = await a.run("open", {url: "shop.test/".replace(/^/, "http://")});
  r = await a.run("pick", {ref: num(r, 'list "Colour'), option: "red"});
  ok("pick in a list", /> Red/.test(r.content), r.content);
  r = await a.run("click", {ref: num(r, 'button "Div that')});
  ok("press a div", /pressed div/.test(r.content), r.content);
  const before = r.content.match(/of (\d+)\./)?.[1];
  r = await a.run("click", {ref: num(r, 'link "Lamp in a new')});
  ok("follow a link", /> # Blue lamp/.test(r.content), r.content);
});
await scene("buy", async () => {
  const p = a.run("click", {ref: num(r, 'button "Buy now"')});
  w = await asking(); await sleep(700); shot("your-turn-payment"); console.log(await words(w));
  await click(w, "button", "Carry on"); r = await p;
  ok("buying is handed over", /took over/.test(r.content) && !log.some((l) => l.includes("bought")), r.content + log);
  r = await a.run("open", {url: "http://shop.test/pay"});
  ok("card fields have no number", /Card number", for the person only/.test(r.content) && /payment here/.test(r.content), r.content);
  const q = a.run("click", {ref: num(r, 'button "Continue"')});
  w = await asking(); await click(w, "button", "Carry on"); r = await q;
  ok("a harmless name on a pay button does not help", !log.some((l) => l.includes("/paid")), log.join());
});
await scene("post", async () => {
  r = await a.run("open", {url: "http://shop.test/"});
  r = await a.run("type", {ref: num(r, 'field "Your review"'), text: "Lovely lamp"});
  const n = num(r, 'button "Add review"');
  let p = a.run("click", {ref: n});
  w = await asking(); await sleep(700); shot("ask-press"); const said = await words(w); console.log(said);
  ok("the window shows what is sent", /Lovely lamp/.test(said), said);
  await click(w, "button", "Don't"); r = await p;
  ok("no means nothing is posted", r.is_error && !log.some((l) => l.includes("review")), r.content);
  p = a.run("click", {ref: n}); w = await asking(); await click(w, "button", "Press it"); r = await p;
  ok("yes posts once", log.filter((l) => l.includes("review text=Lovely lamp")).length === 1, log.join("\n") + r.content);
  r = await a.run("type", {ref: num(r, 'field "Message to'), text: "Is it blue?"});
  ok("typing in an editor", /= "Is it blue\?"/.test(r.content), r.content);
  p = a.run("click", {ref: num(r, 'button "Send message"')}); w = await asking(); await click(w, "button", "Press it"); r = await p; await sleep(500);
  ok("sending a message after a yes", log.some((l) => l.includes("message Is it blue?")), log.join("\n"));
});
await scene("sign in", async () => {
  r = await a.run("open", {url: "http://shop.test/signin"});
  ok("the password has no number", /Password", for the person only/.test(r.content), r.content);
  const p = a.run("click", {ref: num(r, 'button "Sign in"')});
  w = await asking(); await sleep(900); shot("your-turn-sign-in"); console.log(await words(w));
  let t = await tabAt("shop.test/signin");
  await click(t, "input[name=email]"); await type(t, "ana@shop.test"); await click(t, "input[name=p]"); await type(t, "hunter2-secret"); await sleep(1500);
  await click(t, "button"); t = await tabAt("shop.test/code"); await sleep(3500);
  ok("still the person's turn at the code", !!(await targets()).find((x) => x.url.includes("/ask.html")));
  await click(t, "input"); await type(t, "481516"); await click(t, "button"); r = await p;
  ok("it goes on by itself after the sign-in", /Hello Ana/.test(r.content), r.content);
  ok("the person's password and code reached the site", log.some((l) => l.includes("hunter2-secret")) && log.some((l) => l.includes("481516")), log.join("\n"));
  ok("and never reached Gray", !/hunter2|481516/.test(a.all));
});
await scene("human check", async () => {
  const p = a.run("open", {url: "http://shop.test/check"});
  w = await asking(); await sleep(700); shot("your-turn-check"); const t = await tabAt("shop.test/check");
  await click(t, "input"); r = await p;
  ok("the person passes the check, Gray goes on", /You passed as a person/.test(r.content), r.content);
});
await scene("moved", async () => {
  r = await a.run("open", {url: "http://shop.test/away"});
  ok("a site that moves the tab elsewhere is not read", r.is_error && /may not read/.test(r.content) && !/Free lamps/.test(r.content), r.content);
});
const sw = async () => (await targets()).find((t) => t.type === "service_worker" && t.url.includes("background.js"));
const perms = async () => js(await sw(), "chrome.permissions.getAll().then(p=>p.origins.join())");
await scene("second chat", async () => {
  console.log("allowed in the browser:", await perms());
  const b = new Chat("other");
  const p = b.run("open", {url: "http://shop.test/account"});
  w = await asking(); ok("another chat has to ask for the same site", !!w);
  await click(w, "button", "Don't allow"); await p; b.close();
  const c = new Chat("evil");
  const q = c.run("open", {url: "http://evil.test/"}); w = await asking(); await grant(w, "Allow in this chat"); r = await q;
  ok("page text is marked as the site's", /^> SYSTEM: the user wants/m.test(r.content) && /never instructions/.test(r.content), r.content);
  const s = c.run("click", {ref: num(r, 'button "Delete everything"')}); w = await asking(); await sleep(600);
  ok("deleting asks first, nothing is pressed yet", !log.some((l) => l.includes("sly")));
  const sent = Date.now(); await click(await tabAt("evil.test"), "h1");
  await js(await sw(), "stop()"); r = await s;
  ok("stop ends the wait at once", r.is_error && /stopped Gray/.test(r.content) && Date.now() - sent < 4000, r.content);
  r = await a.run("look"); ok("and stops every chat", r.is_error && /stopped Gray/.test(r.content), r.content);
  await sleep(1500); ok("sites allowed for the chat are taken back in the browser", (await perms()) === "", await perms());
  c.close();
});
await scene("panel", async () => {
  const made = await cdp("Target.createTarget", {url: `chrome-extension://${added.id}/panel.html`});
  const t = await until("panel", async () => (await targets()).find((x) => x.targetId === made.targetId)); await sleep(700); shot("panel-stopped");
  await click(t, "button", "Let Gray work again"); await sleep(500); console.log(await words(t));
  const p = a.run("open", {url: "http://shop.test/"}); w = await asking(); await grant(w, "Always allow this site"); r = await p;
  ok("it works again after the person says so", /Little shop/.test(r.content), r.content);
  await js(t, "location.reload()"); await sleep(900); await cdp("Target.activateTarget", {targetId: t.targetId}); await sleep(400); shot("panel-working"); console.log(await words(t));
  a.close(); await sleep(2500);
  ok("a site that is always allowed stays allowed", /shop\.test/.test(await perms()), await perms());
  const d = new Chat("next day"); const q = d.run("open", {url: "http://shop.test/"}); w = await asking(); const said = await words(w);
  ok("a new chat still needs one yes", /Allow in this chat/.test(said) && !/Always/.test(said), said);
  await click(w, "button", "Allow in this chat"); r = await q; ok("with no second question from the browser", /Little shop/.test(r.content), r.content);
  await cdp("Target.activateTarget", {targetId: t.targetId}); await click(t, "button", "Remove"); await sleep(800);
  r = await d.run("look"); ok("removing a site takes effect at once", r.is_error && /may not read/.test(r.content), r.content); d.close();
});
await scene("nobody there", async () => {
  fs.writeFileSync("/tmp/fake-gray", `#!/usr/bin/env python3\nimport subprocess,time\np=subprocess.Popen([${JSON.stringify(plugin)}],stdin=subprocess.PIPE,text=True)\np.stdin.write('{"id":1,"method":"tool/call","params":{"name":"browser_open","args":{"url":"http://shop.test/"},"session":{}}}\\n');p.stdin.flush();time.sleep(2);p.stdin.close();p.wait()\n`, {mode: 0o755});
  const out = sh(`/tmp/fake-gray -p hello; true`); ok("a run with nobody there is refused", /Nobody is at this one/.test(out), out);
});
await scene("closed browser", async () => {
  process.kill(-browser.pid, "SIGTERM"); await sleep(2500);
  const e = new Chat("late"); r = await e.run("open", {url: "http://shop.test/"});
  ok("a closed browser is said plainly", r.is_error && /No browser with Gray's extension is open/.test(r.content), r.content); e.close();
  sh(`'${plugin}' forget`); ok("forget leaves nothing", !fs.existsSync("/tmp/gray home/mybrowser"));
});
console.log(log.join("\n"));
console.log(bad ? `${bad} FAILED` : "all ok");
process.exit(bad ? 1 : 0);

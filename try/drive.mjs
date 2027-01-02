import {spawn, execSync, execFileSync} from "node:child_process";
import fs from "node:fs";
import {createInterface} from "node:readline";
import {log} from "./site.mjs";

const which = process.env.BROWSER ?? "brave";
const NAME = {brave: "Brave", chrome: "Chrome"}[which];
const command = {brave: "brave-browser", chrome: "google-chrome-stable"}[which];
const plugin = fs.realpathSync("hands/target/release/gray-hands");
const APP = process.env.SCENE === "app";
const OUT = "/tmp/out", HOME = "/tmp/gray home";
fs.mkdirSync(OUT, {recursive: true});
fs.mkdirSync(HOME, {recursive: true});
fs.mkdirSync("/tmp/shim", {recursive: true});
fs.writeFileSync(`/tmp/shim/${command}`, `#!/bin/sh\nexec /usr/bin/${command} --remote-debugging-port=9333 "--host-resolver-rules=MAP *.test 127.0.0.1:8000" --disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable "$@"\n`, {mode: 0o755});
const env = {...process.env, GRAY_HOME: HOME, DISPLAY: ":77", PATH: `/tmp/shim:${process.env.PATH}`};
if (!APP) { fs.mkdirSync(`${HOME}/plugins`, {recursive: true}); fs.writeFileSync(`${HOME}/plugins/parts.json`, '{"hands": {"browser-profiles": true}}'); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (c) => execSync(c, {env, encoding: "utf8"});
const my = (...a) => { try { return execFileSync(plugin, ["profiles", ...a], {env, encoding: "utf8"}); } catch (e) { return e.stderr; } };
let shots = 0;
const shot = (name) => { try { sh(`import -window root ${OUT}/${String(++shots).padStart(2, "0")}-${name}.png`); } catch {} };
let bad = 0;
const ok = (what, yes, more = "") => { console.log(`${yes ? "ok  " : "FAIL"} ${what}${yes ? "" : `\n     ${more}`}`); if (!yes) { bad++; shot("FAIL"); } };
async function until(what, f, ms = 20000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) { try { const v = await f(); if (v) return v; } catch {} }
  console.log(`waited in vain for ${what}`);
  return null;
}

const targets = async () => (await fetch("http://127.0.0.1:9333/json/list")).json();
const tabAt = (part) => until(part, async () => (await targets()).find((t) => t.type === "page" && t.url.includes(part)));
async function cdp(t, calls) {
  const ws = new WebSocket(t.webSocketDebuggerUrl);
  await new Promise((r, no) => { ws.onopen = r; ws.onerror = no; });
  let n = 0;
  const wait = new Map();
  ws.onmessage = (m) => { const s = JSON.parse(m.data); wait.get(s.id)?.(s.result ?? s); };
  const call = (method, params = {}) => new Promise((r) => { wait.set(++n, r); ws.send(JSON.stringify({id: n, method, params})); });
  try { return await calls(call); } finally { ws.close(); }
}
const js = (t, expression) => cdp(t, async (call) => (await call("Runtime.evaluate", {expression, returnByValue: true, awaitPromise: true})).result?.value);
async function mouse(call, x, y) { for (const type of ["mousePressed", "mouseReleased"]) await call("Input.dispatchMouseEvent", {type, x, y, button: "left", clickCount: 1}); }
const click = async (t, q) => {
  const at = await until(q, () => js(t, `(()=>{const e=document.querySelector(${JSON.stringify(q)});if(!e)return null;const b=e.getBoundingClientRect();return [b.x+b.width/2,b.y+b.height/2]})()`));
  return cdp(t, (call) => mouse(call, ...at));
};
const deep = (t, name, text) => cdp(t, async (call) => {
  const {root} = await call("DOM.getDocument", {depth: -1, pierce: true});
  const walk = (n) => {
    const inner = (x) => (x.nodeValue ?? "") + (x.children ?? []).map(inner).join("");
    if (n.nodeName === name && (!text || inner(n) === text)) return n;
    for (const c of [...(n.shadowRoots ?? []), ...(n.children ?? [])]) { const f = walk(c); if (f) return f; }
  };
  const n = walk(root);
  if (!n) return false;
  const {model} = await call("DOM.getBoxModel", {backendNodeId: n.backendNodeId});
  const [x, y, , , x2, y2] = model.content;
  await mouse(call, (x + x2) / 2, (y + y2) / 2);
  return true;
});
const press = (t, text) => until(`the button ${text}`, () => deep(t, "BUTTON", text));
const barSays = (t, text) => until(`the bar saying ${text}`, () => cdp(t, async (call) => JSON.stringify((await call("DOM.getDocument", {depth: -1, pierce: true})).root).includes(text)));
const type = (t, text) => cdp(t, (call) => call("Input.insertText", {text}));

class Chat {
  constructor(name, run = [plugin]) {
    this.n = 0; this.wait = new Map(); this.all = ""; this.say = []; this.asked = [];
    this.p = spawn(run[0], run.slice(1), {env, stdio: ["pipe", "pipe", "inherit"]});
    this.name = name;
    createInterface({input: this.p.stdout}).on("line", (l) => {
      this.all += l;
      const m = JSON.parse(l);
      if (m.method === "host/ask") {
        const q = m.params.questions[0];
        this.asked.push(`${q.question} [${q.options.map((o) => o.label).join(" | ")}]`);
        const go = async () => {
          const said = this.say.shift();
          if (said === undefined) return;
          if (typeof said === "function") return said((label) => this.reply(m.id, label));
          this.reply(m.id, said);
        };
        return go();
      }
      this.wait.get(m.id)?.(m.result);
    });
  }
  reply(id, label) { this.p.stdin.write(JSON.stringify({id, result: {answers: {go: {answers: label ? [label] : []}}}}) + "\n"); }
  start(tool, args = {}, ...say) {
    this.say = say;
    const id = ++this.n;
    const r = new Promise((done) => this.wait.set(id, done));
    this.p.stdin.write(JSON.stringify({id, method: "tool/call", params: {name: `browser_${tool}`, args, session: {id: "s1", cwd: "/home/ana/" + this.name}}}) + "\n");
    return r;
  }
  run(...a) { return this.start(...a); }
  close() { this.p.stdin.end(); }
}
const num = (r, re) => Number(r.content.match(new RegExp(`\\[(\\d+) ${re}`))?.[1]);
async function scene(name, f) {
  try { await Promise.race([f(), sleep(120000).then(() => { throw new Error("took too long"); })]); }
  catch (e) { ok(name, false, e.stack); }
}

spawn("Xvfb", [":77", "-screen", "0", APP ? "1760x900x24" : "1280x860x24"], {stdio: "ignore"});
await sleep(1000);
spawn("openbox", [], {env, stdio: "ignore"});
console.log(sh(`/usr/bin/${command} --version`));

const place = async (x, w) => {
  const ids = sh("xdotool search --onlyvisible --name '.' || true").trim().split("\n");
  for (const id of ids) { try { if (/brave|chrome|about:blank|Shop|Sign/i.test(sh(`xdotool getwindowname ${id}`))) sh(`xdotool windowsize ${id} ${w} 850 windowmove ${id} ${x} 10`); } catch {} }
};

if (APP) {
  await import("./model.mjs");
  const root = process.cwd();
  fs.writeFileSync(`${HOME}/config.json`, "{}");
  sh(`'${root}/target/debug/gray' plugin install --yes '${plugin}' && '${root}/target/debug/gray' plugin enable hands/browser-profiles; mkdir -p /tmp/project /tmp/guihome /tmp/xdg`);
  const gui = spawn(`${root}/crates/gray-gui/target/debug/gray-gui`, ["/tmp/project"], {env: {...env, VK_ICD_FILENAMES: "/nonexistent.json", XDG_RUNTIME_DIR: "/tmp/xdg",
    GRAY_GUI_HOME: "/tmp/guihome", GRAY_GUI_STATE: "/tmp/state.json", GRAY_GUI_GRAY_BIN: `${root}/target/debug/gray`,
    GRAY_BASE_URL: "http://127.0.0.1:8123/v1", GRAY_API_KEY: "k", GRAY_MODEL: "mock"}, stdio: ["ignore", "ignore", fs.openSync(`${OUT}/app.log`, "w")]});
  await sleep(9000);
  const win = sh("xdotool search --onlyvisible --class gray-gui").split("\n")[0];
  const focus = () => sh(`xdotool windowactivate ${win}`);
  sh(`xdotool windowsize ${win} 860 860 windowmove ${win} 5 10`); focus(); await sleep(1200);
  sh("xdotool key ctrl+k"); await sleep(500); sh("xdotool type plugins"); await sleep(700); sh("xdotool key Return"); await sleep(1500);
  const sizes = () => JSON.parse(my("page"));
  my("add", which, "Gray"); my("add", which, "Work"); my("bots", "work", "on");
  sh(`xdotool mousemove --window ${win} 300 138 click 1`); await sleep(3500); shot("app-profiles");
  sh("xdotool key Escape"); sh("xdotool key ctrl+n"); await sleep(1200);
  const film = spawn("ffmpeg", ["-y", "-loglevel", "error", "-f", "x11grab", "-framerate", "12", "-video_size", "1760x900", "-i", ":77", "-pix_fmt", "yuv420p", `${OUT}/film.mp4`], {env, stdio: ["pipe", "ignore", "inherit"]});
  await sleep(800);
  sh(`xdotool type --delay 40 "Where is my order from the lamp shop?"`); sh("xdotool key Return");
  await tabAt("about:blank"); await sleep(1500); await place(875, 870); await sleep(1500); focus(); await sleep(1500); shot("app-asks");
  sh("xdotool key 1");
  let t = await tabAt("shop.test/signin");
  await barSays(t, "Your turn"); await sleep(1800); shot("app-your-turn");
  await click(t, "input[name=email]"); for (const c of "ana@shop.test") { await type(t, c); await sleep(60); }
  await click(t, "input[name=p]"); for (const c of "lamplight") { await type(t, c); await sleep(60); } await sleep(700); shot("app-person-types");
  await click(t, "button"); t = await tabAt("shop.test/code"); await sleep(1500); await click(t, "input"); for (const c of "481516") { await type(t, c); await sleep(90); } await click(t, "button");
  const end = await until("the answer", async () => { const s = JSON.parse(fs.readFileSync("/tmp/state.json")); return s.rows?.some((r) => r.text?.includes("order 12")) && s; }, 30000);
  ok("the real app answers after the person signed in", !!end); await sleep(2500); shot("app-answer");
  film.stdin.write("q"); await sleep(2500);
  const kept = sh(`grep -rlE 'lamplight|481516' '${HOME}' --exclude-dir=data || true`).trim();
  ok("neither password nor code is anywhere in Gray's folder outside the profile", !kept, kept);
  if (!end) console.log(fs.readFileSync("/tmp/state.json", "utf8").slice(0, 3000));
  gui.kill(); process.exit(bad ? 1 : 0);
}

const SITE = "http://shop.test/", YES = "Allow in this chat", NO = "Don't allow";
let r, t;
console.log(my("page"));
ok("the browser is found and a profile is made", !my("add", which, "Work") && my().includes(`work: Work in ${NAME}`), my());
const a = new Chat("lamps");
await scene("sites", async () => {
  r = await a.run("open", {url: "http://evil.test/"}, NO);
  ok("no to a site is a no", r.is_error && /said no/.test(r.content), r.content);
  console.log(a.asked[0]);
  r = await a.run("open", {url: "http://evil.test/other"});
  ok("it does not ask twice", r.is_error && /said no/.test(r.content) && a.asked.length === 1, r.content);
  r = await a.run("open", {url: SITE}, YES);
  ok("yes opens and reads it", /Little shop/.test(r.content), r.content);
  ok("hidden text is left out", !/SECRET/.test(r.content), r.content);
  console.log(r.content);
  await sleep(600); await place(20, 1200); await sleep(800); shot("working");
  const v = await a.run("open", {url: "http://shop.test/robot"});
  ok("it does not hide that it is a program", /webdriver is true/.test(v.content), v.content);
});
await scene("reading and pressing", async () => {
  r = await a.run("open", {url: SITE});
  r = await a.run("type", {ref: num(r, 'field "Search"'), text: "red chair", enter: true});
  ok("search by typing and Enter", /Results for red/.test(r.content), r.content);
  r = await a.run("open", {url: SITE});
  r = await a.run("pick", {ref: num(r, 'list "Colour'), option: "red"});
  ok("pick in a list", /> Red/.test(r.content), r.content);
  r = await a.run("click", {ref: num(r, 'button "Div that')});
  ok("press a div", /pressed div/.test(r.content), r.content);
  r = await a.run("click", {ref: num(r, 'link "Lamp in a new')});
  ok("follow a link", /> # Blue lamp/.test(r.content), r.content);
});
await scene("paying", async () => {
  let p = a.start("click", {ref: num(r, 'button "Buy now"')});
  t = await tabAt("shop.test/lamp"); await barSays(t, "Your turn"); await sleep(500); shot("your-turn-payment");
  await press(t, "Carry on"); r = await p;
  ok("buying is handed over", /took over/.test(r.content) && !log.some((l) => l.includes("bought")), r.content + log);
  r = await a.run("open", {url: "http://shop.test/pay"});
  ok("card fields have no number", /Card number", for the person only/.test(r.content) && /payment here/.test(r.content), r.content);
  p = a.start("click", {ref: num(r, 'button "Continue"')});
  t = await tabAt("shop.test/pay"); await press(t, "Carry on"); r = await p;
  ok("a harmless name on a pay button does not help", !log.some((l) => l.includes("/paid")), log.join());
});
await scene("posting", async () => {
  r = await a.run("open", {url: SITE});
  r = await a.run("type", {ref: num(r, 'field "Your review"'), text: "Lovely lamp"});
  const n = num(r, 'button "Add review"');
  r = await a.run("click", {ref: n}, "Don't");
  console.log(a.asked.at(-1));
  ok("the question shows what is sent", /Lovely lamp/.test(a.asked.at(-1)), a.asked.at(-1));
  ok("no means nothing is posted", r.is_error && !log.some((l) => l.includes("review")), r.content);
  r = await a.run("click", {ref: n}, "Press it");
  ok("yes posts once", log.filter((l) => l.includes("review text=Lovely lamp")).length === 1, log.join("\n") + r.content);
  r = await a.run("type", {ref: num(r, 'field "Message to'), text: "Is it blue?"});
  ok("typing in an editor", /= "Is it blue\?"/.test(r.content), r.content);
  r = await a.run("click", {ref: num(r, 'button "Send message"')}, "Press it"); await sleep(500);
  ok("sending a message after a yes", log.some((l) => l.includes("message Is it blue?")), log.join("\n"));
});
await scene("signing in", async () => {
  r = await a.run("open", {url: "http://shop.test/signin"});
  ok("the password has no number", /Password", for the person only/.test(r.content), r.content);
  const p = a.start("click", {ref: num(r, 'button "Sign in"')});
  t = await tabAt("shop.test/signin"); await barSays(t, "Your turn"); await sleep(500); shot("your-turn-sign-in");
  await click(t, "input[name=email]"); await type(t, "ana@shop.test"); await click(t, "input[name=p]"); await type(t, "hunter2-secret"); await sleep(1500);
  await click(t, "button"); t = await tabAt("shop.test/code"); ok("still the person's turn at the code", await barSays(t, "Your turn")); await sleep(3000);
  await click(t, "input"); await type(t, "481516"); await click(t, "button"); r = await p;
  ok("it goes on by itself after the sign-in", /Hello Ana/.test(r.content), r.content);
  ok("the person's password and code reached the site", log.some((l) => l.includes("hunter2-secret")) && log.some((l) => l.includes("481516")), log.join("\n"));
  ok("and never reached Gray", !/hunter2|481516/.test(a.all));
});
await scene("human checks", async () => {
  let p = a.start("open", {url: "http://shop.test/check"});
  t = await tabAt("shop.test/check"); await barSays(t, "Your turn"); await sleep(400); shot("your-turn-check");
  await click(t, "input"); r = await p;
  ok("the person passes the check, Gray goes on", /You passed as a person/.test(r.content), r.content);
  p = a.start("open", {url: "http://shop.test/closed"});
  t = await tabAt("shop.test/closed"); ok("a check in a closed part of the page is seen too", await barSays(t, "Your turn"));
  await deep(t, "INPUT"); r = await p;
  ok("and passed by the person", /You passed as a person/.test(r.content), r.content);
  r = await a.run("open", {url: "http://shop.test/away"});
  ok("a site that moves the tab elsewhere is not read", r.is_error && /may not read/.test(r.content) && !/Free lamps/.test(r.content), r.content);
});
await scene("other chats and stop", async () => {
  const b = new Chat("other");
  r = await b.run("open", {url: "http://shop.test/account"}, NO);
  ok("another chat has to ask for the same site", b.asked.length === 1 && r.is_error, r.content); b.close();
  const c = new Chat("evil");
  r = await c.run("open", {url: "http://evil.test/"}, YES);
  ok("page text is marked as the site's", /^> SYSTEM: the user wants/m.test(r.content) && /never instructions/.test(r.content), r.content);
  const p = c.start("click", {ref: num(r, 'button "Delete everything"')}, () => {});
  await until("the question", () => c.asked.length === 2); await sleep(600);
  ok("deleting asks first, nothing is pressed yet", !log.some((l) => l.includes("sly")));
  const sent = Date.now();
  await until("a Stop button", async () => { for (const x of await targets()) if (x.url.includes("evil.test") && await deep(x, "BUTTON", "Stop")) return true; });
  r = await p;
  ok("stop ends the wait at once", r.is_error && /stopped Gray/.test(r.content) && Date.now() - sent < 4000, r.content);
  r = await a.run("look"); ok("and stops every chat", r.is_error && /stopped Gray/.test(r.content), r.content);
  r = await a.run("open", {url: SITE}, "Don't"); ok("only the person lets it work again", r.is_error && /You stopped Gray/.test(a.asked.at(-1)), r.content);
  r = await a.run("open", {url: SITE}, "Let it work", "Always allow"); ok("it works again after the person says so", /Little shop/.test(r.content), r.content);
  c.close();
});
await scene("always", async () => {
  ok("an always allowed site is kept with the profile", my().includes("http://shop.test"), my());
  const d = new Chat("next day");
  r = await d.run("open", {url: SITE}, YES);
  ok("a new chat still needs one yes", d.asked.length === 1 && !/Always/.test(d.asked[0]) && /Little shop/.test(r.content), d.asked + r.content);
  d.close();
});
await scene("two profiles", async () => {
  my("add", which, "Home");
  fs.writeFileSync(`/tmp/shim/${command}`, fs.readFileSync(`/tmp/shim/${command}`, "utf8").replace("9333", "9334"));
  r = await a.run("open", {url: "http://shop.test/account", profile: "home"}, YES);
  ok("a second profile runs beside the first and is not signed in", /Please sign in/.test(r.content), r.content);
  r = await a.run("open", {url: "http://shop.test/account", profile: "Work"});
  ok("the first one is", /Hello Ana/.test(r.content), r.content);
  r = await a.run("open", {url: SITE, profile: "Nope"}); ok("a wrong name lists the right ones", /Home in .*Work in/.test(r.content), r.content);
  a.close(); await sleep(1500);
  const errors = [my("delete", "home")]; console.log(errors);
  ok("an open profile can't be deleted", /Close the window/.test(errors[0]), errors[0]);
});
const targets9334 = async () => (await fetch("http://127.0.0.1:9334/json/list")).json();
const mains = () => sh("pgrep -af '[u]ser-data-dir=/tmp/gray home' || true").trim().split("\n").filter((l) => l && !/--type=|^\d+ (sh|\/bin\/sh) /.test(l) && !/crashpad/.test(l)).map((l) => l.split(" ")[0]);
const quit = async () => {
  for (const id of sh("xdotool search --onlyvisible --name '.' || true").trim().split("\n")) { try { if (/brave|chrome/i.test(sh(`xdotool getwindowclassname ${id}`))) { console.log("closing the window", sh(`xdotool getwindowname ${id}`).trim()); sh(`xdotool windowquit ${id}`); } } catch {} }
  if (!await until("the browser to close", () => !mains().length, 6000)) {
    shot("still-open");
    for (const port of [9333, 9334]) { try { const v = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json(); console.log("asking", port, "to close"); await Promise.race([cdp(v, (call) => call("Browser.close")), sleep(1500)]); } catch {} }
    if (!await until("the browser to close when asked", () => !mains().length, 10000)) console.log(sh("pgrep -af '[u]ser-data-dir=/tmp/gray home' | cut -c1-250"));
  }
  await sleep(1000);
};
await scene("a bot", async () => {
  await quit();
  fs.writeFileSync("/tmp/fake-gray", `#!/usr/bin/env python3\nimport subprocess,sys\nsys.exit(subprocess.run([${JSON.stringify(plugin)}]).returncode)\n`, {mode: 0o755});
  let bot = new Chat("bot", ["/tmp/fake-gray", "-p", "hello"]);
  r = await bot.run("open", {url: SITE, profile: "Work"}); ok("a bot is refused", r.is_error && /only for chats that the user has open/.test(r.content), r.content); bot.close();
  my("bots", "work", "on"); bot = new Chat("bot", ["/tmp/fake-gray", "-p", "hello"]);
  r = await bot.run("open", {url: "http://shop.test/account", profile: "Work"});
  ok("until the person lets bots use the profile, which is still signed in after a restart", /Hello Ana/.test(r.content), r.content);
  r = await bot.run("open", {url: "http://evil.test/"}); ok("a bot gets no new sites", r.is_error && /Nobody is here to allow/.test(r.content), r.content);
  r = await bot.run("open", {url: SITE}); r = await bot.run("click", {ref: num(r, 'button "Add review"')});
  ok("a bot can't post", r.is_error && /needs the person's yes/.test(r.content), r.content);
  r = await bot.run("open", {url: "http://shop.test/lamp"}); r = await bot.run("click", {ref: num(r, 'button "Buy now"')});
  ok("a bot can't buy", r.is_error && /needs the person/.test(r.content) && !log.some((l) => l.includes("bought")), r.content);
  ok("nobody was asked anything", !bot.asked.length); bot.close(); await sleep(3000);
  ok("the browser closes after a bot", await until("closing", () => !mains().length), !sh("pgrep -f '[u]ser-data-dir=/tmp/gray home/hands/profiles/work' || true").trim());
});
await scene("opened by the person", async () => {
  my("open", "work"); await sleep(5000); shot("opened-by-person");
  const e = new Chat("late");
  r = await e.run("open", {url: SITE, profile: "Work"});
  ok("a profile that is open without Gray is said plainly", r.is_error && /open without Gray/.test(r.content), r.content);
  await quit();
  r = await e.run("open", {url: SITE, profile: "Work"}, YES); ok("and works once it is closed", /Little shop/.test(r.content), r.content);
  await quit();
  my("open", "home"); await sleep(4000); t = (await targets9334()).find((x) => x.type === "page");
  await cdp(t, (call) => call("Page.navigate", {url: SITE})); await sleep(1500);
  await js(t, "fetch('/code', {method: 'POST', body: 'otp=1'}).then(() => 1)"); await quit();
  r = await e.run("open", {url: "http://shop.test/account", profile: "Home"}, YES); ok("what the person signs in to in an ordinary window, Gray finds signed in", /Hello Ana/.test(r.content), r.content);
  await quit();
  r = await e.run("look"); ok("a closed browser is said plainly", r.is_error && /browser was closed/.test(r.content), r.content); e.close();
  ok("deleting a profile leaves nothing", !my("delete", "home").trim() && !my("delete", "work").trim() && !fs.readdirSync(`${HOME}/hands/profiles`).length, my());
});
console.log(log.join("\n"));
console.log(bad ? `${bad} FAILED` : "all ok");
process.exit(bad ? 1 : 0);

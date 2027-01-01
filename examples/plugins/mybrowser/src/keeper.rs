use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Said;
use crate::cdp::Cdp;
use crate::profiles::{self, Profile, shown, site};

const TURN: Duration = Duration::from_secs(600);
const ASK: Duration = Duration::from_secs(280);
const LOAD: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(600);
const PAGE: &str = include_str!("page.js");
const STOPPED: &str =
    "The person stopped Gray in this browser. Don't try again unless they ask you to.";
const MOVED: &str = "The page changed while you were working. Look again.";
const NO_TAB: &str = "No tab is open. Use browser_open first.";

#[derive(Default)]
struct Tab {
    session: String,
    loading: bool,
    world: (String, i64),
}

#[derive(Default)]
struct Tabs {
    all: Vec<String>,
    now: Option<String>,
    turn: bool,
}

#[derive(Default)]
struct State {
    reopened: Option<HashSet<String>>,
    tabs: HashMap<String, Tab>,
    chats: HashMap<usize, Tabs>,
    stops: u64,
    go: HashSet<String>,
}

struct Keeper {
    id: String,
    called: String,
    cdp: Cdp,
    state: Mutex<State>,
}

struct Chat {
    n: usize,
    alone: bool,
    known: bool,
    stops: u64,
    sites: HashSet<String>,
    refused: HashSet<String>,
    out: TcpStream,
    asked: u64,
    answers: mpsc::Receiver<(u64, String)>,
    quit: Arc<AtomicBool>,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

impl State {
    fn heard(&mut self, said: &Value) -> bool {
        let params = &said["params"];
        let session = said["sessionId"].as_str().unwrap_or_default();
        match said["method"].as_str().unwrap_or_default() {
            "Target.targetCreated" => {
                let (id, opener) = (
                    text(&params["targetInfo"]["targetId"]),
                    params["targetInfo"]["openerId"].as_str(),
                );
                if params["targetInfo"]["type"] == "page"
                    && let Some(opener) = opener
                    && let Some(tabs) = self
                        .chats
                        .values_mut()
                        .find(|tabs| !tabs.turn && tabs.all.iter().any(|tab| tab == opener))
                {
                    tabs.all.push(id.clone());
                    tabs.now = Some(id);
                }
            }
            "Target.targetDestroyed" => {
                let id = text(&params["targetId"]);
                self.tabs.remove(&id);
                for tabs in self.chats.values_mut() {
                    tabs.all.retain(|tab| *tab != id);
                    if tabs.now.as_ref() == Some(&id) {
                        tabs.now = tabs.all.last().cloned();
                    }
                }
            }
            kind @ ("Page.frameStartedLoading" | "Page.frameStoppedLoading") => {
                let frame = text(&params["frameId"]);
                if let Some(tab) = self.tabs.get_mut(&frame) {
                    tab.loading = kind == "Page.frameStartedLoading";
                }
            }
            "Runtime.bindingCalled" if params["name"] == "graySay" => {
                match params["payload"].as_str() {
                    Some("stop") => self.stops += 1,
                    Some("go") => {
                        let tab = self.tabs.iter().find(|(_, tab)| tab.session == session);
                        if let Some((id, _)) = tab {
                            self.go.insert(id.clone());
                        }
                    }
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }
}

impl Keeper {
    fn targets(&self) -> Said<Vec<Value>> {
        let all = self.cdp.call("", "Target.getTargets", json!({}))?;
        let all = all["targetInfos"].as_array().cloned().unwrap_or_default();
        Ok(all.into_iter().filter(|t| t["type"] == "page").collect())
    }

    fn session(&self, tab: &str) -> Said<String> {
        if let Some(known) = self.state.lock().unwrap().tabs.get(tab) {
            return Ok(known.session.clone());
        }
        let made = self.cdp.call(
            "",
            "Target.attachToTarget",
            json!({"targetId": tab, "flatten": true}),
        )?;
        let session = text(&made["sessionId"]);
        let kept = Tab {
            session: session.clone(),
            ..Tab::default()
        };
        self.state.lock().unwrap().tabs.insert(tab.into(), kept);
        self.cdp.call(&session, "Page.enable", json!({}))?;
        self.cdp.call(&session, "Runtime.enable", json!({}))?;
        self.cdp.call(
            &session,
            "Runtime.addBinding",
            json!({"name": "graySay", "executionContextName": "gray"}),
        )?;
        Ok(session)
    }

    fn address(&self, tab: &str) -> Said<String> {
        let tree = self
            .cdp
            .call(&self.session(tab)?, "Page.getFrameTree", json!({}))?;
        Ok(text(&tree["frameTree"]["frame"]["url"]))
    }

    fn world(&self, tab: &str) -> Said<(String, i64)> {
        let session = self.session(tab)?;
        let tree = self.cdp.call(&session, "Page.getFrameTree", json!({}))?;
        let frame = &tree["frameTree"]["frame"];
        let loader = text(&frame["loaderId"]);
        if let Some(known) = self.state.lock().unwrap().tabs.get(tab)
            && known.world.0 == loader
        {
            return Ok((session, known.world.1));
        }
        let made = self.cdp.call(
            &session,
            "Page.createIsolatedWorld",
            json!({"frameId": frame["id"], "worldName": "gray"}),
        )?;
        let world = made["executionContextId"].as_i64().unwrap_or_default();
        self.cdp.call(
            &session,
            "Runtime.evaluate",
            json!({"expression": PAGE, "contextId": world, "returnByValue": false}),
        )?;
        if let Some(known) = self.state.lock().unwrap().tabs.get_mut(tab) {
            known.world = (loader, world);
        }
        Ok((session, world))
    }

    fn in_page(&self, tab: &str, verb: &str, args: &Value, sites: &Value) -> Said<Value> {
        self.run(tab, verb, json!({"value": args}), sites)
    }

    fn run(&self, tab: &str, verb: &str, args: Value, sites: &Value) -> Said<Value> {
        let (session, world) = self.world(tab)?;
        let said = self
            .cdp
            .call(
                &session,
                "Runtime.callFunctionOn",
                json!({"functionDeclaration": "(v, a, s) => globalThis.grayPage(v, a, s)",
                    "executionContextId": world, "returnByValue": true, "userGesture": true,
                    "arguments": [{"value": verb}, args, {"value": sites}]}),
            )
            .map_err(|why| {
                if why.contains("context") {
                    MOVED.into()
                } else {
                    why
                }
            })?;
        if let Some(why) = said["exceptionDetails"]["exception"]["description"].as_str() {
            return Err(format!("The page could not be read: {why}"));
        }
        Ok(said["result"]["value"].clone())
    }

    fn closed_roots(&self, tab: &str) -> Said<()> {
        fn find(node: &Value, found: &mut Vec<Value>) {
            for root in node["shadowRoots"].as_array().into_iter().flatten() {
                if root["shadowRootType"] == "closed" {
                    found.push(root["backendNodeId"].clone());
                }
                find(root, found);
            }
            for child in node["children"].as_array().into_iter().flatten() {
                find(child, found);
            }
        }
        let (session, world) = self.world(tab)?;
        let all = self.cdp.call(
            &session,
            "DOM.getDocument",
            json!({"depth": -1, "pierce": true}),
        )?;
        let mut found = Vec::new();
        find(&all["root"], &mut found);
        for node in found {
            let object = self.cdp.call(
                &session,
                "DOM.resolveNode",
                json!({"backendNodeId": node, "executionContextId": world}),
            );
            if let Ok(object) = object {
                let root = json!({"objectId": object["object"]["objectId"]});
                let _ = self.run(tab, "closed", root, &Value::Null);
            }
        }
        Ok(())
    }

    fn front(&self, tab: &str) -> Said<()> {
        self.cdp
            .call("", "Target.activateTarget", json!({"targetId": tab}))?;
        self.cdp
            .call(&self.session(tab)?, "Page.bringToFront", json!({}))?;
        Ok(())
    }

    fn tabs<T>(&self, chat: &Chat, change: impl FnOnce(&mut Tabs) -> T) -> T {
        change(self.state.lock().unwrap().chats.entry(chat.n).or_default())
    }

    fn check(&self, chat: &Chat) -> Said<()> {
        if self.state.lock().unwrap().stops != chat.stops {
            return Err(STOPPED.into());
        }
        if chat.quit.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        Ok(())
    }

    fn rest(&self, chat: &Chat, time: Duration) -> Said<()> {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.check(chat)?;
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn ask(&self, chat: &mut Chat, title: &str, question: &str, options: &[&str]) -> Said<String> {
        if chat.alone {
            return Ok(String::new());
        }
        chat.asked += 1;
        let row =
            json!({"ask": chat.asked, "title": title, "question": question, "options": options});
        let _ = chat.out.write_all(format!("{row}\n").as_bytes());
        let until = Instant::now() + ASK;
        while Instant::now() < until {
            self.check(chat)?;
            if let Ok((n, said)) = chat.answers.recv_timeout(Duration::from_millis(100))
                && n == chat.asked
            {
                return Ok(said);
            }
        }
        Ok(String::new())
    }

    fn allow(&self, chat: &mut Chat, address: &str) -> Said<()> {
        let Some(site) = site(address) else {
            return Err("Only plain http and https addresses can be opened.".into());
        };
        let name = shown(&site).to_string();
        if chat.refused.contains(&site) {
            return Err(format!(
                "The person said no to {name} in this chat. Don't ask again."
            ));
        }
        let profile = Profile::get(&self.id)?;
        let always = profile.sites.contains(&site);
        if chat.sites.contains(&site) || (always && (chat.known || chat.alone)) {
            chat.sites.insert(site);
            return Ok(());
        }
        if chat.alone {
            return Err(format!(
                "Nobody is here to allow {name}. The person allows it for always in a chat of their own first."
            ));
        }
        let question = format!(
            "Let Gray use {name} in {}? It can read the site and press things there, signed in as you. Opening {}",
            self.called,
            address.chars().take(300).collect::<String>()
        );
        let options: &[&str] = if always {
            &["Allow in this chat", "Don't allow"]
        } else {
            &["Allow in this chat", "Always allow", "Don't allow"]
        };
        match self.ask(chat, "Browser", &question, options)?.as_str() {
            "Allow in this chat" => {}
            "Always allow" => {
                let mut profile = Profile::get(&self.id)?;
                profile.sites.push(site.clone());
                profile.save()?;
            }
            "" => {
                return Err(format!(
                    "Nobody answered whether you may use {name}. Tell the person what you need and stop."
                ));
            }
            _ => {
                chat.refused.insert(site);
                return Err(format!("The person said no to {name}. Don't ask again."));
            }
        }
        chat.known = true;
        chat.sites.insert(site);
        Ok(())
    }

    fn loaded(&self, chat: &Chat) -> Said<()> {
        self.rest(chat, SETTLE)?;
        let until = Instant::now() + LOAD;
        while Instant::now() < until {
            let tab = self.tabs(chat, |tabs| tabs.now.clone()).ok_or(NO_TAB)?;
            self.session(&tab)?;
            let loading = |state: &State| state.tabs.get(&tab).is_none_or(|tab| tab.loading);
            if !loading(&self.state.lock().unwrap()) {
                let Ok((session, world)) = self.world(&tab) else {
                    break;
                };
                let state = self.cdp.call(
                    &session,
                    "Runtime.evaluate",
                    json!({"expression": "document.readyState", "contextId": world}),
                );
                if state.is_ok_and(|state| state["result"]["value"] == "complete") {
                    break;
                }
            }
            self.rest(chat, Duration::from_millis(150))?;
        }
        self.rest(chat, SETTLE / 2)
    }

    fn mine(&self, chat: &Chat) -> Said<(String, String)> {
        self.check(chat)?;
        let tab = self.tabs(chat, |tabs| tabs.now.clone()).ok_or(NO_TAB)?;
        let Some(site) = site(&self.address(&tab)?) else {
            return Err("This tab shows a page of the browser itself, an error, or nothing. Use browser_open.".into());
        };
        if !chat.sites.contains(&site) {
            return Err(format!(
                "The tab is now on {}, which you may not read. If it is a sign-in, use browser_hand_over. \
                 If you need that site, browser_open it and the person is asked.",
                shown(&site)
            ));
        }
        Ok((tab, site))
    }

    fn page(&self, chat: &Chat, verb: &str, args: &Value) -> Said<Value> {
        let (tab, _) = self.mine(chat)?;
        let said = self.in_page(&tab, verb, args, &json!(chat.sites))?;
        self.check(chat)?;
        if said["moved"] == true {
            return Err(MOVED.into());
        }
        if let Some(why) = said["error"].as_str() {
            return Err(why.into());
        }
        Ok(said)
    }

    fn look(&self, chat: &mut Chat, args: &Value) -> Said<String> {
        self.loaded(chat)?;
        let (tab, _) = self.mine(chat)?;
        let _ = self.closed_roots(&tab);
        self.page(chat, "bar", &json!({"show": true}))?;
        let mut said = self.page(chat, "look", args)?;
        if said["blocked"] == true {
            self.hand(chat, "check", why("check"))?;
            self.page(chat, "bar", &json!({"show": true}))?;
            said = self.page(chat, "look", args)?;
            if said["blocked"] == true {
                return Err(
                    "The site is still checking that a person is there. Tell them and stop.".into(),
                );
            }
        }
        let (at, tabs) = self.tabs(chat, |tabs| {
            let at = tabs.all.iter().position(|one| *one == tab);
            (at.unwrap_or_default() + 1, tabs.all.len())
        });
        said["tab"] = json!(at);
        said["tabs"] = json!(tabs);
        Ok(said.to_string())
    }

    fn hand(&self, chat: &mut Chat, kind: &str, why: &str) -> Said<()> {
        if chat.alone {
            return Err(format!(
                "This needs the person, and nobody is here: {why} Say so in your answer and stop."
            ));
        }
        let tab = self.tabs(chat, |tabs| tabs.now.clone()).ok_or(NO_TAB)?;
        self.front(&tab)?;
        self.state.lock().unwrap().go.remove(&tab);
        self.tabs(chat, |tabs| tabs.turn = true);
        let done = self.turn(chat, &tab, kind, why);
        self.tabs(chat, |tabs| tabs.turn = false);
        let _ = self.in_page(&tab, "bar", &json!({"show": false}), &Value::Null);
        if done? {
            return Ok(());
        }
        Err("The person has not finished their part. Tell them in the chat what is needed and stop. \
             When they say that it is done, use browser_look."
            .into())
    }

    fn turn(&self, chat: &Chat, tab: &str, kind: &str, why: &str) -> Said<bool> {
        let until = Instant::now() + TURN;
        let (mut seen, mut clear) = (false, 0);
        while Instant::now() < until {
            self.rest(chat, Duration::from_millis(500))?;
            {
                let mut state = self.state.lock().unwrap();
                if !state.tabs.contains_key(tab) {
                    return Ok(false);
                }
                if state.go.remove(tab) {
                    return Ok(true);
                }
                if state.tabs[tab].loading {
                    clear = 0;
                    continue;
                }
            }
            let _ = self.in_page(
                tab,
                "bar",
                &json!({"show": true, "turn": why}),
                &Value::Null,
            );
            let here = self.address(tab).ok().and_then(|url| site(&url));
            if matches!(kind, "payment" | "file")
                || here.is_none_or(|here| !chat.sites.contains(&here))
            {
                clear = 0;
                continue;
            }
            let _ = self.closed_roots(tab);
            match self.in_page(tab, "need", &json!({}), &json!(chat.sites)) {
                Ok(said) if said["need"].is_string() => {
                    seen = true;
                    clear = 0;
                }
                Ok(said) if said.get("need").is_some() => clear += 1,
                _ => clear = 0,
            }
            if seen && clear >= 3 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn act(&self, chat: &mut Chat, verb: &str, args: &Value) -> Said<String> {
        let mut said = self.page(chat, verb, args)?;
        for _ in 0..2 {
            let Some(label) = said["confirm"].as_str().map(String::from) else {
                break;
            };
            let filled = text(&said["text"]);
            if chat.alone {
                return Err(format!(
                    "Pressing \"{label}\" needs the person's yes, and nobody is here. Say so in your answer and stop."
                ));
            }
            let (tab, site) = self.mine(chat)?;
            self.front(&tab)?;
            let mut question = format!("Press \"{label}\" on {} in {}?", shown(&site), self.called);
            if !filled.is_empty() {
                question.push_str(&format!(" What is filled in: {filled}"));
            }
            if self.ask(chat, "Browser", &question, &["Press it", "Don't"])? != "Press it" {
                return Err(format!(
                    "The person did not agree to pressing \"{label}\". Don't try another way. Ask them in the chat."
                ));
            }
            let mut args = args.clone();
            args["sure"] = json!(label);
            args["text_sure"] = json!(filled);
            said = self.page(chat, verb, &args)?;
        }
        if said["confirm"].is_string() {
            return Err("The page keeps changing what it wants pressed. Look again.".into());
        }
        if let Some(kind) = said["person"].as_str() {
            self.hand(chat, kind, why(kind))?;
            return self.after(chat);
        }
        if let Some(url) = said["go"].as_str() {
            return self.open(chat, url, true);
        }
        self.look(chat, &json!({}))
    }

    fn after(&self, chat: &mut Chat) -> Said<String> {
        let page = self.look(chat, &json!({}))?;
        Ok(format!(
            "The person took over and is done. Check what happened before you go on.\n{page}"
        ))
    }

    fn open(&self, chat: &mut Chat, url: &str, here: bool) -> Said<String> {
        let address = if url.contains("://") {
            url.to_string()
        } else {
            format!("https://{url}")
        };
        self.allow(chat, &address)?;
        let now = self.tabs(chat, |tabs| tabs.now.clone()).filter(|_| here);
        let tab = match now {
            Some(tab) => tab,
            None => {
                let used: Vec<String> = {
                    let state = self.state.lock().unwrap();
                    state
                        .chats
                        .values()
                        .flat_map(|tabs| tabs.all.clone())
                        .collect()
                };
                let empty = self.targets()?.into_iter().find(|target| {
                    target["url"] == "about:blank"
                        && !used.iter().any(|tab| target["targetId"] == tab.as_str())
                });
                let tab = match empty {
                    Some(target) => text(&target["targetId"]),
                    None => {
                        let made = self.cdp.call(
                            "",
                            "Target.createTarget",
                            json!({"url": "about:blank", "background": true}),
                        )?;
                        text(&made["targetId"])
                    }
                };
                self.tabs(chat, |tabs| {
                    tabs.all.push(tab.clone());
                    tabs.now = Some(tab.clone());
                });
                tab
            }
        };
        let session = self.session(&tab)?;
        let went = self
            .cdp
            .call(&session, "Page.navigate", json!({"url": address}))?;
        if let Some(why) = went["errorText"].as_str().filter(|why| !why.is_empty()) {
            return Err(format!("The page could not be opened: {why}"));
        }
        self.look(chat, &json!({}))
    }

    fn serve(&self, chat: &mut Chat, verb: &str, args: &Value) -> Said<String> {
        let stops = self.state.lock().unwrap().stops;
        if stops != chat.stops {
            chat.sites.clear();
            chat.known = false;
            if verb != "open" || chat.alone {
                return Err(STOPPED.into());
            }
            let before = std::mem::replace(&mut chat.stops, stops);
            let question = format!(
                "You stopped Gray in {}. Let it work there again?",
                self.called
            );
            if self.ask(chat, "Browser", &question, &["Let it work", "Don't"])? != "Let it work" {
                chat.stops = before;
                return Err(STOPPED.into());
            }
        }
        match verb {
            "open" => self.open(chat, &text(&args["url"]), false),
            "look" => {
                if let Some(n) = args["tab"].as_u64() {
                    self.tabs(chat, |tabs| {
                        let tab = (n as usize).checked_sub(1).and_then(|n| tabs.all.get(n));
                        tabs.now = Some(
                            tab.cloned()
                                .ok_or(format!("You have {} tabs.", tabs.all.len()))?,
                        );
                        Ok::<(), String>(())
                    })?;
                }
                self.look(chat, args)
            }
            "click" | "type" | "pick" | "scroll" => self.act(chat, verb, args),
            "hand_over" => {
                let why: String = text(&args["why"]).chars().take(200).collect();
                let why = if why.is_empty() {
                    "Gray needs you here.".into()
                } else {
                    why
                };
                self.hand(chat, "sign-in", &why)?;
                self.after(chat)
            }
            "close" => {
                if let Some(tab) = self.tabs(chat, |tabs| tabs.now.clone()) {
                    self.cdp
                        .call("", "Target.closeTarget", json!({"targetId": tab}))?;
                }
                Ok("Closed.".into())
            }
            _ => Err(format!("There is no {verb}.")),
        }
    }

    fn remember(&self, alone: bool) {
        if self.state.lock().unwrap().reopened.is_some() {
            return;
        }
        let tabs = self.targets().unwrap_or_default();
        let tabs = tabs.iter().filter(|_| alone);
        let tabs = tabs.map(|tab| text(&tab["targetId"])).collect();
        self.state.lock().unwrap().reopened.get_or_insert(tabs);
    }

    fn leave(&self, n: usize, alone: bool) {
        let tabs = self
            .state
            .lock()
            .unwrap()
            .chats
            .remove(&n)
            .unwrap_or_default();
        for tab in &tabs.all {
            if alone {
                let _ = self
                    .cdp
                    .call("", "Target.closeTarget", json!({"targetId": tab}));
            } else {
                let _ = self.in_page(tab, "bar", &json!({"show": false}), &Value::Null);
            }
        }
        let others = !self.state.lock().unwrap().chats.is_empty();
        let empty = |target: &Value| {
            let url = target["url"].as_str().unwrap_or_default();
            url == "about:blank" || url.contains("newtab") || url.contains("new-tab")
        };
        let reopened = self.state.lock().unwrap().reopened.clone();
        let reopened = reopened.unwrap_or_default();
        let empty = |target: &Value| {
            empty(target) || alone && reopened.contains(&text(&target["targetId"]))
        };
        let left = self.targets().unwrap_or_default();
        let left = left.iter().filter(|target| {
            !alone
                || !tabs
                    .all
                    .iter()
                    .any(|tab| target["targetId"] == tab.as_str())
        });
        if !others && left.into_iter().all(empty) {
            let _ = self.cdp.call("", "Browser.close", json!({}));
        }
    }
}

fn why(kind: &str) -> &'static str {
    match kind {
        "check" => "The site wants to know that you are a person.",
        "payment" => "A payment is yours to make. Check it, then pay or leave it.",
        "file" => "Choose the file yourself.",
        _ => "Sign in, or type the code it asks for.",
    }
}

fn same(one: &str, other: &str) -> bool {
    let differs = one
        .bytes()
        .zip(other.bytes())
        .fold(0, |sum, (a, b)| sum | (a ^ b));
    one.len() == other.len() && differs == 0
}

fn talk(keeper: &Arc<Keeper>, stream: &TcpStream, n: usize, key: &str) -> std::io::Result<()> {
    let mut rows = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    rows.by_ref().take(1000).read_line(&mut first)?;
    let first: Value = serde_json::from_str(&first).unwrap_or_default();
    if !same(first["key"].as_str().unwrap_or_default(), key) {
        return Ok(());
    }
    let alone = first["alone"] == true;
    let (answer, answers) = mpsc::channel();
    let quit = Arc::new(AtomicBool::new(false));
    let chat = Arc::new(Mutex::new(Chat {
        n,
        alone,
        known: false,
        stops: keeper.state.lock().unwrap().stops,
        sites: HashSet::new(),
        refused: HashSet::new(),
        out: stream.try_clone()?,
        asked: 0,
        answers,
        quit: quit.clone(),
    }));
    keeper.state.lock().unwrap().chats.entry(n).or_default();
    for row in rows.lines() {
        let Ok(said) = row.map(|row| serde_json::from_str::<Value>(&row).unwrap_or_default())
        else {
            break;
        };
        if said.get("cancel").is_some() {
            quit.store(true, Ordering::Relaxed);
        } else if let Some(n) = said["answer"].as_u64() {
            let _ = answer.send((n, text(&said["said"])));
        } else if let Some(verb) = said["verb"].as_str() {
            let (keeper, chat, verb) = (keeper.clone(), chat.clone(), verb.to_string());
            std::thread::spawn(move || {
                let mut chat = chat.lock().unwrap();
                chat.quit.store(false, Ordering::Relaxed);
                let row = match keeper.serve(&mut chat, &verb, &said["args"]) {
                    Ok(text) => json!({"id": said["id"], "text": text}),
                    Err(why) => json!({"id": said["id"], "error": why}),
                };
                keeper.remember(chat.alone);
                let _ = chat.out.write_all(format!("{row}\n").as_bytes());
            });
        }
    }
    quit.store(true, Ordering::Relaxed);
    drop(chat.lock());
    keeper.leave(n, alone);
    Ok(())
}

pub fn run(id: &str) -> Said<()> {
    let profile = Profile::get(id)?;
    let Some(_lock) = profile.claim() else {
        return Ok(());
    };
    let door = profile.door();
    let _ = std::fs::remove_file(&door);
    let failed = |why: String| {
        let _ = profiles::put(&door, &json!({"error": why}).to_string());
        why
    };
    let said = |e: std::io::Error| e.to_string();
    let mut random = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut random))
        .map_err(said)?;
    let key: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let (events, heard) = mpsc::channel();
    let cdp = Cdp::start(&profile.program, &profile.data(), move |event| {
        let _ = events.send(event);
    })
    .map_err(|e| failed(format!("{} could not start: {e}", profile.browser)))?;
    if cdp.call("", "Browser.getVersion", json!({})).is_err() {
        return Err(failed(format!(
            "{} is open without Gray, or could not start. Ask the person to close its window, then try again.",
            profile.called()
        )));
    }
    let keeper = Arc::new(Keeper {
        id: id.into(),
        called: profile.called(),
        cdp,
        state: Mutex::default(),
    });
    {
        let (keeper, door) = (keeper.clone(), door.clone());
        std::thread::spawn(move || {
            while let Ok(Some(event)) = heard.recv() {
                keeper.state.lock().unwrap().heard(&event);
            }
            let _ = std::fs::remove_file(door);
            std::process::exit(0);
        });
    }
    keeper
        .cdp
        .call("", "Target.setDiscoverTargets", json!({"discover": true}))
        .map_err(failed)?;
    let server = TcpListener::bind(("127.0.0.1", 0)).map_err(said)?;
    let port = server.local_addr().map_err(said)?.port();
    profiles::put(&door, &json!({"port": port, "key": key}).to_string()).map_err(said)?;
    for (n, stream) in server.incoming().flatten().enumerate() {
        let (keeper, key) = (keeper.clone(), key.clone());
        std::thread::spawn(move || {
            let _ = talk(&keeper, &stream, n, &key);
        });
    }
    Ok(())
}

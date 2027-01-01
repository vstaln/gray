#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const GRAY: &str = env!("CARGO_BIN_EXE_gray");
const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/plugins/mybots/gray-mybots"
);

/// The plugin as Gray runs it: one line of JSON in, one line out.
struct Talk(Child, ChildStdin, BufReader<ChildStdout>, f64);

impl Talk {
    fn start(home: &Path, words: &[&str]) -> Self {
        let mut child = Command::new(PLUGIN)
            .args(words)
            .env("GRAY_HOME", home)
            .env("GRAY_BIN", home.join("gray"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Self(child, to, BufReader::new(from), 1.)
    }

    fn ask(&mut self, line: Value) -> Value {
        writeln!(self.1, "{line}").unwrap();
        let mut said = String::new();
        self.2.read_line(&mut said).unwrap();
        serde_json::from_str(&said).unwrap()
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let params = json!({"name": tool, "args": args});
        let said = self.ask(json!({"id": 1, "method": "tool/call", "params": params}));
        said["result"].clone()
    }

    /// Draws the page one second later, after the given events.
    fn frame(&mut self, events: Value) -> Vec<Value> {
        self.3 += 1.;
        let said = self.ask(
            json!({"width": 1000, "height": 800, "time": self.3, "dark": true,
            "still": false, "focused": true, "events": events}),
        );
        said["draw"].as_array().unwrap().clone()
    }

    fn click(&mut self, x: f64, y: f64) -> Vec<Value> {
        self.frame(json!([{"mouse": "down", "x": x, "y": y, "button": "left"}]));
        self.frame(json!([]))
    }

    fn press(&mut self, label: &str) -> Vec<Value> {
        let drawn = self.frame(json!([]));
        let (x, y) = text(&drawn, label).unwrap_or_else(|| panic!("{label} is not drawn"));
        self.click(x, y + 4.)
    }

    fn type_text(&mut self, text: &str) {
        let keys = text
            .chars()
            .map(|c| json!({"key": c.to_string(), "text": c.to_string(), "down": true}));
        let keys: Vec<Value> = keys.collect();
        self.frame(json!(keys));
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn text(drawn: &[Value], said: &str) -> Option<(f64, f64)> {
    let found = drawn.iter().find(|s| s[0] == "text" && s[5] == said)?;
    Some((found[1].as_f64()?, found[2].as_f64()?))
}

fn bot(home: &Path, id: &str) -> Value {
    let file = home.join("mybots").join(id).join("bot.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

#[test]
fn a_chat_makes_and_restyles_bots() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut chat = Talk::start(home, &[]);
    let made = json!({"name": "Scout", "job": "Reads the news", "form": "arch", "color": "cobalt"});
    let said = chat.call("bot_make", made);
    assert_eq!(said["content"], "Made Scout (scout).");
    let again = chat.call("bot_make", json!({"name": "Scout"}));
    assert_eq!(again["content"], "Made Scout (scout-2).");

    let file = home.join("mybots/scout/bot.json");
    let mut kept = bot(home, "scout");
    assert_eq!(kept["look"]["color"], "#3559b8");
    kept["memory"] = json!("somebody else's");
    fs::write(&file, kept.to_string()).unwrap();

    let change = json!({"bot": "scout", "top": "crane", "color": "#A05CFF"});
    assert!(chat.call("bot_change", change)["is_error"].is_null());
    let now = bot(home, "scout");
    assert_eq!(now["look"]["top"], "crane");
    assert_eq!(now["look"]["color"], "#a05cff");
    assert_eq!(now["look"]["form"], "arch", "what was not named stays");
    assert_eq!(now["memory"], "somebody else's", "unknown keys stay");

    let own = json!([{"shape": "block", "at": [0, 0, 30], "size": [70, 30, 60]},
        {"shape": "disc", "at": [0, -15, 35], "size": [30, 20, 30], "cut": true}]);
    let own = json!({"bot": "Scout", "parts": own.to_string()});
    assert!(chat.call("bot_change", own)["is_error"].is_null());
    assert_eq!(bot(home, "scout")["look"]["form"], "own");
    chat.call("bot_change", json!({"bot": "scout", "form": "drum"}));
    let renamed = chat.call("bot_change", json!({"bot": "scout", "name": "Ranger"}));
    assert_eq!(renamed["content"], "Changed Ranger: name.");
    assert_eq!(bot(home, "scout")["name"], "Ranger");
    chat.call("bot_change", json!({"bot": "ranger", "name": "Scout"}));
    let look = &bot(home, "scout")["look"];
    assert!(look["parts"].is_null(), "{look}");

    for wrong in [
        json!({"bot": "nobody", "top": "crane"}),
        json!({"bot": "scout", "top": "crown"}),
        json!({"bot": "scout", "color": "url(x)"}),
        json!({"bot": "scout", "parts": "[{\"shape\": \"block\"}]"}),
        json!({"bot": "scout", "parts": "[{\"shape\": \"/etc/passwd\"}]"}),
        json!({"bot": "scout", "parts": "not json"}),
    ] {
        let before = bot(home, "scout");
        let said = chat.call("bot_change", wrong.clone());
        assert_eq!(said["is_error"], true, "{wrong}");
        assert_eq!(bot(home, "scout"), before, "{wrong}");
    }
}

#[test]
fn the_page_makes_names_restyles_and_removes_a_bot() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut page = Talk::start(home, &["live"]);
    page.press("New bot");
    let dirs = || {
        let all = fs::read_dir(home.join("mybots")).unwrap();
        let names = all.map(|d| d.unwrap().file_name().into_string().unwrap());
        names.filter(|n| !n.starts_with('.')).collect::<Vec<_>>()
    };
    let id = dirs().pop().unwrap();
    let drawn = page.press("Top");
    assert!(text(&drawn, "Crane").is_some());
    page.press("Crane");
    assert_eq!(bot(home, &id)["look"]["top"], "crane");
    page.press("Horn");
    page.press("Undo");
    assert_eq!(bot(home, &id)["look"]["top"], "crane");

    page.press("Add what this bot does");
    page.type_text("Waters plants");
    page.frame(json!([{"key": "enter", "down": true}]));
    assert_eq!(bot(home, &id)["job"], "Waters plants");

    page.press("Remove");
    assert_eq!(dirs().len(), 1, "asks first");
    page.press("Sure?");
    assert!(dirs().is_empty());
    assert_eq!(
        fs::read_dir(home.join("mybots/.removed")).unwrap().count(),
        1
    );
    let drawn = page.frame(json!([]));
    assert!(text(&drawn, "Make your first bot").is_some());
}

#[test]
fn asking_the_ai_changes_the_look_and_a_bad_answer_does_not() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let gray = home.join("gray");
    let answers = |said: &str| {
        let text = format!("#!/bin/sh\ncat > \"$GRAY_HOME/asked\"\necho '{said}'\n");
        fs::write(home.join("gray.new"), text).unwrap();
        fs::set_permissions(home.join("gray.new"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(home.join("gray.new"), &gray).unwrap();
    };
    Talk::start(home, &[]).call("bot_make", json!({"name": "Scout", "form": "ball"}));
    let mut page = Talk::start(home, &["live"]);
    let wish = |page: &mut Talk, said: &str, until: &str| {
        answers(said);
        page.press("Describe a look: a lighthouse, a heavy toaster");
        page.type_text("a red star");
        page.press("Ask AI");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let drawn = page.frame(json!([]));
            let mut texts = drawn.iter().filter(|s| s[0] == "text");
            if texts.any(|s| s[5].as_str().unwrap().starts_with(until)) {
                return;
            }
            assert!(Instant::now() < deadline, "no {until}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let good = r##"Sure: {"form": "ring", "color": "#ff0000"}"##;
    wish(&mut page, good, "Done.");
    assert_eq!(bot(home, "scout")["look"]["form"], "ring");
    let asked = fs::read_to_string(home.join("asked")).unwrap();
    assert!(asked.contains("The person asked: a red star"), "{asked}");
    page.press("Undo");
    assert_eq!(bot(home, "scout")["look"]["form"], "ball");

    wish(
        &mut page,
        r#"{"form": "spaceship"}"#,
        "The drawing could not",
    );
    wish(&mut page, "I cannot do that.", "That did not work");
    assert_eq!(bot(home, "scout")["look"]["form"], "ball");
}

#[test]
fn the_bots_plugin_installs_as_a_page() {
    let home = tempfile::tempdir().unwrap();
    let gray = |args: &[&str]| {
        let mut run = Command::new(GRAY);
        let said = run.args(args).env("GRAY_HOME", home.path()).output();
        let said = said.unwrap();
        assert!(said.status.success(), "{args:?}: {said:?}");
        String::from_utf8(said.stdout).unwrap()
    };
    gray(&["plugin", "install", "--yes", PLUGIN]);
    let manifest: Value = serde_json::from_str(&gray(&["mybots", "manifest"])).unwrap();
    assert_eq!(manifest["pages"][0]["title"], "My bots");
    assert_eq!(manifest["capabilities"], json!([]));
    let page: Value = serde_json::from_str(&gray(&["mybots", "page"])).unwrap();
    assert_eq!(page["live"]["fill"], true);
}

#[test]
fn jobs_look_different_and_the_page_rests() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut chat = Talk::start(home, &[]);
    let jobs = [
        "Watches prices",
        "Answers mail",
        "Builds the app",
        "Plans my week",
    ];
    let mut forms = Vec::new();
    for (i, job) in jobs.iter().enumerate() {
        chat.call("bot_make", json!({"name": format!("b{i}"), "job": job}));
        forms.push(bot(home, &format!("b{i}"))["look"]["form"].to_string());
    }
    forms.sort();
    forms.dedup();
    assert_eq!(forms.len(), jobs.len(), "{forms:?}");

    // A bot from before they were concrete keeps its color and everything else.
    let old = json!({"name": "Old", "job": "", "made": "2026", "memory": 1,
        "look": {"body": "cat", "hat": "crown", "color": "#123456"}});
    fs::create_dir(home.join("mybots/old")).unwrap();
    fs::write(home.join("mybots/old/bot.json"), old.to_string()).unwrap();
    let said = chat.call("bot_list", json!({}));
    assert!(said["content"].as_str().unwrap().contains("#123456"));

    // A shape whose faces are cut in two by the sorting, which once stopped the page.
    let cut =
        json!({"name": "Cut", "form": "hopper", "mark": "eye", "top": "none", "foot": "legs"});
    chat.call("bot_make", cut);

    let mut page = Talk::start(home, &["live"]);
    let mut fps = Vec::new();
    for i in 0..400 {
        let ask = json!({"width": 1000, "height": 800, "time": f64::from(i) / 30., "dark": true,
            "still": false, "focused": true, "events": []});
        fps.push(page.ask(ask)["fps"].as_f64().unwrap());
    }
    assert_eq!(fps[5], 30., "it turns when the page opens");
    assert_eq!(fps[399], 1., "and then stands still");
}

#[test]
fn bots_can_change_to_thread_and_back() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let mut chat = Talk::start(home, &[]);
    for name in ["One", "Two"] {
        let made = json!({"name": name, "form": "arch", "mark": "door", "color": "brick"});
        chat.call("bot_make", made);
    }
    let before = bot(home, "one")["look"].clone();
    let said = chat.call("bot_change", json!({"bot": "all", "style": "thread"}));
    assert_eq!(said["content"], "Changed 2 bots: style.");
    for id in ["one", "two"] {
        assert_eq!(bot(home, id)["look"]["style"], "thread");
        assert_eq!(bot(home, id)["look"]["room"], "slate");
    }
    let said = chat.call("bot_change", json!({"bot": "all", "form": "disc"}));
    assert_eq!(
        said["is_error"], true,
        "only the style and the room, for all"
    );
    chat.call("bot_make", json!({"name": "Three", "job": "Answers mail"}));
    assert_eq!(
        bot(home, "three")["look"]["style"],
        "thread",
        "a new one goes along"
    );

    let own = json!([{"shape": "hoop", "name": "a", "at": [0, 0, 10], "size": 20},
        {"shape": "hoop", "name": "b", "at": [0, 0, 90], "size": 8},
        {"shape": "threads", "from": "a", "to": "b", "twist": 90}]);
    let own = json!({"bot": "two", "strung": own.to_string()});
    assert!(chat.call("bot_change", own)["is_error"].is_null());
    let loose = json!([{"shape": "threads", "from": "a", "to": "b"}]).to_string();
    let said = chat.call("bot_change", json!({"bot": "two", "strung": loose}));
    assert_eq!(
        said["is_error"], true,
        "threads need something to hold them"
    );

    let mut page = Talk::start(home, &["live"]);
    let lines = |drawn: &[Value]| drawn.iter().filter(|s| s[0] == "line").count();
    assert!(lines(&page.frame(json!([]))) > 300);

    chat.call("bot_change", json!({"bot": "one", "style": "concrete"}));
    let mut after = bot(home, "one")["look"].clone();
    after.as_object_mut().unwrap().remove("style");
    assert_eq!(after, before, "nothing is lost on the way");
}

/// Every shape the page offers, built and drawn. It works them out on all cores.
#[test]
fn every_shape_can_be_drawn() {
    const EACH: &str = r#"
import importlib.machinery, importlib.util, itertools, json, sys
sys.dont_write_bytecode = True
load = importlib.machinery.SourceFileLoader("mybots", sys.argv[1])
bots = importlib.util.module_from_spec(importlib.util.spec_from_loader("mybots", load))
load.exec_module(bots)
keys = ("form", "mark", "top", "foot")
every = list(itertools.product(*(bots.CHOICES[key] for key in keys)))
broken = []
for shape in every[int(sys.argv[2])::int(sys.argv[3])]:
    look = dict(zip(keys, shape), room="yard", color="\x23c2492e")
    try:
        json.loads("[" + bots.standing(json.dumps(look), False, 0, 0, 90, 90, 9, -28, True) + "]")
    except Exception as e:
        broken.append((shape, repr(e)))
print(len(every), len(broken), broken[:5])
"#;
    let home = tempfile::tempdir().unwrap();
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    let parts: Vec<Child> = (0..cores)
        .map(|i| {
            Command::new("python3")
                .args(["-c", EACH, PLUGIN, &i.to_string(), &cores.to_string()])
                .env("GRAY_HOME", home.path())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for part in parts {
        let said = part.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&said.stdout);
        assert!(said.starts_with("4608 0 "), "{said}");
    }
}

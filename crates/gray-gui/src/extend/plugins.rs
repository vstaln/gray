use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::agents::follow::last_line;
use crate::chat::model::text_of;
use crate::config::actions::texts;
use crate::config::prefs::{gray_home, read_object, write_object};
use crate::extend::{bots, skills};
use crate::system::engine;

const LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Pick,
    Text,
    Number,
    Timer,
}

pub struct Choices {
    pub field: Field,
    pub key: String,
    pub label: String,
    pub choices: Vec<Value>,
    pub value: Value,
    pub unit: String,
}

pub fn amount(value: &Value, unit: &str) -> Option<u32> {
    let number = value.as_str()?.strip_suffix(unit)?.trim();
    number.parse().ok().filter(|n| (1..=9999).contains(n))
}

impl Choices {
    pub fn off(&self) -> bool {
        self.field == Field::Timer && self.choices.first() == Some(&self.value)
    }

    pub fn number(&self) -> Option<u32> {
        amount(&self.value, &self.unit).or_else(|| {
            let middle = self.choices.get(self.choices.len() / 2)?;
            amount(middle, &self.unit)
        })
    }
}

pub struct Plugin {
    pub name: String,
    pub title: String,
    pub enabled: bool,
    pub models: bool,
    pub options: Vec<Choices>,
    pub asks: Vec<String>,
    pub newer: bool,
    pub vouched: bool,
    pub parted: bool,
}

pub struct Part {
    pub name: String,
    pub title: String,
    pub about: String,
    pub on: bool,
}

pub struct Offer {
    pub name: String,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub trusted: bool,
    pub owned: bool,
    pub made: Option<String>,
    pub words: String,
}

impl Offer {
    pub fn found(&self, find: &str) -> Option<usize> {
        let title = self.title.to_lowercase();
        let all = |text: &str| find.split_whitespace().all(|w| text.contains(w));
        let ranks = [
            title.starts_with(find),
            all(&title),
            all(&self.summary.to_lowercase()),
            all(&self.words),
        ];
        ranks.iter().position(|hit| *hit)
    }
}

pub struct Details {
    pub name: String,
    pub version: String,
    pub maker: Option<String>,
    pub checked: Option<String>,
    pub license: String,
    pub when: String,
    pub source: Option<String>,
    pub needs: Vec<String>,
    pub commands: Vec<String>,
    pub parts: Vec<(String, String)>,
}

pub fn details(name: &str) -> Details {
    if let Some(other) = skills::details(name).or_else(|| bots::details(name)) {
        return other;
    }
    let entry = index()[name].take();
    let parts = entry["parts"].as_array().into_iter().flatten();
    let source = entry["source"]["url"].as_str();
    let source = source.and_then(|url| url.split_once("/releases/"));
    Details {
        name: name.to_string(),
        version: text_of(&entry, "version"),
        maker: maker(&entry),
        checked: checked(&entry),
        license: String::new(),
        when: String::new(),
        source: source.map(|(repo, _)| repo.to_string()),
        needs: texts(&entry["requires_plugins"])
            .iter()
            .map(|n| titled(n))
            .collect(),
        commands: texts(&entry["commands"]),
        parts: parts
            .map(|p| (readable(&text_of(p, "name")), text_of(p, "description")))
            .collect(),
    }
}

fn vouched(entry: &Value) -> bool {
    entry["official"] == true || entry["verified"] == true
}

fn maker(entry: &Value) -> Option<String> {
    let outside = entry.is_object() && entry["official"] != true;
    outside.then(|| match text_of(entry, "author") {
        name if name.is_empty() => "someone outside Gray".into(),
        name => name,
    })
}

fn checked(entry: &Value) -> Option<String> {
    maker(entry)?;
    Some(match entry["checked_version"].as_str() {
        _ if vouched(entry) => "This version".into(),
        Some(older) => format!("Only version {older}, not this one"),
        None => "Not checked".into(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Themes,
    Intro,
    Bots,
    Notify,
    Skills,
    Spend,
    Subagents,
    Browser,
    Remote,
}

impl Owner {
    const ALL: [Owner; 9] = [
        Owner::Themes,
        Owner::Intro,
        Owner::Bots,
        Owner::Notify,
        Owner::Skills,
        Owner::Spend,
        Owner::Subagents,
        Owner::Browser,
        Owner::Remote,
    ];

    fn rule(self) -> (&'static str, Option<&'static str>, bool) {
        match self {
            Self::Themes => ("essentials", Some("themes"), true),
            Self::Intro => ("essentials", Some("intro"), true),
            Self::Notify => ("essentials", Some("notify"), true),
            Self::Skills => ("essentials", Some("skills"), true),
            Self::Bots => ("bots", None, true),
            Self::Spend => ("stats", Some("spend"), false),
            Self::Subagents => ("subagents", None, true),
            Self::Browser => ("browser", None, false),
            Self::Remote => ("remote", None, false),
        }
    }

    pub fn plugin(self) -> &'static str {
        self.rule().0
    }
}

type Owned = Vec<(Owner, bool)>;

static OWNED: LazyLock<std::sync::Mutex<Option<Owned>>> =
    LazyLock::new(|| std::sync::Mutex::new(None));

fn owned_list() -> Vec<(Owner, bool)> {
    let dir = gray_home().join("plugins");
    let lock = object(&dir.join("lock.json"));
    let overrides = object(&dir.join("parts.json"));
    Owner::ALL
        .into_iter()
        .map(|owner| {
            let (plugin, part, fresh) = owner.rule();
            let entry = lock["plugins"].get(plugin);
            let said = part.and_then(|p| overrides.get(plugin)?.get(p)?.as_bool());
            let on = match entry {
                None if fresh => false,
                None => said.unwrap_or(true),
                Some(entry) if entry["enabled"] == false => false,
                Some(_) => match part {
                    None => true,
                    Some(part) => match said {
                        Some(on) => on,
                        None => {
                            let manifest = object(&dir.join(format!("{plugin}-manifest.json")));
                            let listed = manifest["parts"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .find(|p| p["name"] == part);
                            listed.is_none_or(|p| {
                                p["enabled"]
                                    .as_bool()
                                    .or_else(|| p["default"].as_bool())
                                    .unwrap_or(true)
                            })
                        }
                    },
                },
            };
            (owner, on)
        })
        .collect()
}

pub fn refresh_owned() {
    let all = owned_list();
    *OWNED.lock().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

pub fn owned(owner: Owner) -> bool {
    let mut held = OWNED.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_none() {
        *held = Some(owned_list());
    }
    held.as_ref()
        .and_then(|all| all.iter().find(|(o, _)| *o == owner).map(|(_, on)| *on))
        .unwrap_or(true)
}

pub static CATALOG: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/plugins.json")).unwrap_or(Value::Null)
});

const KIND: &str = "life";

fn stem(name: &str) -> &str {
    name.strip_suffix("-sub").unwrap_or(name)
}

fn known(name: &str) -> &'static Value {
    if let Some(id) = name.strip_prefix(skills::KIND) {
        return &CATALOG["skills"][id];
    }
    let all = &CATALOG["plugins"];
    match all.get(name) {
        Some(entry) => entry,
        None => &all[stem(name)],
    }
}

pub fn paint(name: &str) -> [u32; 2] {
    let kind = known(name)["category"].as_str().unwrap_or(KIND);
    let kind = if name.is_empty() { "" } else { kind };
    let all = CATALOG["categories"].as_array().into_iter().flatten();
    let kind = all.into_iter().find(|c| c["id"] == kind);
    [("body", 0x8a8780), ("ground", 0xd9d5cc)].map(|(part, raw)| {
        kind.and_then(|k| u32::from_str_radix(k[part].as_str()?, 16).ok())
            .unwrap_or(raw)
    })
}

pub fn drawing(name: &str) -> Option<&'static str> {
    known(name)["icon"].as_str()
}

pub fn titled(name: &str) -> String {
    known(name)["title"]
        .as_str()
        .map_or_else(|| readable(name), Into::into)
}

fn version(text: &Value) -> Vec<u64> {
    let text = text.as_str().unwrap_or_default();
    text.split(['.', '-', '+'])
        .map_while(|part| part.parse().ok())
        .collect()
}

fn index() -> Value {
    let cache = gray_home().join("plugins").join("hub-index-cache.json");
    object(&cache)["index"]["plugins"].take()
}

pub fn categories() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATALOG["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["id"].as_str()?, c["title"].as_str()?)))
}

pub fn offers() -> Vec<Offer> {
    let index = index();
    let listed: Vec<String> = match index.as_object() {
        Some(all) => all
            .iter()
            .filter(|(_, e)| e["superseded_by"].as_array().is_none_or(|s| s.is_empty()))
            .filter(|(name, _)| known(name)["listed"] != false)
            .map(|(name, _)| name.clone())
            .collect(),
        None => CATALOG["plugins"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, e)| e["listed"] != false)
            .map(|(name, _)| name.clone())
            .collect(),
    };
    let mut out: Vec<Offer> = listed
        .into_iter()
        .map(|name| {
            let known = known(&name);
            let summary = known["summary"]
                .as_str()
                .or(index[&name]["description"].as_str());
            let mut words = vec![name.clone(), titled(&name)];
            words.extend(summary.map(String::from));
            words.push(text_of(&index[&name], "description"));
            words.extend(texts(&index[&name]["commands"]));
            let parts = index[&name]["parts"].as_array().into_iter().flatten();
            for part in parts {
                words.extend([text_of(part, "name"), text_of(part, "description")]);
            }
            Offer {
                trusted: index.is_null() || vouched(&index[&name]),
                owned: false,
                made: maker(&index[&name]).map(|maker| {
                    let checked = match vouched(&index[&name]) {
                        true => "checked",
                        false => "not checked",
                    };
                    format!("By {maker}, {checked} by Gray")
                }),
                title: titled(&name),
                summary: summary.unwrap_or_default().to_string(),
                category: known["category"].as_str().unwrap_or(KIND).to_string(),
                words: words.join(" ").to_lowercase(),
                name,
            }
        })
        .collect();
    let picks = CATALOG["picks"].as_array();
    let pick = |name: &str| picks.and_then(|all| all.iter().position(|p| p == name));
    out.sort_by_key(|o| (pick(&o.name).unwrap_or(usize::MAX), o.title.to_lowercase()));
    out
}

pub fn summary(name: &str) -> &'static str {
    known(name)["summary"].as_str().unwrap_or_default()
}

pub fn covers(installed: &str, offered: &str) -> bool {
    stem(installed) == offered
}

pub fn power(id: &str) -> &str {
    match id {
        "host.turn" => "Run Gray with your model and your usage",
        "host.ask" => "Ask you questions while it works",
        "host.say" => "Post messages in the chat and send notifications",
        "host.links" => "Turn text in the chat into links",
        "host.restart" => "Restart Gray",
        "host.sessions" => "See which chats are running",
        "session.read" => "Read the chat",
        "session.write" => "Name the chat",
        "composer.ghost" => "Suggest text while you type",
        "plugins.manage" => "Install other plugins",
        "tool.override" => "Replace Gray's built-in tools",
        "widget.override" => "Show a panel above the message box",
        "provider.credentials" => "Add models and use the keys you saved for them",
        "shell.env" => "Change the environment commands run in",
        other => other,
    }
}

fn object(path: &Path) -> Value {
    read_object(path).map_or(Value::Null, Value::Object)
}

fn values(plugin: &str) -> std::path::PathBuf {
    gray_home()
        .join("plugin-settings")
        .join(format!("{plugin}.json"))
}

fn option(declared: &Value, saved: &Map<String, Value>) -> Option<Choices> {
    let unit = declared["custom"].as_str().unwrap_or_default().to_string();
    let field = match declared["type"].as_str()? {
        "choice" if !unit.is_empty() => Field::Timer,
        "bool" | "choice" => Field::Pick,
        "string" | "text" => Field::Text,
        "number" | "integer" => Field::Number,
        _ => return None,
    };
    let key = declared["key"].as_str()?.to_string();
    let label = declared["label"].as_str().unwrap_or(&key).to_string();
    let choices = match declared["type"].as_str()? {
        "bool" => vec![Value::Bool(false), Value::Bool(true)],
        "choice" => declared["choices"].as_array()?.clone(),
        _ => Vec::new(),
    };
    let known = |v: &&Value| match field {
        Field::Pick => choices.contains(v),
        Field::Text => v.is_string(),
        Field::Number => v.is_number(),
        Field::Timer => choices.contains(v) || amount(v, &unit).is_some(),
    };
    let value = saved
        .get(&key)
        .filter(known)
        .or(Some(&declared["default"]).filter(known))
        .cloned();
    let value = match field {
        Field::Pick | Field::Timer => value.or(choices.first().cloned())?,
        _ => value.unwrap_or(Value::Null),
    };
    Some(Choices {
        field,
        label,
        key,
        value,
        choices,
        unit,
    })
}

fn readable(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    if !words.contains(['a', 'e', 'i', 'o', 'u', 'y', ' ']) {
        return words.to_uppercase();
    }
    crate::chat::model::capital(&words)
}

pub fn list() -> Vec<Plugin> {
    let dir = gray_home().join("plugins");
    let lock = object(&dir.join("lock.json"));
    let index = index();
    let mut out: Vec<Plugin> = lock["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, entry)| entry["removed"] != true)
        .map(|(name, entry)| {
            let manifest = object(&dir.join(format!("{name}-manifest.json")));
            let saved = read_object(&values(name)).unwrap_or_default();
            let granted = entry["granted_capabilities"].as_array();
            let asked = entry["capabilities_hash"].is_string();
            let wanted = manifest["capabilities"].as_array().filter(|_| asked);
            Plugin {
                asks: wanted
                    .into_iter()
                    .flatten()
                    .filter(|w| !granted.is_some_and(|g| g.contains(w)))
                    .filter_map(|w| w.as_str().map(Into::into))
                    .collect(),
                newer: version(&index[name]["version"]) > version(&entry["version"]),
                vouched: vouched(&index[name]),
                name: name.clone(),
                title: manifest["display_name"]
                    .as_str()
                    .filter(|_| known(name).is_null())
                    .map_or_else(|| titled(name), Into::into),
                enabled: entry["enabled"] != false,
                parted: manifest["parts"].as_array().is_some_and(|p| !p.is_empty()),
                models: manifest["providers"]
                    .as_array()
                    .is_some_and(|p| !p.is_empty()),
                options: manifest["settings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|d| option(d, &saved))
                    .collect(),
            }
        })
        .collect();
    out.sort_by_key(|p| (p.models, p.options.is_empty(), p.title.to_lowercase()));
    out
}

pub fn choose(plugin: &str, key: &str, value: Value) -> Result<(), String> {
    let path = values(plugin);
    let mut saved = read_object(&path)?;
    saved.insert(key.to_string(), value);
    write_object(&path, &saved)
}

pub fn parts(plugin: &str) -> Result<Vec<Part>, String> {
    let said = gray(plugin, &["plugin", "parts", plugin, "--json"])?;
    let listed: Vec<Value> = serde_json::from_slice(&said).map_err(|e| e.to_string())?;
    let part = |p: Value| {
        let name = p["name"].as_str()?.to_string();
        Some(Part {
            title: readable(&name),
            about: text_of(&p, "description"),
            on: p["enabled"] == true,
            name,
        })
    };
    Ok(listed.into_iter().filter_map(part).collect())
}

pub fn change(verb: &str, name: &str) -> Result<(), String> {
    if let Some(id) = name.strip_prefix(skills::KIND) {
        return skills::change(verb, id);
    }
    if let Some(id) = name.strip_prefix(bots::KIND) {
        return bots::add(id);
    }
    let mut args = vec!["plugin", verb, name];
    if verb == "capabilities" {
        args.push("--all");
    }
    gray(name, &args)?;
    refresh_owned();
    Ok(())
}

pub fn gray(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = crate::command(engine::binary())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Gray did not start: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    Err(last.map_or_else(
        || format!("{} could not be changed", titled(name)),
        |l| l.trim().to_string(),
    ))
}

pub fn widget_name() -> Option<String> {
    let dir = gray_home().join("plugins");
    let name = text_of(&object(&dir.join("widgets.json")), "name");
    if name.is_empty() {
        return None;
    }
    let manifest = object(&dir.join(format!("{name}-manifest.json")));
    let title = manifest["display_name"].as_str().map(String::from);
    Some(title.unwrap_or_else(|| titled(&name)))
}

fn argv(name: &str, cwd: &Path) -> Option<Vec<String>> {
    let dir = gray_home().join("plugins");
    let lock = object(&dir.join("lock.json"));
    let here = object(&cwd.join(".gray").join("plugins.json"));
    let entry = lock["plugins"].get(name)?;
    if entry["enabled"] == false || here["plugins"][name]["enabled"] == false {
        return None;
    }
    entry["cli_argv"]
        .as_array()
        .or(entry["argv"].as_array())?
        .iter()
        .map(|a| a.as_str().map(String::from))
        .collect()
}

pub fn start(
    name: &str,
    cwd: &Path,
    session: Option<&str>,
    words: &[&str],
) -> Result<Command, String> {
    let argv = argv(name, cwd).ok_or_else(|| format!("The {name} plugin is off"))?;
    let (program, args) = argv.split_first().ok_or("The plugin has no program")?;
    let mut command = crate::command(program);
    match session {
        Some(id) => command.env("GRAY_SESSION_ID", id),
        None => command.env_remove("GRAY_SESSION_ID"),
    };
    command.args(args).args(words).current_dir(cwd);
    Ok(command)
}

pub fn ask(
    name: &str,
    cwd: &Path,
    session: Option<&str>,
    words: &[&str],
) -> Result<String, String> {
    let mut child = start(name, cwd, session, words)?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let until = Instant::now() + LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("The {name} plugin did not answer"));
            }
        }
    };
    if !status.success() {
        let said = last_line(&err.join().unwrap_or_default());
        return Err(said.unwrap_or_else(|| format!("The {name} plugin failed")));
    }
    Ok(String::from_utf8_lossy(&out.join().unwrap_or_default()).into_owned())
}

fn drain(from: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut from) = from {
            let _ = from.read_to_end(&mut bytes);
        }
        bytes
    })
}

pub fn widget(cwd: &Path, session: Option<&str>) -> Option<String> {
    let dir = gray_home().join("plugins");
    let name = text_of(&object(&dir.join("widgets.json")), "name");
    if name.is_empty() || name == Owner::Subagents.plugin() {
        return None;
    }
    let said: Value = serde_json::from_str(&ask(&name, cwd, session, &["widget"]).ok()?).ok()?;
    let text = said["text"].as_str()?.trim_end();
    (said["version"] == 1 && !text.trim().is_empty()).then(|| text.to_string())
}

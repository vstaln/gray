use std::borrow::Cow;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use serde_json::Value;

use crate::chat::model::{capital, text_of};
use crate::config::actions::texts;
use crate::config::prefs::{gray_home, read_object};
use crate::extend::plugins::{self, Details, Offer, Owner};

pub const KIND: &str = "bot:";

struct Ready {
    id: &'static str,
    pack: &'static str,
    day: &'static [u8],
    night: &'static [u8],
}

macro_rules! ready {
    ($($id:literal),*) => {
        &[$(Ready {
            id: $id,
            pack: include_str!(concat!("../../assets/bots/", $id, ".bot.json")),
            day: include_bytes!(concat!("../../assets/bots/", $id, "-day.webp")),
            night: include_bytes!(concat!("../../assets/bots/", $id, "-night.webp")),
        }),*]
    };
}

const READY: &[Ready] = ready![
    "scout",
    "digest",
    "foreman",
    "night-shift",
    "logbook",
    "broom"
];

fn find(name: &str) -> Option<&'static Ready> {
    let id = name.strip_prefix(KIND)?;
    READY.iter().find(|r| r.id == id)
}

impl Ready {
    fn read(&self) -> Value {
        serde_json::from_str(self.pack).unwrap_or_default()
    }
}

pub fn drawing(file: &str) -> Option<Cow<'static, [u8]>> {
    let (id, time) = file.strip_suffix(".webp")?.rsplit_once('-')?;
    let ready = READY.iter().find(|r| r.id == id)?;
    Some(Cow::Borrowed(match time {
        "night" => ready.night,
        _ => ready.day,
    }))
}

pub fn picture(name: &str, cx: &App) -> Option<Img> {
    let id = find(name)?.id;
    let time = match cx.theme().mode.is_dark() {
        true => "night",
        false => "day",
    };
    let file = SharedString::from(format!("bots/{id}-{time}.webp"));
    Some(img(file).size_full().object_fit(ObjectFit::Cover))
}

pub fn offers() -> Vec<Offer> {
    let folders = std::fs::read_dir(gray_home().join("mybots"));
    let names: Vec<String> = (folders.into_iter().flatten().flatten())
        .filter_map(|f| read_object(&f.path().join("bot.json")).ok())
        .map(|bot| text_of(&Value::Object(bot), "name"))
        .collect();
    READY
        .iter()
        .map(|ready| {
            let said = ready.read();
            let [title, summary, job] = ["name", "about", "job"].map(|k| text_of(&said, k));
            Offer {
                name: format!("{KIND}{}", ready.id),
                words: format!("{title} {summary} {job}").to_lowercase(),
                category: String::new(),
                made: None,
                trusted: true,
                owned: names.contains(&title),
                title,
                summary,
            }
        })
        .collect()
}

pub fn details(name: &str) -> Option<Details> {
    let said = find(name)?.read();
    let needs = texts(&said["needs"]);
    Some(Details {
        name: name.to_string(),
        version: String::new(),
        maker: Some(text_of(&said, "by")),
        checked: None,
        license: String::new(),
        when: format!(
            "{}. Off until you turn it on",
            capital(&text_of(&said, "when"))
        ),
        source: None,
        needs: needs.iter().map(|n| plugins::titled(n)).collect(),
        commands: Vec::new(),
        parts: vec![("Its job, all of it".into(), text_of(&said, "job"))],
    })
}

pub fn add(name: &str) -> Result<(), String> {
    let ready = find(&format!("{KIND}{name}")).ok_or("There is no such bot")?;
    if !plugins::owned(Owner::Bots) {
        return Err("Bots live in the Bots plugin. Install it or turn it on first".into());
    }
    let said = |e: std::io::Error| format!("{name}: {e}");
    let dir = std::env::temp_dir().join(format!("gray-bot-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(said)?;
    let file = dir.join(format!("{name}.bot.json"));
    let done = std::fs::write(&file, ready.pack)
        .map_err(said)
        .and_then(|()| {
            let file = file.to_string_lossy();
            plugins::gray("Bots", &["bots", "take", &file, "--yes"]).map(drop)
        });
    let _ = std::fs::remove_dir_all(&dir);
    done
}

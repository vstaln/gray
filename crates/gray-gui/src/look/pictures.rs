use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;
use serde::Deserialize;

use crate::config::prefs::gray_home;
use crate::look::film;
use crate::look::hexart;
use crate::look::wallpaper::shelve;

const LARGEST_FILE: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
struct Pack {
    collections: Vec<Collection>,
}

#[derive(Deserialize)]
pub struct Collection {
    pub name: String,
    pub pictures: Vec<Picture>,
}

#[derive(Deserialize)]
pub struct Picture {
    pub id: String,
    pub title: String,
    #[serde(default)]
    by: String,
    #[serde(default)]
    year: String,
    #[serde(default = "center")]
    pub position: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    file: String,
    #[serde(skip)]
    near: Option<PathBuf>,
    #[serde(skip)]
    from: String,
    #[serde(skip)]
    small: PathBuf,
}

fn center() -> String {
    "center".into()
}

pub static COLLECTIONS: LazyLock<Vec<Collection>> = LazyLock::new(|| {
    let entries = std::fs::read_dir(gray_home().join("wallpapers"));
    let entries = entries.into_iter().flatten().flatten();
    let mut packs: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    packs.sort();
    let mut seen = HashSet::new();
    packs
        .iter()
        .filter_map(|dir| read(dir))
        .flat_map(|pack| pack.collections)
        .filter_map(|mut collection| {
            collection.pictures.retain(|p| seen.insert(p.id.clone()));
            (!collection.pictures.is_empty()).then_some(collection)
        })
        .collect()
});

fn read(dir: &Path) -> Option<Pack> {
    let text = std::fs::read_to_string(dir.join("pack.json")).ok()?;
    let mut pack: Pack = serde_json::from_str(&text)
        .inspect_err(|e| eprintln!("wallpapers: {}: {e}", dir.display()))
        .ok()?;
    for collection in &mut pack.collections {
        for picture in &mut collection.pictures {
            let plain = Path::new(&picture.file).file_name() == Some(picture.file.as_ref());
            let near = dir.join(&picture.file);
            picture.near = (plain && near.is_file()).then_some(near);
            picture.from = collection.name.clone();
            picture.small = dir.join("small").join(format!("{}.webp", picture.id));
        }
        collection
            .pictures
            .retain(|p| proper(&p.id) && (p.near.is_some() || p.url.starts_with("https://")));
    }
    Some(pack)
}

fn proper(id: &str) -> bool {
    let letters = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    !id.is_empty() && id.chars().all(letters)
}

pub fn hung(path: &Path) -> Option<&'static Picture> {
    let mut all = COLLECTIONS.iter().flat_map(|c| &c.pictures);
    all.find(|p| p.path() == path)
}

fn turn() -> PathBuf {
    crate::data_dir().join("wallpaper-turned")
}

pub fn turned() {
    if let Err(e) = std::fs::write(turn(), "") {
        eprintln!("wallpapers: {e}");
    }
}

pub fn due(every: Duration) -> bool {
    let at = std::fs::metadata(turn()).and_then(|m| m.modified());
    at.map_or(true, |at| at.elapsed().is_ok_and(|passed| passed >= every))
}

pub fn here() -> Vec<PathBuf> {
    let packed = COLLECTIONS.iter().flat_map(|c| &c.pictures);
    let kept = std::fs::read_dir(shelf()).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = packed.map(Picture::path).collect();
    all.extend(kept.map(|e| e.path()));
    all.retain(|p| p.is_file());
    all.sort();
    all.dedup();
    all
}

pub struct ShowAll;

impl Global for ShowAll {}

#[derive(Default)]
pub struct Coming(pub Option<(&'static str, Task<()>)>);

impl Global for Coming {}

pub fn coming(cx: &App) -> Option<&'static str> {
    Some(cx.try_global::<Coming>()?.0.as_ref()?.0)
}

fn shelf() -> PathBuf {
    crate::data_dir().join("wallpapers")
}

impl Picture {
    pub fn path(&self) -> PathBuf {
        let end = match film::is(Path::new(&self.url)) {
            true => "mp4",
            false => "jpg",
        };
        let kept = || shelf().join(format!("{}.{end}", self.id));
        self.near.clone().unwrap_or_else(kept)
    }

    pub fn preview(&self) -> PathBuf {
        self.small.clone()
    }

    pub fn credit(&self) -> String {
        let made = [self.by.as_str(), self.year.as_str()];
        let made: Vec<&str> = made.into_iter().filter(|s| !s.is_empty()).collect();
        let parts = [self.title.clone(), made.join(", "), self.from.clone()];
        let parts: Vec<String> = parts.into_iter().filter(|s| !s.is_empty()).collect();
        format!("{}.", parts.join(". "))
    }

    pub fn bring(&self) -> Result<PathBuf, String> {
        let path = self.path();
        if path.is_file() {
            return match film::is(&path) && film::still(&path).is_none() {
                true => Err(film::MISSING.into()),
                false => Ok(path),
            };
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(4)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent("Gray")
            .build()
            .into();
        let house = &self.from;
        let said = |e: ureq::Error| match e {
            ureq::Error::StatusCode(code) => {
                format!("{house} answered with error {code}. Try again in a minute.")
            }
            _ => format!("{house} could not be reached. Check your connection and try again."),
        };
        let mut answer = agent.get(&self.url).call().map_err(said)?;
        let raw = answer
            .body_mut()
            .with_config()
            .limit(LARGEST_FILE)
            .read_to_vec()
            .map_err(said)?;
        if film::kind(&raw).is_some() {
            let path = shelve(&shelf(), &self.id, &raw)?;
            return match film::still(&path) {
                Some(_) => Ok(path),
                None => Err(film::MISSING.into()),
            };
        }
        let kept = hexart::shrunk(&raw, 92).ok_or("The picture could not be read.")?;
        shelve(&shelf(), &self.id, &kept)
    }
}

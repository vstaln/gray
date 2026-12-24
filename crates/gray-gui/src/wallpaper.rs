use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::assets::ART;
use crate::prefs::gray_home;
use crate::recipe::{Recipe, polar};
use crate::theme::plain_seed;

pub const POSITIONS: [(&str, (f32, f32)); 9] = [
    ("center", (0.5, 0.5)),
    ("top", (0.5, 0.)),
    ("bottom", (0.5, 1.)),
    ("left", (0., 0.5)),
    ("right", (1., 0.5)),
    ("top left", (0., 0.)),
    ("top right", (1., 0.)),
    ("bottom left", (0., 1.)),
    ("bottom right", (1., 1.)),
];
pub const STRENGTH: (f32, f32) = (5., 100.);
const SHARED: usize = 3 * 1024 * 1024;
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Clone, PartialEq)]
pub struct Wallpaper {
    pub picture: String,
    pub data: Option<Arc<Vec<u8>>>,
    pub dithered: bool,
    pub strength: Option<f32>,
    pub position: String,
}

#[derive(Clone, PartialEq)]
pub enum Bytes {
    File(PathBuf, Option<SystemTime>),
    Held(Arc<Vec<u8>>),
}

#[derive(Clone, PartialEq)]
pub enum Source {
    BuiltIn {
        name: &'static str,
        colors: Option<[u32; 3]>,
        dark: bool,
    },
    Picture {
        bytes: Bytes,
        dithered: bool,
        at: (f32, f32),
    },
    Drawing(PathBuf),
}

impl Source {
    pub fn key(&self) -> String {
        match self {
            Self::BuiltIn { name, colors, dark } => format!("{name} {colors:?} {dark}"),
            Self::Picture {
                bytes,
                dithered,
                at,
            } => match bytes {
                Bytes::File(path, _) => format!("{} {dithered} {at:?}", path.display()),
                Bytes::Held(data) => format!("{:p} {dithered} {at:?}", Arc::as_ptr(data)),
            },
            Self::Drawing(path) => path.display().to_string(),
        }
    }
}

impl Bytes {
    pub fn read(&self) -> Option<Arc<Vec<u8>>> {
        match self {
            Self::File(path, _) => std::fs::read(path).ok().map(Arc::new),
            Self::Held(bytes) => Some(bytes.clone()),
        }
    }
}

fn own_path(said: &str) -> Option<PathBuf> {
    match said.strip_prefix("~/") {
        Some(rest) => Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)),
        None => Some(PathBuf::from(said)).filter(|p| p.is_absolute()),
    }
}

fn beside(said: &str) -> Option<PathBuf> {
    Some(
        gray_home()
            .join("themes")
            .join(Path::new(said).file_name()?),
    )
}

fn built_in(said: &str) -> Option<&'static str> {
    ART.into_iter().find(|name| name.eq_ignore_ascii_case(said))
}

impl Wallpaper {
    pub fn new(picture: &str) -> Self {
        Self {
            picture: picture.into(),
            data: None,
            dithered: false,
            strength: None,
            position: "center".into(),
        }
    }

    pub fn read(value: &Value) -> Option<Self> {
        let said = value.as_str().or_else(|| value["picture"].as_str())?.trim();
        let mut out = Self::new(said);
        out.data = value["data"].as_str().and_then(unpack).map(Arc::new);
        out.dithered = value["drawn"]
            .as_str()
            .is_some_and(|d| d.eq_ignore_ascii_case("dithered"));
        out.strength = value["strength"]
            .as_f64()
            .map(|s| (s as f32).clamp(STRENGTH.0, STRENGTH.1));
        if let Some(position) = value["position"].as_str() {
            out.position = position.trim().to_lowercase();
        }
        (!said.is_empty()).then_some(out)
    }

    pub fn write(&self) -> Value {
        let mut out = Map::new();
        out.insert("picture".into(), json!(self.picture));
        if self.dithered {
            out.insert("drawn".into(), json!("dithered"));
        }
        if let Some(strength) = self.strength {
            out.insert("strength".into(), crate::prefs::number(strength));
        }
        if self.position != "center" {
            out.insert("position".into(), json!(self.position));
        }
        if let Some(data) = &self.data {
            out.insert("data".into(), json!(pack(data)));
        }
        match out.len() {
            1 => json!(self.picture),
            _ => Value::Object(out),
        }
    }

    fn file(&self) -> Option<PathBuf> {
        if built_in(&self.picture).is_some() {
            return None;
        }
        own_path(&self.picture)
            .or_else(|| beside(&self.picture))
            .filter(|p| p.is_file())
    }

    pub fn is_picture(&self) -> bool {
        self.data.is_some() || self.file().is_some()
    }

    pub fn source(&self, theme: &Recipe) -> Option<Source> {
        if let Some(name) = built_in(&self.picture) {
            return Some(Source::BuiltIn {
                name,
                colors: colors(theme),
                dark: theme.dark,
            });
        }
        let bytes = match &self.data {
            Some(data) => Bytes::Held(data.clone()),
            None => {
                let path = self.file()?;
                if path.extension().is_some_and(|e| e == "svg") {
                    return Some(Source::Drawing(path));
                }
                let at = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                Bytes::File(path, at)
            }
        };
        let known = POSITIONS.iter().find(|p| p.0 == self.position);
        Some(Source::Picture {
            bytes,
            dithered: self.dithered,
            at: known.map_or((0.5, 0.5), |p| p.1),
        })
    }

    pub fn found_near(&mut self, theme: &Path) {
        if self.data.is_some() || built_in(&self.picture).is_some() {
            return;
        }
        let near = || Some(theme.parent()?.join(Path::new(&self.picture).file_name()?));
        if own_path(&self.picture).is_none()
            && let Some(path) = near().filter(|p| p.is_file())
        {
            self.picture = path.to_string_lossy().into();
        }
    }

    pub fn keep(&mut self, id: &str) -> Result<(), String> {
        let away = own_path(&self.picture);
        if built_in(&self.picture).is_some() || (self.data.is_none() && away.is_none()) {
            return Ok(());
        }
        let bytes = match (&self.data, away) {
            (Some(data), _) => data.clone(),
            (None, Some(path)) => std::fs::read(&path)
                .map(Arc::new)
                .map_err(|e| format!("{} could not be read: {e}.", path.display()))?,
            _ => return Ok(()),
        };
        self.picture = shelve(&gray_home().join("themes"), id, &bytes)?
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        self.data = None;
        Ok(())
    }

    pub fn embed(&mut self) -> Result<(), String> {
        let Some(bytes) = self.data.take().or_else(|| {
            self.file()
                .and_then(|p| std::fs::read(p).ok())
                .map(Arc::new)
        }) else {
            return Ok(());
        };
        let small = bytes.len() <= SHARED;
        self.data = Some(if small {
            bytes
        } else {
            Arc::new(crate::hexart::shrunk(&bytes, 75).ok_or("The picture could not be read.")?)
        });
        let name = Path::new(&self.picture).file_name().unwrap_or_default();
        self.picture = name.to_string_lossy().into();
        Ok(())
    }
}

pub fn shelve(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let kind = image::guess_format(bytes).map_err(|_| "This is not a picture Gray can open.")?;
    let end = kind.extensions_str().first().copied().unwrap_or("png");
    let save = || -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let place = |n: usize| match n {
            1 => dir.join(format!("{name}.{end}")),
            n => dir.join(format!("{name}-{n}.{end}")),
        };
        for path in (1..).map(place) {
            if path.exists() {
                if std::fs::read(&path)? == bytes {
                    return Ok(path);
                }
                continue;
            }
            let part = path.with_extension("part");
            std::fs::write(&part, bytes)?;
            std::fs::rename(&part, &path)?;
            return Ok(path);
        }
        Ok(PathBuf::new())
    };
    save().map_err(|e| format!("The picture could not be saved: {e}."))
}

pub fn sweep(theme: &str, picture: &str) {
    let stem = Path::new(picture).file_stem().unwrap_or_default();
    let bare = theme.trim_end_matches("-dark").trim_end_matches("-light");
    let ours = stem == theme || stem == bare;
    let Some(path) = beside(picture).filter(|_| ours && own_path(picture).is_none()) else {
        return;
    };
    let used = std::fs::read_dir(gray_home().join("themes"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .any(|text| text.contains(picture));
    if !used {
        let _ = std::fs::remove_file(path);
    }
}

fn colors(recipe: &Recipe) -> Option<[u32; 3]> {
    let seed = recipe.seed;
    if seed.accent == plain_seed(recipe.dark).accent {
        return None;
    }
    let hue = |c: u32| polar(c)[2].to_degrees();
    let apart = |a: u32, b: u32| {
        let gap = (hue(a) - hue(b)).rem_euclid(360.);
        gap.min(360. - gap)
    };
    let main = seed.accent;
    let vivid: Vec<u32> = [
        seed.kind, seed.num, seed.del, seed.func, seed.str, seed.key, seed.add,
    ]
    .into_iter()
    .filter(|c| polar(*c)[1] > 0.035)
    .collect();
    let warm = |c: u32| {
        let gap = (hue(c) - 62.).rem_euclid(360.);
        gap.min(360. - gap)
    };
    let second = vivid
        .iter()
        .copied()
        .filter(|c| apart(*c, main) > 18.)
        .min_by(|a, b| warm(*a).total_cmp(&warm(*b)))
        .unwrap_or(main);
    let third = vivid
        .iter()
        .copied()
        .max_by(|a, b| {
            let far = |c: u32| apart(c, main).min(apart(c, second));
            far(*a).total_cmp(&far(*b))
        })
        .unwrap_or(main);
    Some([main, second, third])
}

fn pack(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let all = (0..3).fold(0u32, |all, i| {
            all << 8 | u32::from(part.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(match i <= part.len() {
                true => DIGITS[(all >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

fn unpack(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        held = held << 6 | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

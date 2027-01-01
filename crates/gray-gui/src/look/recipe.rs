use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::config::prefs::{gray_home, read_object, write_object};
use crate::look::theme::{
    self, DERIVED, SEEDED, Seed, Shade, contrast, derive, lab, luminance, mix, parse, reach,
    translate, unlab,
};
use crate::look::wallpaper::Wallpaper;

pub const LEAST: f32 = 4.5;

const ROLES: [(&str, &str); 10] = [
    ("surface_bg", "page"),
    ("text_body", "text"),
    ("accent", "accent"),
    ("error", "del"),
    ("success", "add"),
    ("hue_magenta", "key"),
    ("hue_green", "str"),
    ("hue_blue", "func"),
    ("hue_yellow", "kind"),
    ("hue_orange", "num"),
];

const FAMILY: [&str; 6] = ["frame", "code", "hover", "pick", "line", "side"];

#[derive(Clone, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub dark: bool,
    pub seed: Seed,
    pub pins: BTreeMap<String, u32>,
    pub pair: Option<String>,
    pub about: Map<String, Value>,
    pub wallpaper: Option<Wallpaper>,
}

fn text(color: u32) -> Value {
    json!(format!("#{color:06x}"))
}

impl Recipe {
    pub fn new(name: String, dark: bool, seed: Seed) -> Self {
        Self {
            name,
            dark,
            seed,
            pins: BTreeMap::new(),
            pair: None,
            about: Map::new(),
            wallpaper: None,
        }
    }

    pub fn shade(&self) -> Shade {
        let mut shade = derive(self.seed);
        for (name, color) in &self.pins {
            if let Some(slot) = shade.slot(name) {
                *slot = *color;
            }
        }
        shade
    }

    pub fn tune(&mut self, colors: &Map<String, Value>) {
        for (name, color) in colors {
            let Some(color) = parse(color) else { continue };
            if let Some(slot) = self.seed.slot(name) {
                *slot = color;
                self.pins.remove(name);
            } else if DERIVED.contains(&name.as_str()) {
                self.pins.insert(name.clone(), color);
            }
        }
    }

    pub fn choose(&mut self, name: &str, color: u32) {
        if let Some(slot) = self.seed.slot(name) {
            *slot = color;
        }
        if name != "page" {
            self.pins.insert(name.into(), color);
        }
    }

    pub fn reset(&mut self, name: &str, from: &Self) {
        self.pins.remove(name);
        if let (Some(slot), Some(old)) = (self.seed.slot(name), from.seed.named(name)) {
            *slot = old;
        }
    }

    pub fn changed(&self, name: &str, from: &Self) -> bool {
        self.pins.contains_key(name) || self.seed.named(name) != from.seed.named(name)
    }

    pub fn read(theme: &Value, or: &str) -> Option<Self> {
        let (dark, mut seed) = translate(theme)?;
        let gui = &theme["_gui"];
        if let Some(warn) = parse(&gui["warn"]) {
            seed.warn = warn;
        }
        let mut pins = BTreeMap::new();
        for (name, color) in gui["colors"].as_object().into_iter().flatten() {
            let known = SEEDED.contains(&name.as_str()) || DERIVED.contains(&name.as_str());
            if let Some(color) = seed.named(name).or_else(|| parse(color)).filter(|_| known) {
                pins.insert(name.clone(), color);
            }
        }
        for (name, made) in gui["made_from"].as_object().into_iter().flatten() {
            if let (Some(shown), Some(picked)) = (parse(&made["shown"]), parse(&made["picked"]))
                && let Some(slot) = seed.slot(name)
                && *slot == shown
            {
                *slot = picked;
            }
        }
        let said = gui["name"].as_str().or_else(|| theme["name"].as_str());
        let name = said.map(str::trim).filter(|n| !n.is_empty());
        Some(Self {
            name: name.unwrap_or(or).to_string(),
            dark,
            seed,
            pins,
            pair: gui["pair"].as_str().map(Into::into),
            about: gui["about"].as_object().cloned().unwrap_or_default(),
            wallpaper: Wallpaper::read(&theme["wallpaper"]),
        })
    }

    pub fn write(&self, base: Option<&Map<String, Value>>) -> Map<String, Value> {
        let shade = self.shade();
        let old = base
            .and_then(|b| Self::read(&Value::Object(b.clone()), ""))
            .map(|r| roles(&r.shade()));
        let mut out = base.cloned().unwrap_or_default();
        let kept = out.get("colors").and_then(Value::as_object).cloned();
        let mut colors = kept.unwrap_or_default();
        for (i, (role, color)) in roles(&shade).into_iter().enumerate() {
            let same = old.as_ref().is_some_and(|old| old[i].1 == color);
            if !same {
                colors.insert(role.into(), text(color));
            }
        }
        let warns = colors.contains_key("warning");
        if warns {
            colors.insert("warning".into(), text(self.seed.warn));
        }
        out.insert("colors".into(), Value::Object(colors));
        out.insert(
            "_mode".into(),
            json!(if self.dark { "dark" } else { "light" }),
        );
        match &self.wallpaper {
            Some(wallpaper) => out.insert("wallpaper".into(), wallpaper.write()),
            None => out.remove("wallpaper"),
        };
        out.remove("_gui");
        let shown = translate(&Value::Object(out.clone())).map(|t| t.1);
        let mut made = Map::new();
        for (_, name) in ROLES {
            let (picked, shown) = (self.seed.named(name), shown.and_then(|s| s.named(name)));
            if let (Some(picked), Some(shown)) = (picked, shown)
                && picked != shown
            {
                made.insert(
                    name.into(),
                    json!({"picked": text(picked), "shown": text(shown)}),
                );
            }
        }
        let mut gui = Map::new();
        gui.insert("name".into(), json!(self.name));
        if !warns {
            gui.insert("warn".into(), text(self.seed.warn));
        }
        if !self.pins.is_empty() {
            let pins: Map<String, Value> = self
                .pins
                .iter()
                .map(|(name, color)| (name.clone(), text(*color)))
                .collect();
            gui.insert("colors".into(), Value::Object(pins));
        }
        if !made.is_empty() {
            gui.insert("made_from".into(), Value::Object(made));
        }
        if let Some(pair) = &self.pair {
            gui.insert("pair".into(), json!(pair));
        }
        if !self.about.is_empty() {
            gui.insert("about".into(), Value::Object(self.about.clone()));
        }
        out.insert("_gui".into(), Value::Object(gui));
        out
    }

    pub fn family(&self) -> Vec<(String, u32)> {
        FAMILY
            .into_iter()
            .filter_map(|name| Some((name.to_string(), *self.pins.get(name)?)))
            .collect()
    }

    pub fn shift(&mut self, from: u32, family: &[(String, u32)], to: [f32; 3]) {
        let page = tone(to);
        let ([l0, c0, _], [l1, c1, _]) = (polar(from), polar(page));
        let turn = to[0].to_radians() - polar(from)[2];
        self.seed.page = page;
        for (name, color) in family {
            let [l, c, h] = polar(*color);
            let (c, h) = if c0 < 0.004 {
                (c1, to[0].to_radians())
            } else {
                (c * c1 / c0, h + turn)
            };
            let moved = fit((l + l1 - l0).clamp(0., 1.), c, h);
            self.pins.insert(name.clone(), moved);
        }
    }
}

fn roles(s: &Shade) -> Vec<(&'static str, u32)> {
    let grey = |much| mix(s.page, s.text, much);
    vec![
        ("surface_bg", s.page),
        ("raised_bg", s.code),
        ("input_bg", s.frame),
        ("on_selection", s.page),
        ("chip_bg", grey(0.85)),
        ("text_faint", s.tick),
        ("text_dim", grey(0.5)),
        ("text_muted", s.mute),
        ("text_soft", grey(0.8)),
        ("text_body", s.text),
        ("text_bright", s.text),
        ("accent", s.accent),
        ("accent_soft", s.accent_text),
        ("success", s.add),
        ("error", s.del),
        ("error_soft", s.del),
        ("rose", s.key),
        ("info", s.func),
        ("tool_accent", s.str),
        ("tool_path", s.num),
        ("tool_command", s.kind),
        ("tool_dim", s.mute),
        ("diff_add_fg", s.add),
        ("diff_add_bg", mix(s.page, s.add, 0.14)),
        ("diff_del_fg", s.del),
        ("diff_del_bg", mix(s.page, s.del, 0.14)),
        ("diff_gutter", s.mute),
        ("cache_hit", s.mute),
        ("ctx_system", s.text),
        ("ctx_context", s.add),
        ("ctx_tools", s.func),
        ("ctx_messages", s.kind),
        ("ctx_free", s.tick),
        ("shimmer_base", s.mute),
        ("bezel_hi", s.tick),
        ("bezel_mid", grey(0.25)),
        ("bezel_lo", s.pick),
        ("hue_red", s.del),
        ("hue_orange", s.num),
        ("hue_yellow", s.kind),
        ("hue_green", s.str),
        ("hue_cyan", mix(s.func, s.str, 0.5)),
        ("hue_blue", s.func),
        ("hue_magenta", s.key),
    ]
}

pub fn dark_page(color: u32) -> bool {
    luminance(color) < 0.2
}

pub fn polar(color: u32) -> [f32; 3] {
    let [l, a, b] = lab(color);
    [l, a.hypot(b), b.atan2(a)]
}

fn raw([l, c, h]: [f32; 3]) -> [f32; 3] {
    let (a, b) = (c * h.cos(), c * h.sin());
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

fn widest(l: f32, h: f32, most: f32) -> f32 {
    let fits = |c| raw([l, c, h]).iter().all(|v| (-0.001..=1.001).contains(v));
    if fits(most) {
        return most;
    }
    let (mut low, mut high) = (0., most);
    for _ in 0..20 {
        let middle = (low + high) / 2.;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

pub fn fit(l: f32, c: f32, h: f32) -> u32 {
    let c = widest(l, h, c);
    unlab([l, c * h.cos(), c * h.sin()])
}

pub fn tones(color: u32) -> [f32; 3] {
    let [l, c, h] = polar(color);
    let most = widest(l, h, 0.4);
    let grey = c < 0.004 || most < 0.004;
    [
        if grey {
            0.
        } else {
            h.to_degrees().rem_euclid(360.)
        },
        if grey {
            0.
        } else {
            (c / most * 100.).min(100.)
        },
        ((1. - l) * 100.).clamp(0., 100.),
    ]
}

fn tone([hue, saturation, darkness]: [f32; 3]) -> u32 {
    let (l, h) = (1. - darkness / 100., hue.to_radians());
    fit(l, widest(l, h, 0.4) * saturation / 100., h)
}

pub struct Faint {
    pub on: &'static str,
    pub ratio: f32,
    pub better: Option<u32>,
}

pub fn faint(name: &str, shade: &Shade) -> Option<Faint> {
    let on: &[(&str, u32)] = match name {
        "text" => &[
            ("the background", shade.page),
            ("the sidebar", shade.side),
            ("menus and boxes", shade.frame),
            ("code blocks", shade.code),
        ],
        "mute" => &[("the background", shade.page), ("the sidebar", shade.side)],
        "accent_text" => &[("the background", shade.page)],
        "on_accent" => &[("the accent", shade.accent)],
        "key" | "str" | "func" | "kind" | "num" => &[("code blocks", shade.code)],
        "add" | "del" | "warn" => &[("the background", shade.page)],
        _ => return None,
    };
    let color = shade.named(name);
    let worst = |color: u32| {
        on.iter()
            .map(|(name, on)| (*name, contrast(color, *on)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let (place, ratio) = worst(color).filter(|w| w.1 < LEAST)?;
    let end = if worst(0xffffff)?.1 > worst(0)?.1 {
        0xffffff
    } else {
        0
    };
    let mut grounds: Vec<u32> = on.iter().map(|o| o.1).collect();
    grounds.sort_by(|a, b| contrast(end, *a).total_cmp(&contrast(end, *b)));
    let better = Some(reach(color, &grounds, end, LEAST))
        .into_iter()
        .chain([end])
        .find(|c| worst(*c).is_some_and(|w| w.1 >= LEAST));
    Some(Faint {
        on: place,
        ratio,
        better,
    })
}

pub fn colored(theme: &Value) -> bool {
    theme["colors"]
        .as_object()
        .is_some_and(|c| c.values().any(|v| v.is_string() || v.is_number()))
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "theme".into()
    } else {
        out.chars().take(60).collect()
    }
}

pub fn place(id: &str) -> PathBuf {
    gray_home().join("themes").join(format!("{id}.json"))
}

pub fn taken(name: &str) -> bool {
    let id = slug(name);
    matches!(id.as_str(), "gray" | "default")
        || theme::built_in(name)
        || ["", "-dark", "-light"]
            .iter()
            .any(|end| place(&format!("{id}{end}")).exists())
}

pub fn free_name(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { "My theme" } else { name };
    if !taken(name) {
        return name.into();
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

pub fn load(id: &str) -> Result<Map<String, Value>, String> {
    read_object(&place(id))
}

pub fn store(id: &str, theme: &Map<String, Value>) -> Result<(), String> {
    write_object(&place(id), theme)
}

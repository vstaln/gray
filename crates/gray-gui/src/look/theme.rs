use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::app::Act;
use crate::config::prefs::{CODE_SIZE, Prefs, TEXT_SIZE, gray_home};
use crate::look::recipe::Recipe;
use crate::look::wallpaper::Wallpaper;

#[derive(Clone, Copy, PartialEq)]
pub struct Seed {
    pub page: u32,
    pub text: u32,
    pub accent: u32,
    pub del: u32,
    pub add: u32,
    pub warn: u32,
    pub key: u32,
    pub str: u32,
    pub func: u32,
    pub kind: u32,
    pub num: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Shade {
    pub page: u32,
    pub text: u32,
    pub mute: u32,
    pub frame: u32,
    pub code: u32,
    pub hover: u32,
    pub pick: u32,
    pub line: u32,
    pub tick: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub on_accent: u32,
    pub add: u32,
    pub del: u32,
    pub warn: u32,
    pub key: u32,
    pub str: u32,
    pub func: u32,
    pub kind: u32,
    pub num: u32,
    pub side: u32,
}

#[derive(Clone, Copy)]
struct Worn {
    shade: Shade,
    density: f32,
    corners: f32,
    lines: bool,
    moves: bool,
    fps: f32,
    pictures: (f32, f32),
}

pub const SEEDED: [&str; 11] = [
    "page", "text", "accent", "del", "add", "warn", "key", "str", "func", "kind", "num",
];

pub const DERIVED: [&str; 10] = [
    "mute",
    "frame",
    "code",
    "hover",
    "pick",
    "line",
    "tick",
    "accent_text",
    "on_accent",
    "side",
];

impl Seed {
    pub fn slot(&mut self, name: &str) -> Option<&mut u32> {
        Some(match name {
            "background" | "page" => &mut self.page,
            "text" => &mut self.text,
            "accent" => &mut self.accent,
            "del" => &mut self.del,
            "add" => &mut self.add,
            "warn" => &mut self.warn,
            "key" => &mut self.key,
            "str" => &mut self.str,
            "func" => &mut self.func,
            "kind" => &mut self.kind,
            "num" => &mut self.num,
            _ => return None,
        })
    }

    pub fn named(mut self, name: &str) -> Option<u32> {
        self.slot(name).copied()
    }
}

impl Shade {
    pub fn slot(&mut self, name: &str) -> Option<&mut u32> {
        Some(match name {
            "background" | "page" => &mut self.page,
            "text" => &mut self.text,
            "mute" => &mut self.mute,
            "frame" => &mut self.frame,
            "code" => &mut self.code,
            "hover" => &mut self.hover,
            "pick" => &mut self.pick,
            "line" => &mut self.line,
            "tick" => &mut self.tick,
            "accent" => &mut self.accent,
            "accent_text" => &mut self.accent_text,
            "on_accent" => &mut self.on_accent,
            "add" => &mut self.add,
            "del" => &mut self.del,
            "warn" => &mut self.warn,
            "key" => &mut self.key,
            "str" => &mut self.str,
            "func" => &mut self.func,
            "kind" => &mut self.kind,
            "num" => &mut self.num,
            "side" => &mut self.side,
            _ => return None,
        })
    }

    pub fn named(mut self, name: &str) -> u32 {
        self.slot(name).copied().unwrap_or_default()
    }
}

impl Global for Worn {}

#[derive(Clone)]
pub struct Skin {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub own: bool,
    pub shade: Shade,
    pub recipe: Recipe,
}

impl Skin {
    pub fn grown(id: String, own: bool, recipe: Recipe) -> Self {
        Self {
            id,
            name: recipe.name.clone(),
            dark: recipe.dark,
            own,
            shade: recipe.shade(),
            recipe,
        }
    }

    pub fn wear(&self) -> Act {
        Act::Wear(self.id.clone(), self.dark)
    }
}

const SEEDS: [(&str, [u32; 10], [u32; 10]); 12] = [
    (
        "Gray",
        [
            0x121213, 0xebece8, 0x8ea4ff, 0xf08a7a, 0x6fbf8b, 0xc3a6f0, 0x9ccba4, 0x93bbf0,
            0xe3b25c, 0xe8ae86,
        ],
        [
            0xf3f4f3, 0x17191b, 0x2447d8, 0xc0392b, 0x2e7d4f, 0x7a4fb0, 0x3e7c59, 0x2a62a8,
            0x8a6212, 0xa8582a,
        ],
    ),
    (
        "Catppuccin",
        [
            0x1e1e2e, 0xcdd6f4, 0xcba6f7, 0xf38ba8, 0xa6e3a1, 0xcba6f7, 0xa6e3a1, 0x89b4fa,
            0xf9e2af, 0xfab387,
        ],
        [
            0xeff1f5, 0x4c4f69, 0x8538ea, 0xce0f38, 0x2c761d, 0x8538ea, 0x2c761d, 0x1c5ee1,
            0x985800, 0xb34200,
        ],
    ),
    (
        "Everforest",
        [
            0x2d353b, 0xd3c6aa, 0xa7c080, 0xe67e80, 0xa7c080, 0xe67e80, 0xdbbc7f, 0xa7c080,
            0x7fbbb3, 0xd699b6,
        ],
        [
            0xfdf6e3, 0x4f5b62, 0x627300, 0xc33936, 0x627300, 0xc33936, 0x8b6400, 0x627300,
            0x2a7199, 0xac438c,
        ],
    ),
    (
        "Rosé Pine",
        [
            0x191724, 0xe0def4, 0xebbcba, 0xeb6f92, 0x9ccfd8, 0x5fa3c0, 0xf6c177, 0xebbcba,
            0x9ccfd8, 0xc4a7e7,
        ],
        [
            0xfaf4ed, 0x575279, 0xa14c66, 0xa74a64, 0x286983, 0x286983, 0x945b0c, 0xa1504c,
            0x3c707b, 0x745f8e,
        ],
    ),
    (
        "Nord",
        [
            0x2e3440, 0xe5e9f0, 0x88c0d0, 0xbf616a, 0xa3be8c, 0x81a1c1, 0xa3be8c, 0x88c0d0,
            0x8fbcbb, 0xb48ead,
        ],
        [
            0xeceff4, 0x2e3440, 0x5e81ac, 0xbf616a, 0x6f8758, 0x5e81ac, 0x6f8758, 0x3b7c8c,
            0x4f8584, 0x8d6886,
        ],
    ),
    (
        "Gruvbox",
        [
            0x282828, 0xebdbb2, 0xfe8019, 0xfb4934, 0xb8bb26, 0xfb4934, 0xb8bb26, 0x8ec07c,
            0xfabd2f, 0xd3869b,
        ],
        [
            0xfbf1c7, 0x3c3836, 0xaf3a03, 0x9d0006, 0x79740e, 0x9d0006, 0x79740e, 0x427b58,
            0xb57614, 0x8f3f71,
        ],
    ),
    (
        "Tokyo Night",
        [
            0x1a1b26, 0xc0caf5, 0x7aa2f7, 0xf7768e, 0x9ece6a, 0xbb9af7, 0x9ece6a, 0x7aa2f7,
            0x2ac3de, 0xff9e64,
        ],
        [
            0xe1e2e7, 0x273153, 0x2e7de9, 0xc94060, 0x587539, 0x9854f1, 0x587539, 0x2e7de9,
            0x007197, 0xb15c00,
        ],
    ),
    (
        "Solarized",
        [
            0x002b36, 0x93a1a1, 0x268bd2, 0xdc322f, 0x859900, 0x859900, 0x2aa198, 0x268bd2,
            0xb58900, 0xd33682,
        ],
        [
            0xfdf6e3, 0x586e75, 0x268bd2, 0xdc322f, 0x859900, 0x859900, 0x2aa198, 0x268bd2,
            0xb58900, 0xd33682,
        ],
    ),
    (
        "GitHub",
        [
            0x0d1117, 0xe6edf3, 0x4493f8, 0xf85149, 0x3fb950, 0xff7b72, 0xa5d6ff, 0xd2a8ff,
            0xffa657, 0x79c0ff,
        ],
        [
            0xffffff, 0x1f2328, 0x0969da, 0xd1242f, 0x1a7f37, 0xcf222e, 0x0a3069, 0x8250df,
            0x953800, 0x0550ae,
        ],
    ),
    (
        "One",
        [
            0x282c34, 0xabb2bf, 0x61afef, 0xe06c75, 0x98c379, 0xc678dd, 0x98c379, 0x61afef,
            0xe5c07b, 0xd19a66,
        ],
        [
            0xfafafa, 0x383a42, 0x4078f2, 0xe45649, 0x50a14f, 0xa626a4, 0x50a14f, 0x4078f2,
            0xc18401, 0x986801,
        ],
    ),
    (
        "Kanagawa",
        [
            0x1f1f28, 0xdcd7ba, 0x7e9cd8, 0xe46876, 0x98bb6c, 0x957fb8, 0x98bb6c, 0x7e9cd8,
            0x7aa89f, 0xffa066,
        ],
        [
            0xf2ecbc, 0x545464, 0x4d699b, 0xc84053, 0x6f894e, 0x624c83, 0x6f894e, 0x4d699b,
            0x597b75, 0xb35b79,
        ],
    ),
    (
        "Dracula",
        [
            0x282a36, 0xf8f8f2, 0xbd93f9, 0xff5555, 0x50fa7b, 0xff79c6, 0xf1fa8c, 0x50fa7b,
            0x8be9fd, 0xbd93f9,
        ],
        [
            0xfffbeb, 0x1f1f1f, 0x644ac9, 0xcb3a2a, 0x14710a, 0xa3144d, 0x846e15, 0x14710a,
            0x036a96, 0x644ac9,
        ],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

pub fn is_dark(mode: Mode, window: &Window) -> bool {
    match mode {
        Mode::Dark => true,
        Mode::Light => false,
        Mode::System => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub fn find<'a>(skins: &'a [Skin], id: &str, dark: bool) -> Option<&'a Skin> {
    skins
        .iter()
        .rev()
        .find(|s| s.dark == dark && (same(&s.id, id) || same(&s.name, id)))
}

pub fn skins(prefs: &Prefs, had: &[Skin]) -> (Vec<Skin>, Vec<String>) {
    let mut out = Vec::new();
    for (name, dark, light) in SEEDS {
        for (dark, colors) in [(true, dark), (false, light)] {
            let mut recipe = Recipe::new(name.into(), dark, seeded(dark, colors));
            recipe.wallpaper = Some(Wallpaper::new(hung(name)));
            out.push(Skin::grown(name.into(), false, recipe));
        }
    }
    let files = std::fs::read_dir(gray_home().join("themes"));
    let mut torn = Vec::new();
    let mut own: Vec<Skin> = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| {
            let id = p.file_stem()?.to_string_lossy().to_string();
            let theme = match serde_json::from_slice::<Value>(&std::fs::read(&p).ok()?) {
                Ok(theme) => theme,
                Err(e) => {
                    torn.push(match e.line() {
                        0 | 1 => format!("{id}.json is not finished or has a mistake."),
                        line => format!("{id}.json has a mistake on line {line}."),
                    });
                    return had.iter().find(|s| s.own && s.id == id).cloned();
                }
            };
            let recipe = Recipe::read(&theme, &titled(&id))?;
            Some(Skin::grown(id, true, recipe))
        })
        .collect();
    own.sort_by(|a, b| a.id.cmp(&b.id));
    out.retain(|s| {
        s.id == "Gray"
            || !own
                .iter()
                .any(|o| o.dark == s.dark && same(&o.name, &s.name))
    });
    out.extend(own);
    for skin in &mut out {
        let colors = prefs.colors(skin.dark, &skin.id);
        if !colors.is_empty() {
            skin.recipe.tune(&colors);
            skin.shade = skin.recipe.shade();
        }
    }
    (out, torn)
}

fn hung(theme: &str) -> &'static str {
    match theme {
        "Catppuccin" | "GitHub" => "saturn",
        "Nord" | "One" => "glitch",
        "Solarized" | "Kanagawa" => "horizon",
        "Rosé Pine" | "Dracula" => "victory",
        _ => "athena",
    }
}

pub fn worn_dark(cx: &App) -> bool {
    cx.theme().mode.is_dark()
}

pub fn built_in(name: &str) -> bool {
    SEEDS.iter().any(|s| same(s.0, name))
}

pub fn plain_seed(dark: bool) -> Seed {
    seeded(dark, if dark { SEEDS[0].1 } else { SEEDS[0].2 })
}

pub fn titled(id: &str) -> String {
    id.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(crate::chat::model::capital)
        .collect::<Vec<_>>()
        .join(" ")
}

fn role(name: &Value, vars: &Map<String, Value>, depth: u8) -> Option<u32> {
    if let Some(index) = name.as_u64() {
        return indexed(u8::try_from(index).ok()?);
    }
    let name = name.as_str()?.trim();
    if let Some(next) = vars.get(name).filter(|_| depth < 8) {
        return role(next, vars, depth + 1);
    }
    let digits = name.strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(value),
        3 => Some(
            [8, 4, 0]
                .into_iter()
                .fold(0, |out, shift| (out << 8) | ((value >> shift & 15) * 0x11)),
        ),
        _ => None,
    }
}

fn indexed(index: u8) -> Option<u32> {
    let index = u32::from(index);
    match index {
        0..16 => None,
        16..232 => {
            let level = |n: u32| if n == 0 { 0 } else { n * 40 + 55 };
            let n = index - 16;
            Some(level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6))
        }
        _ => Some(((index - 232) * 10 + 8) * 0x010101),
    }
}

fn curve(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn lab(color: u32) -> [f32; 3] {
    let [r, g, b] = [16, 8, 0].map(|shift| curve((color >> shift & 255) as f32 / 255.));
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub fn unlab([l, a, b]: [f32; 3]) -> u32 {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
    .into_iter()
    .fold(0, |out, c| {
        let c = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        out << 8 | (c.clamp(0., 1.) * 255.).round() as u32
    })
}

pub fn mix(a: u32, b: u32, much: f32) -> u32 {
    let (a, b) = (lab(a), lab(b));
    unlab([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * much))
}

pub fn reach(color: u32, on: &[u32], text: u32, least: f32) -> u32 {
    let [mut l, a, b] = lab(color);
    let step = if luminance(text) > luminance(on[0]) {
        0.01
    } else {
        -0.01
    };
    let mut out = color;
    while on.iter().any(|o| contrast(out, *o) < least) && l > 0. && l < 1. {
        l += step;
        out = unlab([l, a, b]);
    }
    out
}

pub fn luminance(color: u32) -> f32 {
    [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
        .into_iter()
        .map(|(shift, weight)| weight * curve((color >> shift & 255) as f32 / 255.))
        .sum()
}

pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

pub fn derive(seed: Seed) -> Shade {
    let page = seed.page;
    let end = if contrast(0xffffff, page) > contrast(0, page) {
        0xffffff
    } else {
        0
    };
    let text = (0..=20)
        .map(|step| mix(seed.text, end, step as f32 / 20.))
        .find(|c| contrast(*c, page) >= 7.)
        .unwrap_or(end);
    let grey = |much| mix(page, text, much);
    let code = grey(if end == 0 { 0.06 } else { 0.045 });
    let (frame, pick) = (grey(0.09), grey(0.12));
    let accent = reach(seed.accent, &[page, pick], text, 3.);
    let mut on_accent = if contrast(page, accent) > contrast(text, accent) {
        page
    } else {
        text
    };
    if contrast(on_accent, accent) < 4.5 {
        on_accent = if contrast(0xffffff, accent) > contrast(0, accent) {
            0xffffff
        } else {
            0
        };
    }
    let state = |color| reach(color, &[pick], text, 4.6);
    let (add, del, warn) = (state(seed.add), state(seed.del), state(seed.warn));
    let (add_tint, del_tint) = (mix(page, add, 0.14), mix(page, del, 0.14));
    let word = |color| reach(color, &[page, code, add_tint, del_tint], text, 4.6);
    Shade {
        page,
        text,
        mute: reach(grey(0.62), &[pick, add_tint, del_tint], text, 4.6),
        frame,
        code,
        hover: grey(0.07),
        pick,
        line: grey(0.13),
        tick: reach(grey(0.36), &[frame], text, 3.),
        accent,
        accent_text: reach(seed.accent, &[frame], text, 4.6),
        on_accent,
        add,
        del,
        warn,
        key: word(seed.key),
        str: word(seed.str),
        func: word(seed.func),
        kind: word(seed.kind),
        num: word(seed.num),
        side: if hex(page).l < 0.5 {
            mix(page, 0, 0.4)
        } else {
            mix(page, text, 0.05)
        },
    }
}

fn seeded(dark: bool, colors: [u32; 10]) -> Seed {
    let [page, text, accent, del, add, key, str, func, kind, num] = colors;
    Seed {
        page,
        text,
        accent,
        del,
        add,
        warn: if dark { 0xe3b25c } else { 0xb7791f },
        key,
        str,
        func,
        kind,
        num,
    }
}

pub fn translate(theme: &Value) -> Option<(bool, Seed)> {
    let none = Map::new();
    let vars = theme["vars"].as_object().unwrap_or(&none);
    let colors = theme["colors"].as_object()?;
    let get = |name: &str| role(colors.get(name)?, vars, 0);
    let dark = match theme["_mode"].as_str() {
        Some(mode) => mode != "light",
        None => get("surface_bg").is_none_or(|bg| luminance(bg) < 0.2),
    };
    let own = plain_seed(dark);
    let pick = |name: &str, or: u32| get(name).unwrap_or(or);
    let seed = Seed {
        page: pick("surface_bg", own.page),
        text: pick("text_body", own.text),
        accent: pick("accent", own.accent),
        del: pick("error", own.del),
        add: pick("success", own.add),
        warn: pick("warning", own.warn),
        key: pick("hue_magenta", own.key),
        str: pick("hue_green", own.str),
        func: pick("hue_blue", own.func),
        kind: pick("hue_yellow", own.kind),
        num: pick("hue_orange", own.num),
    };
    Some((dark, seed))
}

pub fn parse(color: &Value) -> Option<u32> {
    role(color, &Map::new(), 0)
}

pub fn rgb_of(color: Hsla) -> u32 {
    let color = Rgba::from(color);
    [color.r, color.g, color.b].into_iter().fold(0, |out, c| {
        out << 8 | (c.clamp(0., 1.) * 255.).round() as u32
    })
}

pub fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

fn syntax(shade: &Shade, dark: bool) -> Option<Arc<HighlightTheme>> {
    let mut colors = serde_json::Map::new();
    for (color, names) in [
        (
            shade.key,
            &["keyword", "preproc", "tag", "variable.special"][..],
        ),
        (
            shade.str,
            &["string", "text.literal", "link_uri", "text.code.span"],
        ),
        (shade.func, &["function", "title", "link_text"]),
        (
            shade.kind,
            &["type", "constructor", "enum", "variant", "attribute"],
        ),
        (
            shade.num,
            &[
                "number",
                "boolean",
                "constant",
                "string.escape",
                "string.special",
            ],
        ),
        (
            shade.mute,
            &["comment", "comment.doc", "punctuation", "operator", "label"],
        ),
    ] {
        for name in names {
            colors.insert(
                name.to_string(),
                json!({"color": format!("#{color:06x}ff")}),
            );
        }
    }
    serde_json::from_value(json!({
        "name": "Gray",
        "appearance": if dark { "dark" } else { "light" },
        "style": {"syntax": colors},
    }))
    .ok()
    .map(Arc::new)
}

const BASE: f32 = 0.82;
static SCALE: AtomicU32 = AtomicU32::new(BASE.to_bits());

pub fn scale() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}

pub fn px(at_full: f32) -> Pixels {
    gpui_kit::px(at_full * scale())
}

pub fn paint(skin: &Skin, prefs: &Prefs, window: &mut Window, cx: &mut App) {
    SCALE.store((BASE * prefs.zoom() / 100.).to_bits(), Ordering::Relaxed);
    let (shade, dark) = (&skin.shade, skin.dark);
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, Some(window), cx);
    let lines = prefs.flag(&["lines"], false);
    cx.set_global(Worn {
        shade: *shade,
        density: prefs.density().1,
        corners: prefs.corners(),
        lines,
        moves: prefs.moves(),
        fps: prefs.art_fps(),
        pictures: prefs.pictures().1,
    });
    let accent = hex(shade.accent);
    let page = hex(shade.page);
    let text = hex(shade.text);
    let frame = hex(shade.frame);
    let hover = hex(shade.hover);
    let pick = hex(shade.pick);
    let line = if lines {
        hex(shade.line)
    } else {
        gpui_kit::transparent_black()
    };
    let mute = hex(shade.mute);
    let t = Theme::global_mut(cx);
    if let Some(syntax) = syntax(shade, dark) {
        t.highlight_theme = syntax;
    }
    t.font_family = prefs.text_font();
    t.mono_font_family = prefs.code_font();
    t.font_size = px(prefs.size("text_size", TEXT_SIZE));
    let body = prefs.size("text_size", TEXT_SIZE).max(1.);
    t.mono_font_size = gpui_kit::px(prefs.size("code_size", CODE_SIZE) * 16. / body);
    t.radius = px(prefs.corners());
    t.radius_lg = px(prefs.corners());
    t.shadow = false;
    t.background = page;
    t.foreground = text;
    t.muted = hex(shade.code);
    t.muted_foreground = mute;
    t.border = line;
    t.input = line;
    t.ring = accent;
    t.caret = accent;
    let link = hex(shade.accent_text);
    t.link = link;
    t.link_hover = link;
    t.link_active = link;
    t.primary = accent;
    t.primary_hover = accent;
    t.primary_active = accent;
    t.primary_foreground = hex(shade.on_accent);
    t.accent = hover;
    t.accent_foreground = text;
    t.danger = hex(shade.del);
    t.warning = hex(shade.warn);
    t.success = hex(shade.add);
    t.popover = frame;
    t.popover_foreground = text;
    t.secondary = frame;
    t.secondary_hover = hover;
    t.secondary_active = pick;
    t.secondary_foreground = text;
    t.sidebar = frame;
    t.sidebar_foreground = text;
    t.sidebar_border = line;
    t.list_hover = hover;
    t.list_active = pick;
    t.list_active_border = gpui_kit::transparent_black();
    t.selection = accent.opacity(0.28);
    t.button_primary = accent;
    t.button_primary_hover = hex(mix(shade.accent, shade.page, 0.12));
    t.button_primary_active = hex(mix(shade.accent, shade.page, 0.24));
    t.button_primary_foreground = t.primary_foreground;
    t.table = page;
    t.table_even = if lines { page } else { hex(shade.code) };
    t.table_head = page;
    t.table_head_foreground = mute;
    t.table_row_border = line;
    t.scrollbar_thumb = hex(shade.tick).opacity(0.6);
    t.scrollbar_thumb_hover = hex(shade.tick);
    t.switch = hex(shade.tick);
    t.switch_thumb = if dark { t.foreground } else { page };
    t.tokens = gpui_kit::component::ThemeTokens::from(&t.colors);
    Theme::sync_base(cx);
    cx.refresh_windows();
}

pub struct Ink {
    pub text: Hsla,
    pub mute: Hsla,
    pub frame: Hsla,
    pub code: Hsla,
    pub hover: Hsla,
    pub pick: Hsla,
    pub line: Hsla,
    pub rule: Hsla,
    pub add: Hsla,
    pub del: Hsla,
    pub warn: Hsla,
    pub page: Hsla,
    pub side: Hsla,
    pub mono: SharedString,
    pub mono_size: Pixels,
    pub round: Pixels,
    pub edge: Pixels,
    pub moves: bool,
    pub fps: f32,
    pub pictures: (f32, f32),
    body: Pixels,
    density: f32,
}

impl Ink {
    pub fn size(&self, at_default: f32) -> Pixels {
        self.body * (at_default / TEXT_SIZE)
    }

    pub fn row(&self, at_default: f32) -> Pixels {
        self.size(at_default) * (0.5 + self.density * 0.5)
    }

    pub fn gap(&self, at_default: f32) -> Pixels {
        px(at_default * self.density)
    }
}

pub fn painted(cx: &App) -> bool {
    cx.has_global::<Worn>()
}

pub fn ink(cx: &App) -> Ink {
    let t = cx.theme();
    let worn = *cx.global::<Worn>();
    let shade = worn.shade;
    Ink {
        text: hex(shade.text),
        mute: hex(shade.mute),
        frame: hex(shade.frame),
        code: hex(shade.code),
        hover: hex(shade.hover),
        pick: hex(shade.pick),
        line: hex(shade.line),
        rule: hex(shade.tick).opacity(0.6),
        add: hex(shade.add),
        del: hex(shade.del),
        warn: hex(shade.warn),
        page: hex(shade.page),
        side: hex(shade.side),
        mono: t.mono_font_family.clone(),
        mono_size: t.font_size * (f32::from(t.mono_font_size) / 16.),
        round: px(worn.corners),
        edge: px(if worn.lines { 1. } else { 0. }),
        moves: worn.moves && !cx.reduce_motion(),
        fps: worn.fps,
        pictures: worn.pictures,
        body: t.font_size,
        density: worn.density,
    }
}

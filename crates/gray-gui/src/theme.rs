use std::sync::Arc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::app::Act;
use crate::prefs::{CODE_SIZE, Prefs, TEXT_SIZE, gray_home, theme_key};

#[derive(Clone, Copy)]
pub struct Shade {
    pub background: u32,
    pub surface: u32,
    raised: u32,
    pub line: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    accent_ink: u32,
    signal: u32,
    success: u32,
    pub keyword: u32,
    pub string: u32,
    pub function: u32,
    kind: u32,
    number: u32,
}

struct Palette {
    name: &'static str,
    dark: Shade,
    light: Shade,
}

#[derive(Clone)]
pub struct Skin {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub shade: Shade,
}

impl Skin {
    pub fn wear(&self) -> Act {
        Act::Set(
            theme_key(self.dark),
            (self.id != "Gray").then(|| json!(self.id)),
        )
    }
}

const SEEDS: [(&str, [u32; 11], [u32; 11]); 8] = [
    (
        "Nord",
        [
            0x2e3440, 0xe5e9f0, 0xa3abba, 0x88c0d0, 0xbf616a, 0xa3be8c, 0x81a1c1, 0xa3be8c,
            0x88c0d0, 0x8fbcbb, 0xb48ead,
        ],
        [
            0xeceff4, 0x2e3440, 0x4c566a, 0x5e81ac, 0xbf616a, 0x6f8758, 0x5e81ac, 0x6f8758,
            0x3b7c8c, 0x4f8584, 0x8d6886,
        ],
    ),
    (
        "Gruvbox",
        [
            0x282828, 0xebdbb2, 0xa89984, 0xfe8019, 0xfb4934, 0xb8bb26, 0xfb4934, 0xb8bb26,
            0x8ec07c, 0xfabd2f, 0xd3869b,
        ],
        [
            0xfbf1c7, 0x3c3836, 0x7c6f64, 0xaf3a03, 0x9d0006, 0x79740e, 0x9d0006, 0x79740e,
            0x427b58, 0xb57614, 0x8f3f71,
        ],
    ),
    (
        "Tokyo Night",
        [
            0x1a1b26, 0xc0caf5, 0x9aa5ce, 0x7aa2f7, 0xf7768e, 0x9ece6a, 0xbb9af7, 0x9ece6a,
            0x7aa2f7, 0x2ac3de, 0xff9e64,
        ],
        [
            0xe1e2e7, 0x273153, 0x565a6e, 0x2e7de9, 0xc94060, 0x587539, 0x9854f1, 0x587539,
            0x2e7de9, 0x007197, 0xb15c00,
        ],
    ),
    (
        "Solarized",
        [
            0x002b36, 0x93a1a1, 0x839496, 0x268bd2, 0xdc322f, 0x859900, 0x859900, 0x2aa198,
            0x268bd2, 0xb58900, 0xd33682,
        ],
        [
            0xfdf6e3, 0x586e75, 0x657b83, 0x268bd2, 0xdc322f, 0x859900, 0x859900, 0x2aa198,
            0x268bd2, 0xb58900, 0xd33682,
        ],
    ),
    (
        "GitHub",
        [
            0x0d1117, 0xe6edf3, 0x8d96a0, 0x4493f8, 0xf85149, 0x3fb950, 0xff7b72, 0xa5d6ff,
            0xd2a8ff, 0xffa657, 0x79c0ff,
        ],
        [
            0xffffff, 0x1f2328, 0x59636e, 0x0969da, 0xd1242f, 0x1a7f37, 0xcf222e, 0x0a3069,
            0x8250df, 0x953800, 0x0550ae,
        ],
    ),
    (
        "One",
        [
            0x282c34, 0xabb2bf, 0x8b929e, 0x61afef, 0xe06c75, 0x98c379, 0xc678dd, 0x98c379,
            0x61afef, 0xe5c07b, 0xd19a66,
        ],
        [
            0xfafafa, 0x383a42, 0x696c77, 0x4078f2, 0xe45649, 0x50a14f, 0xa626a4, 0x50a14f,
            0x4078f2, 0xc18401, 0x986801,
        ],
    ),
    (
        "Kanagawa",
        [
            0x1f1f28, 0xdcd7ba, 0x9c9a8a, 0x7e9cd8, 0xe46876, 0x98bb6c, 0x957fb8, 0x98bb6c,
            0x7e9cd8, 0x7aa89f, 0xffa066,
        ],
        [
            0xf2ecbc, 0x545464, 0x716e61, 0x4d699b, 0xc84053, 0x6f894e, 0x624c83, 0x6f894e,
            0x4d699b, 0x597b75, 0xb35b79,
        ],
    ),
    (
        "Dracula",
        [
            0x282a36, 0xf8f8f2, 0xb1b6cf, 0xbd93f9, 0xff5555, 0x50fa7b, 0xff79c6, 0xf1fa8c,
            0x50fa7b, 0x8be9fd, 0xbd93f9,
        ],
        [
            0xfffbeb, 0x1f1f1f, 0x6c664b, 0x644ac9, 0xcb3a2a, 0x14710a, 0xa3144d, 0x846e15,
            0x14710a, 0x036a96, 0x644ac9,
        ],
    ),
];

const PALETTES: [Palette; 4] = [
    Palette {
        name: "Gray",
        dark: Shade {
            background: 0x1a1a19,
            surface: 0x121211,
            raised: 0x242423,
            line: 0x2f2f2d,
            ink: 0xecebe8,
            muted: 0x9a9892,
            accent: 0xd4a373,
            accent_ink: 0x17130f,
            signal: 0xe07b66,
            success: 0x8fb573,
            keyword: 0xc8a0d8,
            string: 0xa3bf7f,
            function: 0x8ab4d8,
            kind: 0xe0b070,
            number: 0xd99a7a,
        },
        light: Shade {
            background: 0xffffff,
            surface: 0xf4f3f0,
            raised: 0xffffff,
            line: 0xe5e3de,
            ink: 0x24221f,
            muted: 0x62605a,
            accent: 0x97622f,
            accent_ink: 0xffffff,
            signal: 0xb34f3e,
            success: 0x4a7532,
            keyword: 0x8a4fa3,
            string: 0x4a7532,
            function: 0x2f6aa8,
            kind: 0x8f5d14,
            number: 0xae522f,
        },
    },
    Palette {
        name: "Catppuccin",
        dark: Shade {
            background: 0x1e1e2e,
            surface: 0x181825,
            raised: 0x272739,
            line: 0x313244,
            ink: 0xcdd6f4,
            muted: 0xa6adc8,
            accent: 0xcba6f7,
            accent_ink: 0x11111b,
            signal: 0xf38ba8,
            success: 0xa6e3a1,
            keyword: 0xcba6f7,
            string: 0xa6e3a1,
            function: 0x89b4fa,
            kind: 0xf9e2af,
            number: 0xfab387,
        },
        light: Shade {
            background: 0xeff1f5,
            surface: 0xe6e9ef,
            raised: 0xf8f9fb,
            line: 0xd3d7e0,
            ink: 0x4c4f69,
            muted: 0x57596c,
            accent: 0x8538ea,
            accent_ink: 0xffffff,
            signal: 0xce0f38,
            success: 0x2c761d,
            keyword: 0x8538ea,
            string: 0x2c761d,
            function: 0x1c5ee1,
            kind: 0x985800,
            number: 0xb34200,
        },
    },
    Palette {
        name: "Everforest",
        dark: Shade {
            background: 0x2d353b,
            surface: 0x232a2e,
            raised: 0x343f44,
            line: 0x3d484d,
            ink: 0xd3c6aa,
            muted: 0x9da9a0,
            accent: 0xa7c080,
            accent_ink: 0x232a2e,
            signal: 0xe67e80,
            success: 0xa7c080,
            keyword: 0xe67e80,
            string: 0xdbbc7f,
            function: 0xa7c080,
            kind: 0x7fbbb3,
            number: 0xd699b6,
        },
        light: Shade {
            background: 0xfdf6e3,
            surface: 0xf4f0d9,
            raised: 0xfffbef,
            line: 0xe6e2cc,
            ink: 0x4f5b62,
            muted: 0x576157,
            accent: 0x627300,
            accent_ink: 0xffffff,
            signal: 0xc33936,
            success: 0x627300,
            keyword: 0xc33936,
            string: 0x8b6400,
            function: 0x627300,
            kind: 0x2a7199,
            number: 0xac438c,
        },
    },
    Palette {
        name: "Rosé Pine",
        dark: Shade {
            background: 0x191724,
            surface: 0x12101a,
            raised: 0x232135,
            line: 0x2f2b45,
            ink: 0xe0def4,
            muted: 0x9994b3,
            accent: 0xebbcba,
            accent_ink: 0x191724,
            signal: 0xeb6f92,
            success: 0x9ccfd8,
            keyword: 0x5fa3c0,
            string: 0xf6c177,
            function: 0xebbcba,
            kind: 0x9ccfd8,
            number: 0xc4a7e7,
        },
        light: Shade {
            background: 0xfaf4ed,
            surface: 0xf2e9e1,
            raised: 0xfffaf3,
            line: 0xe4dad2,
            ink: 0x575279,
            muted: 0x5c5971,
            accent: 0xa14c66,
            accent_ink: 0xffffff,
            signal: 0xa74a64,
            success: 0x286983,
            keyword: 0x286983,
            string: 0x945b0c,
            function: 0xa1504c,
            kind: 0x3c707b,
            number: 0x745f8e,
        },
    },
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

pub fn skins(prefs: &Prefs) -> Vec<Skin> {
    let mut out = Vec::new();
    let drawn = PALETTES.iter().map(|p| (p.name, p.dark, p.light));
    let grown = SEEDS
        .iter()
        .map(|(name, dark, light)| (*name, seeded(true, *dark), seeded(false, *light)));
    for (name, dark, light) in drawn.chain(grown) {
        for (dark, shade) in [(true, dark), (false, light)] {
            out.push(Skin {
                id: name.into(),
                name: name.into(),
                dark,
                shade,
            });
        }
    }
    let files = std::fs::read_dir(gray_home().join("themes"));
    let mut own: Vec<Skin> = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| {
            let theme: Value = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
            let id = p.file_stem()?.to_string_lossy().to_string();
            let (dark, shade) = translate(&theme)?;
            Some(Skin {
                name: titled(&id),
                id,
                dark,
                shade,
            })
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
        skin.shade = recolor(skin.shade, &prefs.colors(skin.dark, &skin.id));
    }
    out
}

pub fn titled(id: &str) -> String {
    id.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            let first = chars.next().into_iter().flat_map(char::to_uppercase);
            first.chain(chars).collect::<String>()
        })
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

fn mix(a: u32, b: u32, much: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let (a, b) = ((a >> shift & 255) as f32, (b >> shift & 255) as f32);
        out | ((a + (b - a) * much).round() as u32) << shift
    })
}

fn luminance(color: u32) -> f32 {
    [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
        .into_iter()
        .map(|(shift, weight)| {
            let c = (color >> shift & 255) as f32 / 255.;
            weight
                * if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
        })
        .sum()
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

fn legible(color: u32, on: u32, least: f32) -> u32 {
    let end = if contrast(0xffffff, on) > contrast(0, on) {
        0xffffff
    } else {
        0
    };
    (0..=20)
        .map(|step| mix(color, end, step as f32 / 20.))
        .find(|c| contrast(*c, on) >= least)
        .unwrap_or(end)
}

fn pick_ink(accent: u32) -> u32 {
    if contrast(0xffffff, accent) >= contrast(0x111111, accent) {
        0xffffff
    } else {
        0x111111
    }
}

fn derive(wish: Shade, raised: Option<u32>) -> Shade {
    let background = wish.background;
    let dark = contrast(0xffffff, background) > contrast(0, background);
    let ink = legible(wish.ink, background, 7.);
    let raised = raised
        .filter(|raised| contrast(ink, *raised) >= 7.)
        .unwrap_or_else(|| {
            if dark {
                mix(background, ink, 0.05)
            } else {
                mix(background, 0xffffff, 0.6)
            }
        });
    let surface = if dark {
        mix(background, 0, 0.28)
    } else {
        mix(background, ink, 0.045)
    };
    let hardest = if dark { background } else { surface };
    let tint = |color: u32| legible(color, hardest, 4.5);
    let accent = tint(wish.accent);
    Shade {
        background,
        surface,
        raised,
        line: mix(background, ink, 0.12),
        ink,
        muted: tint(wish.muted),
        accent,
        accent_ink: pick_ink(accent),
        signal: tint(wish.signal),
        success: tint(wish.success),
        keyword: tint(wish.keyword),
        string: tint(wish.string),
        function: tint(wish.function),
        kind: tint(wish.kind),
        number: tint(wish.number),
    }
}

fn seeded(dark: bool, colors: [u32; 11]) -> Shade {
    let [
        background,
        ink,
        muted,
        accent,
        signal,
        success,
        keyword,
        string,
        function,
        kind,
        number,
    ] = colors;
    let wish = Shade {
        background,
        ink,
        muted,
        accent,
        signal,
        success,
        keyword,
        string,
        function,
        kind,
        number,
        ..plain(dark)
    };
    derive(wish, None)
}

fn plain(dark: bool) -> Shade {
    if dark {
        PALETTES[0].dark
    } else {
        PALETTES[0].light
    }
}

fn translate(theme: &Value) -> Option<(bool, Shade)> {
    let none = Map::new();
    let vars = theme["vars"].as_object().unwrap_or(&none);
    let colors = theme["colors"].as_object()?;
    let get = |name: &str| role(colors.get(name)?, vars, 0);
    let dark = match theme["_mode"].as_str() {
        Some(mode) => mode != "light",
        None => get("surface_bg").is_none_or(|bg| luminance(bg) < 0.2),
    };
    let own = plain(dark);
    let wish = Shade {
        background: get("surface_bg").unwrap_or(own.background),
        ink: get("text_body").unwrap_or(own.ink),
        muted: get("text_muted").unwrap_or(own.muted),
        accent: get("accent").unwrap_or(own.accent),
        signal: get("error").unwrap_or(own.signal),
        success: get("success").unwrap_or(own.success),
        keyword: get("hue_magenta").unwrap_or(own.keyword),
        string: get("hue_green").unwrap_or(own.string),
        function: get("hue_blue").unwrap_or(own.function),
        kind: get("hue_yellow").unwrap_or(own.kind),
        number: get("hue_orange").unwrap_or(own.number),
        ..own
    };
    Some((dark, derive(wish, get("raised_bg"))))
}

pub fn parse(color: &Value) -> Option<u32> {
    role(color, &Map::new(), 0)
}

fn recolor(shade: Shade, colors: &Map<String, Value>) -> Shade {
    let get = |name: &str| parse(colors.get(name)?);
    let (background, ink, accent) = (get("background"), get("text"), get("accent"));
    let wish = Shade {
        background: background.unwrap_or(shade.background),
        ink: ink.unwrap_or(shade.ink),
        accent: accent.unwrap_or(shade.accent),
        ..shade
    };
    let made = derive(wish, None);
    if background.is_some() || ink.is_some() {
        return made;
    }
    if accent.is_none() {
        return shade;
    }
    Shade {
        accent: made.accent,
        accent_ink: made.accent_ink,
        ..shade
    }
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
            shade.keyword,
            &["keyword", "preproc", "tag", "variable.special"][..],
        ),
        (
            shade.string,
            &["string", "text.literal", "link_uri", "text.code.span"],
        ),
        (shade.function, &["function", "title", "link_text"]),
        (
            shade.kind,
            &["type", "constructor", "enum", "variant", "attribute"],
        ),
        (
            shade.number,
            &[
                "number",
                "boolean",
                "constant",
                "string.escape",
                "string.special",
            ],
        ),
        (
            shade.muted,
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

pub fn paint(skin: &Skin, prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let (shade, dark) = (&skin.shade, skin.dark);
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, Some(window), cx);
    let accent = hex(shade.accent);
    let bg = hex(shade.background);
    let ink = hex(shade.ink);
    let raised = hex(shade.raised);
    let line = hex(shade.line);
    let t = Theme::global_mut(cx);
    if let Some(syntax) = syntax(shade, dark) {
        t.highlight_theme = syntax;
    }
    t.font_family = prefs.text_font();
    t.mono_font_family = prefs.code_font();
    t.font_size = px(prefs.size("text_size", TEXT_SIZE));
    t.mono_font_size = px(prefs.size("code_size", CODE_SIZE));
    t.radius = px(8.);
    t.radius_lg = px(14.);
    t.background = bg;
    t.foreground = ink;
    t.muted = bg.blend(ink.opacity(0.06));
    t.muted_foreground = hex(shade.muted);
    t.border = line;
    t.input = line;
    t.ring = accent;
    t.caret = accent;
    t.link = accent;
    t.link_hover = accent;
    t.link_active = accent;
    t.primary = accent;
    t.primary_hover = accent.opacity(0.88);
    t.primary_active = accent.opacity(0.76);
    t.primary_foreground = hex(shade.accent_ink);
    t.accent = ink.opacity(0.08);
    t.accent_foreground = ink;
    t.danger = hex(shade.signal);
    t.warning = accent;
    t.success = hex(shade.success);
    t.popover = raised;
    t.popover_foreground = ink;
    t.secondary = ink.opacity(0.06);
    t.secondary_hover = ink.opacity(0.10);
    t.secondary_active = ink.opacity(0.14);
    t.secondary_foreground = ink;
    t.sidebar = hex(shade.surface);
    t.sidebar_foreground = ink;
    t.sidebar_border = line;
    t.list_hover = ink.opacity(0.05);
    t.list_active = ink.opacity(0.09);
    t.list_active_border = gpui_kit::transparent_black();
    t.selection = accent.opacity(0.30);
    t.button_primary = accent;
    t.button_primary_hover = accent.opacity(0.88);
    t.button_primary_active = accent.opacity(0.76);
    t.button_primary_foreground = t.primary_foreground;
    t.table = bg;
    t.table_even = bg;
    t.table_head = t.sidebar;
    t.table_head_foreground = t.muted_foreground;
    t.table_row_border = line;
    t.scrollbar_thumb = ink.opacity(0.18);
    t.scrollbar_thumb_hover = ink.opacity(0.32);
    t.switch = ink.opacity(0.28);
    t.switch_thumb = bg;
    t.tokens = gpui_kit::component::ThemeTokens::from(&t.colors);
    cx.refresh_windows();
}

pub struct Ink {
    pub primary: Hsla,
    pub second: Hsla,
    pub third: Hsla,
    pub caption: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub base: Hsla,
    pub side: Hsla,
    pub raised: Hsla,
    pub mono: SharedString,
    pub code: Pixels,
    text: Pixels,
}

impl Ink {
    pub fn size(&self, at_default: f32) -> Pixels {
        self.text * (at_default / TEXT_SIZE)
    }
}

pub fn ink(cx: &App) -> Ink {
    let t = cx.theme();
    Ink {
        primary: t.foreground,
        second: t.foreground.opacity(0.82),
        third: t.muted_foreground,
        caption: t.muted_foreground.opacity(0.85),
        hover: t.list_hover,
        active: t.list_active,
        line: t.border,
        accent: t.primary,
        danger: t.danger,
        success: t.success,
        base: t.background,
        side: t.sidebar,
        raised: t.popover,
        mono: t.mono_font_family.clone(),
        code: t.mono_font_size,
        text: t.font_size,
    }
}

use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::*;
use serde_json::Value;

fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

pub fn apply(dark: bool, window: Option<&mut Window>, cx: &mut App) {
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        window,
        cx,
    );
    let custom: Value = std::fs::read(crate::data_dir().join("theme.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let custom = &custom[if dark { "dark" } else { "light" }];
    let color = |name: &str, on_dark: u32, on_light: u32| {
        custom[name]
            .as_str()
            .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
            .map(hex)
            .unwrap_or(hex(if dark { on_dark } else { on_light }))
    };
    let accent = color("accent", 0xd4a373, 0xa9713a);
    let accent_ink = color("accent_ink", 0x000000, 0xffffff);
    let bg = color("background", 0x000000, 0xf7f6f4);
    let ink = color("ink", 0xeceae7, 0x2b2a28);
    let side = color("surface", 0x0b0b0d, 0xefeeeb);
    let raised = color("raised", 0x141417, 0xfdfcfb);
    let line = color("line", 0x232329, 0xdddbd7);
    let muted = color("muted", 0x8b8a86, 0x696763);
    let signal = color("signal", 0xd0705c, 0xb7513f);
    let t = Theme::global_mut(cx);
    t.font_family = "Plus Jakarta Sans".into();
    t.mono_font_family = "CommitMono".into();
    t.font_size = px(14.);
    t.mono_font_size = px(12.);
    t.radius = px(6.);
    t.radius_lg = px(12.);
    t.background = bg;
    t.foreground = ink;
    t.muted = bg.blend(ink.opacity(0.06));
    t.muted_foreground = muted;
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
    t.primary_foreground = accent_ink;
    t.accent = ink.opacity(0.08);
    t.accent_foreground = ink;
    t.danger = signal;
    t.warning = accent;
    t.success = hex(if dark { 0x8fb573 } else { 0x4f7a35 });
    t.popover = raised;
    t.popover_foreground = ink;
    t.secondary = ink.opacity(0.06);
    t.secondary_hover = ink.opacity(0.10);
    t.secondary_active = ink.opacity(0.14);
    t.secondary_foreground = ink;
    t.sidebar = side;
    t.sidebar_foreground = ink;
    t.sidebar_border = line;
    t.list_hover = ink.opacity(0.06);
    t.list_active = ink.opacity(0.10);
    t.list_active_border = gpui_kit::transparent_black();
    t.selection = accent.opacity(0.30);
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
}

pub fn ink(cx: &App) -> Ink {
    let t = cx.theme();
    Ink {
        primary: t.foreground,
        second: t.foreground.opacity(0.78),
        third: t.muted_foreground,
        caption: t.muted_foreground.opacity(0.65),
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
    }
}

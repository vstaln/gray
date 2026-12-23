use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, Kinds, Tab};
use crate::icons::GIcon;
use crate::model::Fold;
use crate::prefs::{CODE_SIZE, DENSITIES, TEXT_SIZE, WIDTHS, label, looks, number};
use crate::theme::{Ink, Mode, Skin, hex, ink, titled};
use crate::view::spinner;
use crate::views::{self, Place};

const TABS: [(&str, Tab); 4] = [
    ("Layout", Tab::Layout),
    ("Appearance", Tab::Appearance),
    ("Shortcuts", Tab::Shortcuts),
    ("Plugins", Tab::Plugins),
];

const TILES: usize = 5;

pub fn row(title: impl Into<SharedString>, control: impl IntoElement, ink: &Ink) -> Div {
    h_flex()
        .min_h(ink.row(44.))
        .py(ink.gap(4.))
        .gap(px(16.))
        .justify_between()
        .border_b(ink.edge)
        .border_color(ink.line)
        .child(div().min_w_0().child(title.into()))
        .child(div().flex_none().child(control))
}

pub fn section(title: &'static str, ink: &Ink) -> Div {
    div()
        .pt(ink.gap(28.))
        .pb(ink.gap(6.))
        .text_size(ink.size(16.))
        .font_weight(FontWeight::MEDIUM)
        .child(title)
}

fn shown(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), Into::into)
}

impl Gray {
    fn segments(
        &self,
        id: String,
        options: Vec<(String, bool, Act)>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let ring = cx.theme().ring;
        let mut out = h_flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded(ink.round)
            .bg(ink.code);
        for (name, on, act) in options {
            out = out.child(
                h_flex()
                    .id(SharedString::from(format!("{id}-{name}")))
                    .h(ink.row(28.))
                    .rounded(ink.round)
                    .px(px(12.))
                    .tab_index(0)
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(ring))
                    .text_size(ink.size(13.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.mute })
                    .when(on, |s| s.bg(ink.pick))
                    .when(!on, |s| s.hover(|s| s.text_color(ink.text)))
                    .child(name)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            );
        }
        out
    }

    fn options(
        &self,
        at: Vec<&'static str>,
        now: &str,
        options: &[(&str, &str)],
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = at.join("-");
        let options = options
            .iter()
            .map(|(name, value)| {
                let act = Act::Set(at.clone(), Some(json!(value)));
                (name.to_string(), value.eq_ignore_ascii_case(now), act)
            })
            .collect();
        self.segments(id, options, ink, cx)
    }

    fn switch(
        &self,
        name: &'static str,
        at: Vec<&'static str>,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(name)
            .checked(on)
            .accessibility_label(name)
            .on_change(cx.listener(move |this, on: &bool, window, cx| {
                this.act(Act::Set(at.clone(), Some(json!(on))), window, cx)
            }))
    }

    fn stepper(
        &self,
        key: &'static str,
        size: f32,
        (low, high): (f32, f32),
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let step = |sign: &'static str, by: f32| {
            let to = size + by;
            Button::new(SharedString::from(format!("{key}{sign}")))
                .ghost()
                .small()
                .label(sign)
                .disabled(!(low..=high).contains(&to))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Set(vec![key], Some(number(to))), window, cx)
                }))
        };
        h_flex()
            .gap(px(4.))
            .child(step("−", -1.))
            .child(
                div()
                    .w(px(28.))
                    .text_center()
                    .text_color(ink.text)
                    .child(format!("{size}")),
            )
            .child(step("+", 1.))
    }

    fn font(
        &self,
        kind: Kinds,
        name: SharedString,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ring = cx.theme().ring;
        h_flex()
            .id(SharedString::from(format!("{kind:?}")))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .h(ink.size(28.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(ink.round)
            .cursor_pointer()
            .text_color(ink.text)
            .hover(|s| s.bg(ink.hover))
            .font_family(name.clone())
            .child(name)
            .child(Icon::new(GIcon::ChevronDown).size(px(10.)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
            .into_any_element()
    }

    fn tile(&self, skin: &Skin, on: bool, ink: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let shade = &skin.shade;
        let bar = |color: u32, width: f32| div().h(px(4.)).w(px(width)).bg(hex(color));
        let act = skin.wear();
        v_flex()
            .id(SharedString::from(format!("theme-{}", skin.id)))
            .w(px(124.))
            .gap(px(6.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .child(
                h_flex()
                    .h(px(72.))
                    .overflow_hidden()
                    .border_2()
                    .rounded(ink.round)
                    .border_color(if on { ink.text } else { hex(shade.page) })
                    .bg(hex(shade.page))
                    .child(div().w(px(26.)).h_full().flex_none().bg(hex(shade.side)))
                    .child(
                        v_flex()
                            .flex_1()
                            .px(px(10.))
                            .gap(px(6.))
                            .child(bar(shade.text, 58.))
                            .child(bar(shade.mute, 40.))
                            .child(
                                h_flex()
                                    .gap(px(4.))
                                    .child(bar(shade.key, 14.))
                                    .child(bar(shade.func, 22.))
                                    .child(bar(shade.str, 16.)),
                            )
                            .child(bar(shade.accent, 24.)),
                    ),
            )
            .child(
                div()
                    .px(px(2.))
                    .truncate()
                    .text_size(ink.size(12.))
                    .text_color(if on { ink.text } else { ink.mute })
                    .child(skin.name.clone()),
            )
    }

    fn appearance(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let dark = cx.theme().mode.is_dark();
        let mode = self.prefs.mode();
        let modes = Mode::ALL
            .into_iter()
            .map(|m| {
                let act = Act::Set(vec!["mode"], Some(json!(m.name().to_lowercase())));
                (m.name().to_string(), m == mode, act)
            })
            .collect();
        let chosen = self.skin(dark).map(|s| s.id.clone());
        let mut tiles = h_flex().flex_wrap().items_start().gap(px(12.)).py(px(16.));
        let all: Vec<&Skin> = self.skins.iter().filter(|s| s.dark == dark).collect();
        let mut few: Vec<&Skin> = all.iter().copied().take(TILES).collect();
        if let Some(own) = all.iter().find(|s| Some(&s.id) == chosen.as_ref())
            && !few.iter().any(|s| s.id == own.id)
        {
            few.pop();
            few.push(own);
        }
        for skin in few {
            let on = chosen.as_ref().is_some_and(|c| *c == skin.id);
            tiles = tiles.child(self.tile(skin, on, ink, cx));
        }
        let mut colors = h_flex()
            .flex_wrap()
            .justify_end()
            .gap_x(px(16.))
            .gap_y(px(8.));
        if !self.colors(cx).is_empty() {
            colors = colors.child(
                Button::new("uncolor")
                    .ghost()
                    .small()
                    .label("Reset")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::Uncolor, window, cx)),
                    ),
            );
        }
        for (name, state) in &self.swatches {
            let title = titled(name);
            colors = colors.child(
                h_flex()
                    .gap(px(8.))
                    .text_color(ink.text)
                    .child(
                        div().p(px(2.)).bg(ink.pick).child(
                            ColorPicker::new(state)
                                .small()
                                .anchor(Anchor::TopRight)
                                .accessibility_label(title.clone()),
                        ),
                    )
                    .child(title),
            );
        }
        v_flex()
            .child(section("Look", ink))
            .child(self.look(ink, cx))
            .child(section("Colors", ink))
            .child(row(
                "Mode",
                self.segments("mode".into(), modes, ink, cx),
                ink,
            ))
            .child(tiles)
            .child(row(
                "More themes",
                Button::new("all-themes")
                    .ghost()
                    .label(format!("Browse all {}", all.len()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(Act::Pick(Kinds::Themes), window, cx)
                    })),
                ink,
            ))
            .child(row("Your colors", colors, ink))
            .child(section("Text", ink))
            .child(row(
                "Text",
                h_flex()
                    .gap(px(8.))
                    .child(self.font(Kinds::TextFonts, self.prefs.text_font(), ink, cx))
                    .child(self.stepper(
                        "text_size",
                        self.prefs.size("text_size", TEXT_SIZE),
                        (10., 22.),
                        ink,
                        cx,
                    )),
                ink,
            ))
            .child(row(
                "Code",
                h_flex()
                    .gap(px(8.))
                    .child(self.font(Kinds::CodeFonts, self.prefs.code_font(), ink, cx))
                    .child(self.stepper(
                        "code_size",
                        self.prefs.size("code_size", CODE_SIZE),
                        (10., 22.),
                        ink,
                        cx,
                    )),
                ink,
            ))
            .child(section("Shapes", ink))
            .child(row(
                "Rounded corners",
                self.stepper("corners", self.prefs.corners(), (0., 24.), ink, cx),
                ink,
            ))
            .child(row(
                "Divider lines",
                self.switch(
                    "Divider lines",
                    vec!["lines"],
                    self.prefs.flag(&["lines"], false),
                    cx,
                ),
                ink,
            ))
    }

    fn look(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let worn = self.prefs.look();
        let name = worn.unwrap_or("None").to_string();
        let ring = cx.theme().ring;
        let picker = h_flex()
            .id("looks")
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .h(ink.row(28.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(ink.round)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover))
            .child(name)
            .child(Icon::new(GIcon::ChevronDown).size(px(12.)))
            .on_click(
                cx.listener(|this, _, window, cx| this.open_picker(Kinds::Looks, window, cx)),
            );
        let typed = !self.look_name.read(cx).value().trim().is_empty();
        let save = h_flex()
            .gap(px(8.))
            .child(
                div()
                    .w(px(220.))
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .child(Input::new(&self.look_name).appearance(false)),
            )
            .child(
                Button::new("save-look")
                    .label("Save")
                    .disabled(!typed)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::SaveLook, window, cx)),
                    ),
            );
        let reset = match worn {
            Some(name) => format!("Undo changes made on top of {name}"),
            None => "Go back to Gray's own look".into(),
        };
        let plain = self.prefs.plain();
        let style = if plain { "plain" } else { "gray" };
        let bar = if self.prefs.dithered() {
            "dither"
        } else {
            "plain"
        };
        v_flex()
            .child(row(
                "Style",
                self.options(
                    vec!["style"],
                    style,
                    &[("Gray", "gray"), ("Plain", "plain")],
                    ink,
                    cx,
                ),
                ink,
            ))
            .when(!plain, |s| {
                s.child(row(
                    "Background",
                    self.options(
                        vec!["art"],
                        &self.prefs.art_name(),
                        &[
                            ("Athena", "athena"),
                            ("Saturn", "saturn"),
                            ("Glitch", "glitch"),
                            ("Horizon", "horizon"),
                            ("Victory", "victory"),
                            ("None", "none"),
                        ],
                        ink,
                        cx,
                    ),
                    ink,
                ))
                .when(self.prefs.art().is_some(), |s| {
                    s.child(row(
                        "Background in chats",
                        self.options(
                            vec!["art_in_chats"],
                            if self.prefs.art_in_chats() {
                                "dimmed"
                            } else {
                                "off"
                            },
                            &[("Dimmed", "dimmed"), ("Off", "off")],
                            ink,
                            cx,
                        ),
                        ink,
                    ))
                })
                .child(row(
                    "Top bar",
                    self.options(
                        vec!["bar"],
                        bar,
                        &[("Dither", "dither"), ("Plain", "plain")],
                        ink,
                        cx,
                    ),
                    ink,
                ))
            })
            .when(worn.is_some() || !looks().is_empty(), |s| {
                s.child(row("Saved look", picker, ink))
            })
            .child(row("Save the current look", save, ink))
            .when(self.prefs.differs(), |s| {
                s.child(row(
                    reset,
                    Button::new("clear").ghost().label("Reset").on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::Clear, window, cx)),
                    ),
                    ink,
                ))
            })
    }

    fn layout(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let homes: Vec<(&str, &str)> = [
            ("Inbox", "inbox"),
            ("New session", "new"),
            ("Last session", "last"),
        ]
        .into();
        let widths = WIDTHS.map(|(name, _)| (name, name));
        let sizes = DENSITIES.map(|(name, _)| (name, name));
        let lower =
            |at: &'static str, options: &[(&str, &str)], now: &str, cx: &mut Context<Self>| {
                let options = options
                    .iter()
                    .map(|(name, value)| {
                        let act = Act::Set(vec![at], Some(json!(value.to_lowercase())));
                        (name.to_string(), *value == now, act)
                    })
                    .collect();
                self.segments(at.into(), options, ink, cx)
            };
        let sides = [("Left", "left"), ("Right", "right")];
        let side = if self.prefs.sidebar_left() {
            "left"
        } else {
            "right"
        };
        let pane = if self.prefs.pane_right() {
            "right"
        } else {
            "left"
        };
        let steps = self.prefs.steps();
        let shown = |mode| match mode {
            Fold::Hidden => "hidden",
            Fold::Folded => "folded",
            Fold::Open => "open",
        };
        let modes = [("Hidden", "hidden"), ("Folded", "folded"), ("Open", "open")];
        let asked = if self.prefs.headline() {
            "headline"
        } else {
            "bubble"
        };
        let width = lower("width", &widths, self.prefs.width().0, cx);
        let density = lower("density", &sizes, self.prefs.density().0, cx);
        v_flex()
            .child(section("Window", ink))
            .child(row(
                "Gray opens on",
                self.options(vec!["home"], self.prefs.home(), &homes, ink, cx),
                ink,
            ))
            .child(row("Spacing", density, ink))
            .child(row(
                "Side pane",
                self.options(vec!["pane", "side"], pane, &sides, ink, cx),
                ink,
            ))
            .child(row(
                "Notifications",
                self.switch("Notifications", vec!["notify"], self.prefs.notify(), cx),
                ink,
            ))
            .child(section("Conversation", ink))
            .child(row(
                "Your messages",
                self.options(
                    vec!["question"],
                    asked,
                    &[("Bubble", "bubble"), ("Headline", "headline")],
                    ink,
                    cx,
                ),
                ink,
            ))
            .child(row("Width", width, ink))
            .child(row(
                "Thinking",
                self.options(vec!["thinking"], shown(steps.thinking), &modes, ink, cx),
                ink,
            ))
            .child(row(
                "Tools",
                self.options(vec!["tools"], shown(steps.tools), &modes, ink, cx),
                ink,
            ))
            .child(section("Sidebar", ink))
            .child(row(
                "Side",
                self.options(vec!["sidebar", "side"], side, &sides, ink, cx),
                ink,
            ))
            .child(row(
                "Group sessions by",
                self.options(
                    vec!["sidebar", "group"],
                    self.prefs.group(),
                    &[
                        ("Date", "date"),
                        ("Project", "project"),
                        ("Nothing", "none"),
                    ],
                    ink,
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Icons",
                self.switch(
                    "Icons",
                    vec!["sidebar", "icons"],
                    self.prefs.flag(&["sidebar", "icons"], true),
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Files",
                self.switch(
                    "Files",
                    vec!["sidebar", "files"],
                    self.prefs.flag(&["sidebar", "files"], false),
                    cx,
                ),
                ink,
            ))
            .child(self.entries(ink, cx))
    }

    fn entries(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let items = self.prefs.items();
        let store = |items: Vec<String>| Act::Set(vec!["sidebar", "items"], Some(json!(items)));
        let mut out = v_flex().pt(ink.gap(8.));
        for (i, item) in items.iter().enumerate() {
            let title = views::find(item, Place::Sidebar).map_or(item.as_str(), |v| v.title);
            let moved = |to: usize| {
                let mut items = items.clone();
                if to < items.len() {
                    items.swap(i, to);
                }
                store(items)
            };
            let mut less = items.clone();
            less.remove(i);
            let arrow = |way: &str, icon, about: &'static str, to: Option<usize>| {
                let act = to.map(moved);
                Button::new(SharedString::from(format!("{way}-{item}")))
                    .ghost()
                    .small()
                    .icon(icon)
                    .tooltip(about)
                    .disabled(act.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(act) = &act {
                            this.act(act.clone(), window, cx)
                        }
                    }))
            };
            let up = arrow("up", GIcon::ArrowUp, "Move up", i.checked_sub(1));
            let down = arrow(
                "down",
                GIcon::ArrowDown,
                "Move down",
                Some(i + 1).filter(|n| *n < items.len()),
            );
            let control = h_flex()
                .gap(px(6.))
                .child(up)
                .child(down)
                .child(self.placed(item, title, true, store(less), cx));
            out = out.child(row(title.to_string(), control, ink));
        }
        for view in views::at(Place::Sidebar) {
            if items.iter().any(|i| i == view.id) {
                continue;
            }
            let mut more = items.clone();
            more.push(view.id.into());
            let control = self.placed(view.id, view.title, false, store(more), cx);
            out = out.child(row(view.title, control, ink).text_color(ink.mute));
        }
        out.child(
            h_flex().py(ink.gap(8.)).ml(px(-8.)).child(
                Button::new("place")
                    .ghost()
                    .small()
                    .icon(GIcon::Plus)
                    .label("Add a command to the sidebar")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_picker(Kinds::Placeable, window, cx)
                    })),
            ),
        )
    }

    fn placed(&self, id: &str, title: &str, on: bool, act: Act, cx: &mut Context<Self>) -> Switch {
        Switch::new(SharedString::from(format!("item-{id}")))
            .checked(on)
            .accessibility_label(title.to_string())
            .on_change(
                cx.listener(move |this, _: &bool, window, cx| this.act(act.clone(), window, cx)),
            )
    }

    fn shortcuts(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex().pt(ink.gap(16.));
        let mut listed = self.prefs.shortcuts();
        if let Some(id) = &self.recording
            && listed.iter().all(|s| s.id != *id)
        {
            listed.push(crate::prefs::Shortcut {
                id: id.clone(),
                title: id.clone(),
                keys: None,
                changed: false,
            });
        }
        for shortcut in listed {
            let live = self.recording.as_ref() == Some(&shortcut.id);
            let keys = shortcut.keys.as_deref().map(label);
            let (record, unset) = (shortcut.id.clone(), shortcut.id.clone());
            let command = shortcut.id.starts_with('/');
            let chip = h_flex()
                .id(SharedString::from(format!("keys-{}", shortcut.id)))
                .h(ink.size(28.))
                .min_w(px(96.))
                .px(px(10.))
                .justify_center()
                .rounded(ink.round)
                .bg(if live { ink.pick } else { ink.frame })
                .text_size(ink.size(13.))
                .text_color(if keys.is_some() && !live {
                    ink.text
                } else {
                    ink.mute
                })
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .child(match keys {
                    _ if live => "Press keys".into(),
                    Some(keys) => keys,
                    None => "None".into(),
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Record(record.clone()), window, cx)
                }));
            let control = h_flex()
                .gap(px(6.))
                .when(shortcut.changed && !live, |s| {
                    s.child(
                        Button::new(SharedString::from(format!("unset-{}", shortcut.id)))
                            .ghost()
                            .small()
                            .label(if command { "Remove" } else { "Reset" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(Act::Unset(unset.clone()), window, cx)
                            })),
                    )
                })
                .child(chip);
            out = out.child(row(shortcut.title, control, ink));
        }
        out.child(
            h_flex().py(px(14.)).ml(px(-8.)).child(
                Button::new("bind")
                    .ghost()
                    .small()
                    .icon(GIcon::Plus)
                    .label("Shortcut for a command")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_picker(Kinds::Bindable, window, cx)
                    })),
            ),
        )
    }

    fn plugins(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let install = || {
            div()
                .p(px(14.))
                .rounded(ink.round)
                .bg(ink.code)
                .font_family(ink.mono.clone())
                .text_size(ink.mono_size)
                .child("gray plugin install <name>")
        };
        if self.plugins.is_empty() {
            return v_flex()
                .pt(ink.gap(40.))
                .gap(ink.gap(12.))
                .child(
                    div()
                        .text_size(ink.size(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("No plugins installed"),
                )
                .child(div().text_color(ink.mute).child(
                    "Plugins add tools, commands and widgets to Gray. Install one from a terminal:",
                ))
                .child(install());
        }
        let ring = cx.theme().ring;
        let mut models = false;
        let mut out = v_flex().pt(ink.gap(16.));
        for plugin in &self.plugins {
            let name = plugin.name.clone();
            let busy = self.busy.contains(&plugin.name);
            if plugin.models && !models {
                models = true;
                out = out.child(section("Model providers", ink));
            }
            let folds = plugin.enabled && !plugin.options.is_empty();
            let open = folds && self.optioned.contains(&plugin.name);
            let unfold = Act::Options(plugin.name.clone());
            out = out.child(
                h_flex()
                    .min_h(ink.row(44.))
                    .gap(px(16.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .child(
                        h_flex()
                            .id(SharedString::from(format!("unfold-{name}")))
                            .flex_1()
                            .min_w_0()
                            .h(ink.row(36.))
                            .gap(px(8.))
                            .border_1()
                            .border_color(transparent_black())
                            .child(div().min_w_0().truncate().child(plugin.title.clone()))
                            .when(folds, |s| {
                                let mark = match open {
                                    true => GIcon::ChevronDown,
                                    false => GIcon::ChevronRight,
                                };
                                s.tab_index(0)
                                    .cursor_pointer()
                                    .focus_visible(|s| s.border_color(ring))
                                    .child(Icon::new(mark).size(px(15.)).text_color(ink.mute))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.act(unfold.clone(), window, cx)
                                    }))
                            }),
                    )
                    .when(busy, |s| s.child(spinner(ink.mute)))
                    .child(
                        Switch::new(SharedString::from(format!("plugin-{name}")))
                            .checked(plugin.enabled)
                            .disabled(busy)
                            .accessibility_label(plugin.title.clone())
                            .on_change(cx.listener(move |this, on: &bool, window, cx| {
                                this.act(Act::Toggle(name.clone(), *on), window, cx)
                            })),
                    ),
            );
            if !open {
                continue;
            }
            for option in &plugin.options {
                let id = format!("{}-{}", plugin.name, option.key);
                let act = {
                    let (plugin, key) = (plugin.name.clone(), option.key.clone());
                    move |value: Value| Act::Choose(plugin.clone(), key.clone(), value)
                };
                let field = (plugin.name.clone(), option.key.clone());
                let control = if let Some(input) = self.fields.get(&field) {
                    div()
                        .w(px(260.))
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .child(
                            Input::new(input)
                                .appearance(false)
                                .aria_label(option.label.clone()),
                        )
                        .into_any_element()
                } else if let Value::Bool(on) = option.value {
                    Switch::new(SharedString::from(id))
                        .checked(on)
                        .accessibility_label(option.label.clone())
                        .on_change(cx.listener(move |this, on: &bool, window, cx| {
                            this.act(act(json!(on)), window, cx)
                        }))
                        .into_any_element()
                } else {
                    let options = option
                        .choices
                        .iter()
                        .map(|c| (shown(c), *c == option.value, act(c.clone())))
                        .collect();
                    self.segments(id, options, ink, cx).into_any_element()
                };
                out = out.child(
                    row(option.label.clone(), control, ink)
                        .pl(px(20.))
                        .text_color(ink.text),
                );
            }
        }
        out.child(
            div()
                .pt(ink.gap(28.))
                .pb(ink.gap(8.))
                .text_color(ink.mute)
                .child("Install more from a terminal:"),
        )
        .child(install())
    }

    pub fn settings(&self, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let tab = self.settings.unwrap_or(Tab::Layout);
        let tabs = TABS
            .into_iter()
            .map(|(name, t)| (name.to_string(), t == tab, Act::Tab(t)))
            .collect();
        let body = match tab {
            Tab::Layout => self.layout(&ink, cx).child(self.basics(&ink, cx)),
            Tab::Appearance => self.appearance(&ink, cx),
            Tab::Shortcuts => self.shortcuts(&ink, cx),
            Tab::Plugins => self.plugins(&ink, cx),
        };
        v_flex()
            .track_focus(&self.settings_focus)
            .size_full()
            .child(
                self.topbar(
                    Some(h_flex().child(self.segments("tab".into(), tabs, &ink, cx))),
                    hidden,
                    cx,
                )
                .child(self.icon_button(
                    "close-settings",
                    GIcon::Close,
                    "Close",
                    Act::Settings,
                    cx,
                )),
            )
            .child(
                div()
                    .id(SharedString::from(format!("settings-{tab:?}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_start()
                    .px(px(24.))
                    .pb(px(32.))
                    .child(body.w_full().max_w(px(680.))),
            )
            .into_any_element()
    }
}

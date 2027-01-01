use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::look::theme::px;
use serde_json::{Value, json};

use crate::app::{Act, Goods, Gray, Kinds, Tab};
use crate::art::cast;
use crate::art::icons::GIcon;
use crate::chat::model::Fold;
use crate::config::prefs::{
    AROUND, CODE_SIZE, DENSITIES, GROUPS, KINDS, MESSAGE_BOX, PANE, PICTURES, PIECES, Part,
    TEXT_SIZE, WIDTHS, ZOOM, group, label, looks, number,
};
use crate::extend::pages;
use crate::extend::plugins::{self, Details, Field, Offer, Owner};
use crate::extend::views::{self, Place};
use crate::extend::{bots, skills};
use crate::look::gallery::miniature;
use crate::look::theme::{Ink, Mode, Skin, hex, ink, titled};
use crate::view::spinner;

const TABS: [(&str, Tab); 6] = [
    ("General", Tab::General),
    ("Layout", Tab::Layout),
    ("Appearance", Tab::Appearance),
    ("Shortcuts", Tab::Shortcuts),
    ("Accounts", Tab::Accounts),
    ("Spend", Tab::Spend),
];

const TILES: usize = 4;

pub fn row(title: impl Into<SharedString>, control: impl IntoElement, ink: &Ink) -> Div {
    headed(div().child(title.into()), control, ink)
}

pub fn headed(title: Div, control: impl IntoElement, ink: &Ink) -> Div {
    h_flex()
        .min_h(ink.row(44.))
        .py(ink.gap(4.))
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(ink.gap(6.))
        .border_b(ink.edge)
        .border_color(ink.line)
        .child(title.flex_1().min_w(px(96.)))
        .child(div().max_w_full().child(control))
}

pub fn section(title: impl Into<SharedString>, ink: &Ink) -> Div {
    div()
        .pt(ink.gap(28.))
        .pb(ink.gap(6.))
        .text_size(ink.size(16.))
        .font_weight(FontWeight::MEDIUM)
        .child(title.into())
}

fn slot() -> Div {
    v_flex().flex_grow(1.).flex_basis(px(270.)).min_w_0()
}

fn matches(find: &str, texts: &[&str]) -> bool {
    texts.iter().any(|t| t.to_lowercase().contains(find))
}

pub fn browse(cx: &mut Context<Gray>) -> Div {
    h_flex().child(
        Button::new("browse-plugins")
            .label("Browse plugins")
            .on_click(cx.listener(|this, _, window, cx| {
                this.act(Act::Tab(Tab::Plugins), window, cx);
                this.act(Act::Shelf(true), window, cx);
            })),
    )
}

pub fn nothing(said: &'static str, ink: &Ink) -> Div {
    div().py(ink.gap(28.)).text_color(ink.mute).child(said)
}

fn shown(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), Into::into)
}

fn sought(input: &Entity<InputState>, label: &'static str, ink: &Ink) -> Div {
    h_flex()
        .flex_1()
        .pl(px(12.))
        .rounded(ink.round)
        .bg(ink.frame)
        .child(Icon::new(GIcon::Search).size(px(16.)).text_color(ink.mute))
        .child(Input::new(input).appearance(false).aria_label(label))
}

fn drawn(name: &str, size: [u32; 2], cx: &App) -> AnyElement {
    match bots::picture(name, cx) {
        Some(picture) => picture.rounded(ink(cx).round).into_any_element(),
        None => cast::picture(name, size, cx).into_any_element(),
    }
}

impl Gray {
    pub fn segments(
        &self,
        id: String,
        options: Vec<(String, bool, Act)>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let ring = cx.theme().ring;
        let mut out = h_flex()
            .flex_wrap()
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

    pub fn options(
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

    pub fn switch(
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

    pub fn stepper(
        &self,
        key: &'static str,
        size: f32,
        (low, high, by): (f32, f32, f32),
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let step = |sign: &'static str, by: f32| {
            let to = size + by;
            let off = !(low..=high).contains(&to);
            Button::new(SharedString::from(format!("{key}{sign}")))
                .ghost()
                .small()
                .label(sign)
                .disabled(off)
                .when(off, |s| s.text_color(ink.mute))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Set(vec![key], Some(number(to))), window, cx)
                }))
        };
        h_flex()
            .gap(px(4.))
            .child(step("−", -by))
            .child(
                div()
                    .w(px(40.))
                    .text_center()
                    .text_color(ink.text)
                    .child(match key {
                        "zoom" | "art_strength" => format!("{size}%"),
                        _ => format!("{size}"),
                    }),
            )
            .child(step("+", by))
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
        let ring = cx.theme().ring;
        let act = skin.wear();
        let edge = if on { ink.text } else { hex(skin.shade.line) };
        v_flex()
            .id(SharedString::from(format!("theme-{}", skin.id)))
            .min_w_0()
            .gap(px(6.))
            .cursor_pointer()
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .hover(|s| s.opacity(0.85))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .child(miniature(skin, self.wall_of(skin), 104., edge))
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
        let mut tiles = div()
            .grid()
            .grid_cols(TILES as u16)
            .gap(px(12.))
            .py(px(16.));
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
            let title = match *name {
                "side" => "Sidebar".into(),
                "code" => "Code blocks".into(),
                name => titled(name),
            };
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
        let themes_on = plugins::owned(Owner::Themes);
        let walls = (themes_on && !self.prefs.plain())
            .then(|| self.wall_rows(ink, cx))
            .flatten()
            .map(|rows| div().child(section("Wallpaper", ink)).child(rows));
        let themes: Vec<Div> = self
            .theme_rows(all.len(), cx)
            .into_iter()
            .map(|(title, control)| row(title, control, ink))
            .collect();
        let plain = self.prefs.plain();
        let style = if plain { "plain" } else { "gray" };
        let more = v_flex()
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
            .when(themes_on && !plain, |s| {
                s.child(row(
                    "Wallpaper behind chats",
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
                "Divider lines",
                self.switch(
                    "Divider lines",
                    vec!["lines"],
                    self.prefs.flag(&["lines"], false),
                    cx,
                ),
                ink,
            ));
        v_flex()
            .children(walls)
            .child(section("Colors", ink))
            .child(row(
                "Mode",
                self.segments("mode".into(), modes, ink, cx),
                ink,
            ))
            .child(tiles)
            .children(themes)
            .when(themes_on, |s| s.child(row("Your colors", colors, ink)))
            .child(section("Text", ink))
            .child(row(
                "Zoom",
                self.stepper("zoom", self.prefs.zoom(), (ZOOM.0, ZOOM.1, 10.), ink, cx),
                ink,
            ))
            .child(row(
                "Font",
                h_flex()
                    .gap(px(8.))
                    .child(self.font(Kinds::TextFonts, self.prefs.text_font(), ink, cx))
                    .child(self.stepper(
                        "text_size",
                        self.prefs.size("text_size", TEXT_SIZE),
                        (10., 22., 1.),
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
                        (10., 22., 1.),
                        ink,
                        cx,
                    )),
                ink,
            ))
            .child(section("Shapes", ink))
            .child(row(
                "Rounded corners",
                self.stepper("corners", self.prefs.corners(), (0., 24., 1.), ink, cx),
                ink,
            ))
            .child(row(
                "Motion",
                self.switch("Motion", vec!["motion"], self.prefs.moves(), cx),
                ink,
            ))
            .child(section("Saved looks", ink))
            .child(self.look(ink, cx))
            .child(self.save_look(ink, cx))
            .child(self.more("more-appearance", more, ink, cx))
    }

    fn more(&self, id: &'static str, rows: Div, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let open = self.pages.unfolded.contains(id);
        let chevron = match open {
            true => GIcon::ChevronDown,
            false => GIcon::ChevronRight,
        };
        v_flex()
            .child(
                h_flex().pt(ink.gap(20.)).ml(px(-8.)).child(
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(chevron)
                        .label("More")
                        .on_click(cx.listener(move |this, _, _, cx| this.page_fold(id.into(), cx))),
                ),
            )
            .when(open, |s| s.child(rows))
    }

    fn save_look(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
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
                    .small()
                    .label("Save look")
                    .disabled(!typed)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::SaveLook, window, cx)),
                    ),
            );
        row("Save this look", save, ink)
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
        let reset = match worn {
            Some(name) => format!("Undo changes made on top of {name}"),
            None => "Go back to Gray's own look".into(),
        };
        v_flex()
            .when(worn.is_some() || !looks().is_empty(), |s| {
                s.child(row("Saved look", picker, ink))
            })
            .when(self.prefs.differs(), |s| {
                s.child(row(
                    reset,
                    Button::new("clear")
                        .ghost()
                        .small()
                        .label("Reset")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.act(Act::Clear, window, cx)),
                        ),
                    ink,
                ))
            })
    }

    fn layout(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let homes: Vec<(&str, &str)> = [("New chat", "new"), ("Last chat", "last")].into();
        let widths = WIDTHS.map(|(name, _)| (name, name));
        let sizes = DENSITIES.map(|(name, _)| (name, name));
        let rooms = PICTURES.map(|(name, _)| (name, name));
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
            Fold::Listed => "listed",
            Fold::Open => "open",
        };
        let modes = [
            ("Hidden", "hidden"),
            ("Folded", "folded"),
            ("Listed", "listed"),
            ("Open", "open"),
        ];
        let thoughts = [modes[0], modes[1], modes[3]];
        let asked = if self.prefs.headline() {
            "headline"
        } else {
            "bubble"
        };
        let width = lower("width", &widths, self.prefs.width().0, cx);
        let pictures = lower("pictures", &rooms, self.prefs.pictures().0, cx);
        let density = lower("density", &sizes, self.prefs.density().0, cx);
        let more = v_flex()
            .child(row(
                "Gray logo while a chat loads",
                self.switch(
                    "Gray logo while a chat loads",
                    vec!["loading_logo"],
                    self.prefs.flag(&["loading_logo"], true),
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Side panel position",
                self.options(vec!["pane", "side"], pane, &sides, ink, cx),
                ink,
            ))
            .child(row(
                "Sidebar position",
                self.options(vec!["sidebar", "side"], side, &sides, ink, cx),
                ink,
            ))
            .child(row(
                "Sidebar icons",
                self.switch(
                    "Sidebar icons",
                    vec!["sidebar", "icons"],
                    self.prefs.flag(&["sidebar", "icons"], true),
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Your message style",
                self.options(
                    vec!["question"],
                    asked,
                    &[("Bubble", "bubble"), ("Headline", "headline")],
                    ink,
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Up and Down go through",
                self.options(
                    vec!["recall"],
                    match self.prefs.recalls_all() {
                        true => "all",
                        false => "chat",
                    },
                    &[("This chat", "chat"), ("All chats", "all")],
                    ink,
                    cx,
                ),
                ink,
            ))
            .child(section("Shown in chats", ink))
            .children(KINDS.map(|(name, key, _)| {
                let on = self.prefs.shows(key);
                row(name, self.switch(name, vec!["show", key], on, cx), ink)
            }))
            .child(row(
                "First lines of what was read",
                self.switch(
                    "First lines of what was read",
                    vec!["show", "previews"],
                    self.prefs.shows("previews"),
                    cx,
                ),
                ink,
            ))
            .child(section("In the message box", ink))
            .child(self.ordered("message_box", &MESSAGE_BOX, ink, cx))
            .child(section("Around the message box", ink))
            .child(self.ordered("around", &AROUND, ink, cx))
            .child(section("Side panel tabs", ink))
            .child(self.ordered("pane", &PANE, ink, cx))
            .children(
                pages::SPOTS
                    .into_iter()
                    .filter(|(area, _)| *area != "pane" && !pages::added(area).is_empty())
                    .map(|(area, place)| {
                        v_flex()
                            .child(section(format!("From plugins, {place}"), ink))
                            .child(self.ordered(area, &[], ink, cx))
                    }),
            )
            .child(section("Shown in the window", ink))
            .children(PIECES.map(|(name, key)| {
                let on = self.prefs.shows(key);
                row(name, self.switch(name, vec!["show", key], on, cx), ink)
            }));
        v_flex()
            .child(section("Window", ink))
            .child(row(
                "Gray opens on",
                self.options(vec!["home"], self.prefs.home(), &homes, ink, cx),
                ink,
            ))
            .child(row("Spacing", density, ink))
            .child(section("Conversation", ink))
            .child(row("Width", width, ink))
            .child(row("Picture size", pictures, ink))
            .child(row(
                "Show thinking",
                self.options(vec!["thinking"], shown(steps.thinking), &thoughts, ink, cx),
                ink,
            ))
            .child(row(
                "Show tools",
                self.options(vec!["tools"], shown(steps.tools), &modes, ink, cx),
                ink,
            ))
            .child(row(
                "Show code in the side panel as it is written",
                self.switch(
                    "Show code in the side panel as it is written",
                    vec!["pane", "follow"],
                    self.prefs.follows(),
                    cx,
                ),
                ink,
            ))
            .child(row(
                "Say when the cache was missed",
                self.switch(
                    "Say when the cache was missed",
                    vec!["show", "cache_misses"],
                    self.prefs.shows("cache_misses"),
                    cx,
                ),
                ink,
            ))
            .child(section("Sidebar", ink))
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
            .child(row(
                "Model and folder under each chat",
                self.switch(
                    "Model and folder under each chat",
                    vec!["sidebar", "details"],
                    self.prefs.flag(&["sidebar", "details"], false),
                    cx,
                ),
                ink,
            ))
            .child(self.entries(ink, cx))
            .child(self.more("more-layout", more, ink, cx))
    }

    fn ordered(
        &self,
        area: &'static str,
        parts: &'static [Part],
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let order = self.prefs.order(area, parts);
        let mut out = v_flex();
        for (i, id) in order.iter().enumerate() {
            let part = parts.iter().find(|p| p.id == id);
            let title = match part {
                Some(part) => part.title.to_string(),
                None => {
                    let added = pages::added(area).into_iter().find(|a| a.0 == *id);
                    let action = crate::config::actions::all()
                        .into_iter()
                        .find(|a| a.id == *id);
                    added
                        .map(|a| a.1)
                        .or_else(|| action.and_then(|a| a.title))
                        .unwrap_or_else(|| id.to_string())
                }
            };
            let arrow = |way: &str, icon, about: &'static str, to: Option<usize>| {
                let act = to.map(|to| {
                    let mut order = order.clone();
                    order.swap(i, to);
                    Act::Set(vec!["order", area], Some(json!(order)))
                });
                Button::new(SharedString::from(format!("{way}-{area}-{i}")))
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
                Some(i + 1).filter(|n| *n < order.len()),
            );
            let switch = part.and_then(|part| {
                let at = part.switch?;
                let on = self.prefs.flag(&at, true);
                Some(self.switch(part.title, at.to_vec(), on, cx))
            });
            let switch = switch.or_else(|| {
                let on = self.prefs.shows(id);
                let act = Act::Shown(id.clone(), !on);
                part.is_none().then(|| self.placed(id, &title, on, act, cx))
            });
            let control = h_flex()
                .gap(px(6.))
                .child(up)
                .child(down)
                .child(h_flex().w(px(40.)).justify_end().children(switch));
            out = out.child(row(title, control, ink));
        }
        out
    }

    fn entries(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let items = self.prefs.items();
        let store = |items: Vec<String>| Act::Set(vec!["sidebar", "items"], Some(json!(items)));
        let mut out = v_flex();
        for (i, item) in items.iter().enumerate() {
            let page = pages::find(item).map(|p| p.title);
            let title = match (&page, views::find(item, Place::Sidebar)) {
                (Some(page), _) => page.as_str(),
                (None, Some(view)) => view.title,
                (None, None) => item.as_str(),
            };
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
        let views = views::at(Place::Sidebar)
            .filter(|v| self.prefs.view_shown(v.id))
            .map(|v| (v.id.to_string(), v.title.to_string()));
        let pages = pages::all().into_iter().map(|p| (p.id, p.title));
        for (id, title) in views.chain(pages) {
            if items.contains(&id) {
                continue;
            }
            let mut more = items.clone();
            more.push(id.clone());
            let control = self.placed(&id, &title, false, store(more), cx);
            out = out.child(row(title, control, ink).text_color(ink.mute));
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
        let find = self.key_finder.read(cx).value().trim().to_lowercase();
        let mut any = false;
        let mut out = v_flex()
            .pt(ink.gap(16.))
            .child(h_flex().pb(ink.gap(8.)).child(sought(
                &self.key_finder,
                "Search shortcuts",
                ink,
            )));
        let mut listed = self.prefs.shortcuts();
        if let Some(id) = &self.recording
            && listed.iter().all(|s| s.id != *id)
        {
            listed.push(crate::config::prefs::Shortcut {
                id: id.clone(),
                title: id.clone(),
                keys: None,
                changed: false,
            });
        }
        listed.sort_by_key(|s| group(&s.id));
        let mut last = None;
        for shortcut in listed {
            let live = self.recording.as_ref() == Some(&shortcut.id);
            let keys = shortcut.keys.as_deref().map(label);
            let shown = keys.clone().unwrap_or_default();
            if !live && !matches(&find, &[&shortcut.title, &shortcut.id, &shown]) {
                continue;
            }
            any = true;
            let at = group(&shortcut.id);
            if last.replace(at) != Some(at) {
                out = out.child(section(GROUPS[at], ink));
            }
            let (record, unset) = (shortcut.id.clone(), shortcut.id.clone());
            let command = shortcut.id.starts_with('/');
            let chip = h_flex()
                .id(SharedString::from(format!("keys-{}", shortcut.id)))
                .h(ink.size(28.))
                .flex_none()
                .whitespace_nowrap()
                .min_w(ink.size(116.))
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
                    _ if live => "Press keys, or Esc".into(),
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
        if !any {
            out = out.child(nothing("No shortcuts found", ink));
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

    fn consent(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let (verb, name) = self.plugin_page.confirm.clone()?;
        let plugin = self.plugin_page.plugins.iter().find(|p| p.name == name);
        let offer = self.plugin_page.offers.iter().find(|o| o.name == name);
        let title = match (plugin, offer) {
            (Some(plugin), _) => &plugin.title,
            (_, Some(offer)) => &offer.title,
            _ => return None,
        };
        let (heading, lines, yes, no) = match verb {
            "remove" => (format!("Remove {title}?"), Vec::new(), "Remove", "Cancel"),
            "install" => (
                format!("Install {title}?"),
                vec![
                    "Gray has not checked this plugin, and it can do anything you can do on this machine.",
                ],
                "Install",
                "Cancel",
            ),
            "update" => (
                format!("Update {title}?"),
                vec![
                    "Gray has not checked the new version, and it can do anything you can do on this machine.",
                ],
                "Update",
                "Cancel",
            ),
            _ => (
                format!("Allow {title} to:"),
                plugin?.asks.iter().map(|a| plugins::power(a)).collect(),
                "Allow",
                "Not now",
            ),
        };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(ink.gap(4.))
            .child(div().font_weight(FontWeight::MEDIUM).child(heading))
            .children(lines.into_iter().map(|line| div().child(line.to_string())));
        Some(
            h_flex()
                .items_end()
                .w_full()
                .max_w(px(760.))
                .gap(px(12.))
                .p(px(16.))
                .rounded(ink.round)
                .bg(ink.frame)
                .child(words)
                .child(Button::new("confirm-no").ghost().label(no).on_click(
                    cx.listener(|this, _, window, cx| this.act(Act::Confirm(None), window, cx)),
                ))
                .child(
                    Button::new("confirm-yes")
                        .primary()
                        .label(yes)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(Act::Change(verb, name.clone()), window, cx)
                        })),
                ),
        )
    }

    fn offer_end(&self, offer: &Offer, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let name = offer.name.clone();
        if self.plugin_page.busy.contains(&name) {
            return spinner(ink.mute).into_any_element();
        }
        let owned = |p: &plugins::Plugin| plugins::covers(&p.name, &name);
        if offer.owned || self.plugin_page.plugins.iter().any(owned) {
            return Icon::new(GIcon::Check)
                .size(px(17.))
                .text_color(ink.mute)
                .into_any_element();
        }
        let act = match offer.trusted {
            true => Act::Change("install", name.clone()),
            false => Act::Confirm(Some(("install", name.clone()))),
        };
        let word = match offer.name.starts_with(bots::KIND) {
            true => "Add",
            false => "Install",
        };
        Button::new(SharedString::from(format!("install-{name}")))
            .small()
            .label(word)
            .accessibility_label(format!("{word} {}", offer.title))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .into_any_element()
    }

    fn lead(&self, offer: &Offer, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let title = div()
            .text_size(ink.size(26.))
            .font_weight(FontWeight::MEDIUM)
            .child(offer.title.clone());
        div()
            .flex()
            .flex_wrap()
            .bg(ink.frame)
            .rounded(ink.round)
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(480.))
                    .h(px(310.))
                    .child(self.opens(&offer.name, cast::LEAD, cx)),
            )
            .child(
                v_flex()
                    .flex_grow(1.)
                    .flex_basis(px(260.))
                    .justify_end()
                    .p(px(24.))
                    .child(title)
                    .child(offer.summary.clone())
                    .child(
                        h_flex()
                            .pt(ink.gap(16.))
                            .child(self.offer_end(offer, ink, cx)),
                    ),
            )
    }

    fn opens(&self, name: &str, size: [u32; 2], cx: &mut Context<Self>) -> Stateful<Div> {
        let ring = cx.theme().ring;
        let act = Act::Details(Some(name.to_string()));
        div()
            .id(SharedString::from(format!("details-{name}")))
            .size_full()
            .focus_visible(|s| s.border_2().border_color(ring))
            .tab_index(0)
            .cursor_pointer()
            .child(drawn(name, size, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    fn offer_card(&self, offer: &Offer, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let act = Act::Details(Some(offer.name.clone()));
        let title = div()
            .id(SharedString::from(format!("title-{}", offer.name)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(ink.size(16.))
            .font_weight(FontWeight::MEDIUM)
            .child(offer.title.clone());
        slot()
            .pb(ink.gap(24.))
            .child(
                div()
                    .h(px(220.))
                    .child(self.opens(&offer.name, cast::CARD, cx)),
            )
            .child(
                h_flex()
                    .pt(ink.gap(8.))
                    .min_h(ink.row(36.))
                    .gap(px(8.))
                    .child(title)
                    .child(self.offer_end(offer, ink, cx)),
            )
            .child(
                div()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(offer.summary.clone())
                    .children(
                        (offer.made.clone()).map(|made| div().text_color(ink.text).child(made)),
                    ),
            )
    }

    fn shelves(&self, find: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let offers = match self.goods {
            Goods::Plugins => &self.plugin_page.offers,
            Goods::Bots => &self.plugin_page.bots,
            Goods::Skills => &self.plugin_page.skills,
        };
        let mut out = v_flex().pt(ink.gap(8.)).gap(ink.gap(20.));
        let mut shown: Vec<&Offer> = Vec::new();
        if !find.is_empty() {
            let mut found: Vec<(usize, &Offer)> = offers
                .iter()
                .filter_map(|o| Some((o.found(find)?, o)))
                .collect();
            found.sort_by_key(|(rank, _)| *rank);
            shown.extend(found.into_iter().map(|(_, o)| o));
        } else if self.goods != Goods::Plugins {
            let (owner, title, said) = match self.goods {
                Goods::Bots => (
                    Owner::Bots,
                    "Bots",
                    "A bot is a helper with its own chat. They live in the Bots plugin, which is off or not installed.",
                ),
                _ => (
                    Owner::Skills,
                    "Essentials",
                    "Gray reads skills through Essentials, which is off or not installed.",
                ),
            };
            if !plugins::owned(owner) {
                let show = Act::Details(Some(owner.plugin().into()));
                out = out.child(
                    h_flex()
                        .gap(px(12.))
                        .p(px(16.))
                        .bg(ink.frame)
                        .rounded(ink.round)
                        .child(div().flex_1().child(said))
                        .child(
                            Button::new("goods-need")
                                .label(format!("Show {title}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.act(show.clone(), window, cx)
                                })),
                        ),
                );
            }
            shown.extend(offers);
        } else {
            let kinds = plugins::categories().map(|(id, title)| (title, id));
            let aisles = [("All", "")].into_iter().chain(kinds);
            let aisles = aisles
                .map(|(title, id)| (title.into(), self.aisle == id, Act::Aisle(id)))
                .collect();
            out = out.child(self.segments("aisle".into(), aisles, ink, cx));
            shown.extend(offers.iter().filter(|o| o.category == self.aisle));
            if self.aisle.is_empty() {
                let (lead, rest) = offers.split_at(offers.len().min(1));
                out = out.children(lead.iter().map(|o| self.lead(o, ink, cx)));
                shown.extend(rest);
            }
        }
        if shown.is_empty() {
            let none = match self.goods {
                Goods::Plugins => "No plugins found",
                Goods::Bots => "No bots found",
                Goods::Skills => "No skills found",
            };
            return out.child(self.no_plugins(none, "Clear search", Act::Unfind, cx));
        }
        let cards = shown.into_iter().map(|o| self.offer_card(o, ink, cx));
        out.child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(20.))
                .children(cards)
                .children([slot(), slot()]),
        )
    }

    fn no_plugins(
        &self,
        said: &'static str,
        label: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = Button::new("no-plugins")
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)));
        v_flex()
            .pt(px(8.))
            .gap(px(14.))
            .items_start()
            .child(
                div()
                    .w_full()
                    .h(px(380.))
                    .child(cast::picture("", cast::PAGE, cx)),
            )
            .child(said)
            .child(button)
    }

    fn plugin_details(&self, of: &Details, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut offers = (self.plugin_page.offers.iter())
            .chain(&self.plugin_page.skills)
            .chain(&self.plugin_page.bots);
        let Some(offer) = offers.find(|o| o.name == of.name) else {
            let back = Act::Details(None);
            return self.no_plugins("No plugin has that name", "All plugins", back, cx);
        };
        let own = |p: &&plugins::Plugin| plugins::covers(&p.name, &of.name);
        let end = match self.plugin_page.plugins.iter().find(own) {
            Some(own) if !self.plugin_page.busy.contains(&of.name) => {
                let act = Act::Plugin(own.name.clone());
                Button::new("manage-plugin")
                    .label("Manage")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
                    .into_any_element()
            }
            _ if skills::removable(&of.name) && !self.plugin_page.busy.contains(&of.name) => {
                let act = Act::Change("remove", of.name.clone());
                Button::new("remove-skill")
                    .label("Remove")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
                    .into_any_element()
            }
            _ if offer.owned && of.name.starts_with(bots::KIND) => Button::new("open-bots")
                .label("Open bots")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.act(Act::Page("plugin.bots.bots".into()), window, cx)
                }))
                .into_any_element(),
            _ => self.offer_end(offer, ink, cx),
        };
        let skill = of.name.starts_with(skills::KIND);
        let heading = v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(ink.size(30.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(offer.title.clone()),
            )
            .child(offer.summary.clone());
        let fact = |name: &'static str, said: AnyElement| {
            v_flex()
                .pb(ink.gap(14.))
                .child(
                    div()
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(name),
                )
                .child(said)
        };
        let text = |said: String| (!said.is_empty()).then(|| said.into_any_element());
        let made = of.maker.clone().unwrap_or_else(|| "Gray".into());
        let source = of.source.clone().map(|url| {
            let link = Button::new("plugin-source")
                .link()
                .label("Read it on GitHub")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Link(url.clone()), window, cx)
                }));
            h_flex().child(link).into_any_element()
        });
        let facts = [
            ("Made by", text(made)),
            (
                "Checked by Gray",
                text(of.checked.clone().unwrap_or_default()),
            ),
            (
                "Access",
                text(match skill {
                    true => {
                        "Instructions and scripts for your agent, which can do what you can".into()
                    }
                    false => "Everything you can do on this computer".into(),
                }),
            ),
            ("Works by itself", text(of.when.clone())),
            ("Needs", text(of.needs.join(", "))),
            ("Commands", text(of.commands.join(", "))),
            ("Version", text(of.version.clone())),
            ("License", text(of.license.clone())),
            ("Code", source),
        ];
        let facts = facts
            .into_iter()
            .filter_map(|(name, said)| Some(fact(name, said?)));
        let parts = of.parts.iter().map(|(name, about)| {
            v_flex()
                .py(ink.gap(8.))
                .border_b(ink.edge)
                .border_color(ink.line)
                .child(name.clone())
                .child(
                    div()
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(about.clone()),
                )
        });
        v_flex()
            .pt(ink.gap(16.))
            .gap(ink.gap(20.))
            .child(
                h_flex().child(
                    Button::new("all-plugins")
                        .ghost()
                        .icon(Icon::new(GIcon::ChevronLeft))
                        .label(match self.goods {
                            Goods::Plugins => "All plugins",
                            Goods::Bots => "All bots",
                            Goods::Skills => "All skills",
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(Act::Details(None), window, cx)
                        })),
                ),
            )
            .child(div().h(px(400.)).child(drawn(&of.name, cast::PAGE, cx)))
            .child(h_flex().gap(px(16.)).child(heading).child(end))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(48.))
                    .when(!of.parts.is_empty(), |s| {
                        s.child(
                            v_flex()
                                .flex_grow(2.)
                                .flex_basis(px(420.))
                                .min_w_0()
                                .pb(ink.gap(24.))
                                .children(parts),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_grow(1.)
                            .flex_basis(px(220.))
                            .map(|s| match of.parts.is_empty() {
                                true => s.flex_wrap().gap_x(px(40.)),
                                false => s.flex_col(),
                            })
                            .children(facts),
                    ),
            )
    }

    fn plugin_parts(&self, plugin: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let fold = format!("{plugin}/");
        let open = self.plugin_page.optioned.contains(&fold);
        let ring = cx.theme().ring;
        let chevron = match open {
            true => GIcon::ChevronDown,
            false => GIcon::ChevronRight,
        };
        let out = v_flex().child(
            h_flex()
                .id(SharedString::from(format!("parts-{plugin}")))
                .min_h(ink.row(44.))
                .gap(px(8.))
                .border_1()
                .border_color(transparent_black())
                .tab_index(0)
                .cursor_pointer()
                .focus_visible(|s| s.border_color(ring))
                .child("Parts")
                .child(Icon::new(chevron).size(px(15.)).text_color(ink.mute))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Options(fold.clone()), window, cx)
                })),
        );
        if !open {
            return out;
        }
        let parts = self.plugin_page.parts.get(plugin).into_iter().flatten();
        out.children(parts.map(|part| {
            let id = format!("{plugin}/{}", part.name);
            let busy = self.plugin_page.busy.contains(&id);
            let switch = Switch::new(SharedString::from(format!("part-{id}")))
                .checked(part.on)
                .disabled(busy)
                .accessibility_label(part.title.clone())
                .on_change(cx.listener(move |this, on: &bool, window, cx| {
                    let verb = if *on { "enable" } else { "disable" };
                    this.act(Act::Change(verb, id.clone()), window, cx)
                }));
            h_flex()
                .min_h(ink.row(48.))
                .py(ink.gap(6.))
                .gap(px(16.))
                .border_b(ink.edge)
                .border_color(ink.line)
                .child(v_flex().flex_1().min_w_0().child(part.title.clone()).when(
                    !part.about.is_empty(),
                    |s| {
                        s.child(
                            div()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(part.about.clone()),
                        )
                    },
                ))
                .when(busy, |s| s.child(spinner(ink.mute)))
                .child(switch)
        }))
    }

    fn plugins(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let find = self
            .plugin_page
            .finder
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        if let Some(details) = &self.plugin_page.details {
            return self.plugin_details(details, ink, cx);
        }
        let on = |goods| self.shelf && self.goods == goods;
        let places = [
            ("Installed", !self.shelf, Act::Shelf(false)),
            ("Plugins", on(Goods::Plugins), Act::Shelf(true)),
            ("Bots", on(Goods::Bots), Act::Goods(Goods::Bots)),
            ("Skills", on(Goods::Skills), Act::Goods(Goods::Skills)),
        ]
        .map(|(name, on, act)| (name.to_string(), on, act));
        let mut out = v_flex().pt(ink.gap(16.)).child(
            h_flex()
                .pb(ink.gap(8.))
                .gap(px(12.))
                .child(sought(&self.plugin_page.finder, "Search plugins", ink))
                .child(self.segments("shelf".into(), places.into(), ink, cx)),
        );
        if self.shelf {
            return out.child(self.shelves(&find, ink, cx));
        }
        let ring = cx.theme().ring;
        let mut models = false;
        let mut any = false;
        for plugin in &self.plugin_page.plugins {
            if !matches(&find, &[&plugin.name, &plugin.title]) {
                continue;
            }
            any = true;
            let name = plugin.name.clone();
            let busy = self.plugin_page.busy.contains(&plugin.name);
            if plugin.models && !models {
                models = true;
                out = out.child(section("Model providers", ink));
            }
            let open = self.plugin_page.optioned.contains(&plugin.name);
            let unfold = Act::Options(plugin.name.clone());
            let chevron = match open {
                true => GIcon::ChevronDown,
                false => GIcon::ChevronRight,
            };
            let press = |id: &str, text: &'static str, act: Act, cx: &mut Context<Self>| {
                Button::new(SharedString::from(format!("{id}-{}", plugin.name)))
                    .small()
                    .label(text)
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
            };
            let update = |cx: &mut Context<Self>| {
                let act = match plugin.vouched {
                    true => Act::Change("update", name.clone()),
                    false => Act::Confirm(Some(("update", name.clone()))),
                };
                press("update", "Update", act, cx)
            };
            let join = match plugin.models && plugin.enabled {
                true => self.sign_in(&plugin.name),
                false => None,
            };
            out = out.child(
                h_flex()
                    .min_h(ink.row(48.))
                    .gap(px(16.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .child(
                        h_flex()
                            .id(SharedString::from(format!("unfold-{name}")))
                            .flex_1()
                            .min_w_0()
                            .h(ink.row(73.))
                            .gap(px(8.))
                            .border_1()
                            .border_color(transparent_black())
                            .tab_index(0)
                            .cursor_pointer()
                            .focus_visible(|s| s.border_color(ring))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(76.))
                                    .h(px(57.))
                                    .mr(px(8.))
                                    .child(cast::picture(&name, cast::SMALL, cx))
                                    .when(!plugin.enabled, |s| s.opacity(0.45)),
                            )
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(ink.size(16.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(plugin.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(ink.size(13.))
                                            .text_color(ink.mute)
                                            .child(plugins::summary(&name)),
                                    ),
                            )
                            .child(Icon::new(chevron).size(px(15.)).text_color(ink.mute))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(unfold.clone(), window, cx)
                            })),
                    )
                    .when(busy, |s| s.child(spinner(ink.mute)))
                    .when(plugin.newer && !open, |s| s.child(update(cx)))
                    .children(join.map(|act| press("sign-in", "Sign in", act, cx)))
                    .child(
                        Switch::new(SharedString::from(format!("plugin-{name}")))
                            .checked(plugin.enabled)
                            .disabled(busy)
                            .accessibility_label(plugin.title.clone())
                            .on_change(cx.listener({
                                let name = name.clone();
                                move |this, on: &bool, window, cx| {
                                    let verb = if *on { "enable" } else { "disable" };
                                    this.act(Act::Change(verb, name.clone()), window, cx)
                                }
                            })),
                    ),
            );
            if !open {
                continue;
            }
            if plugin.enabled {
                out = out.child(self.plugin_accounts(&plugin.name, ink, cx).pl(px(92.)));
            }
            for option in plugin.options.iter().filter(|_| plugin.enabled) {
                let id = format!("{}-{}", plugin.name, option.key);
                let act = {
                    let (plugin, key) = (plugin.name.clone(), option.key.clone());
                    move |value: Value| Act::Choose(plugin.clone(), key.clone(), value)
                };
                let field = (plugin.name.clone(), option.key.clone());
                let control = if let Some(input) = self
                    .fields
                    .get(&field)
                    .filter(|_| option.field == Field::Timer)
                {
                    let off = option.choices.first().cloned().unwrap_or_default();
                    let unit = option.unit.clone();
                    let usual = option.number().unwrap_or(1);
                    let typed = input.clone();
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(64.))
                                .rounded(ink.round)
                                .bg(ink.frame)
                                .when(option.off(), |s| s.opacity(0.45))
                                .child(
                                    Input::new(input)
                                        .appearance(false)
                                        .disabled(option.off())
                                        .aria_label(format!("{}, {unit}", option.label)),
                                ),
                        )
                        .child(
                            div()
                                .w(px(34.))
                                .text_color(ink.mute)
                                .child(option.unit.clone()),
                        )
                        .child(
                            Switch::new(SharedString::from(id))
                                .checked(!option.off())
                                .accessibility_label(option.label.clone())
                                .on_change(cx.listener(move |this, on: &bool, window, cx| {
                                    let mine =
                                        json!(format!("{} {unit}", typed.read(cx).value().trim()));
                                    let value = match (*on, plugins::amount(&mine, &unit)) {
                                        (false, _) => off.clone(),
                                        (true, Some(_)) => mine,
                                        (true, None) => json!(format!("{usual} {unit}")),
                                    };
                                    this.act(act(value), window, cx)
                                })),
                        )
                        .into_any_element()
                } else if let Some(input) = self.fields.get(&field) {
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
                        .pl(px(92.))
                        .text_color(ink.text),
                );
            }
            let pages = match plugin.enabled {
                true => pages::of(&plugin.name),
                false => Vec::new(),
            };
            for page in pages.iter().filter(|p| p.place == "settings") {
                out = out.child(self.page_inside(page, ink, cx).pl(px(92.)));
            }
            for page in pages.iter().filter(|p| p.place.is_empty()) {
                let act = Act::Page(page.id.clone());
                let open = press(&page.id, "Open", act, cx);
                out = out.child(row(page.title.clone(), open, ink).pl(px(92.)));
            }
            for (area, place) in pages::SPOTS.into_iter().filter(|_| plugin.enabled) {
                let from = format!("plugin.{}.", plugin.name);
                for (id, title) in pages::added(area) {
                    if !id.starts_with(&from) {
                        continue;
                    }
                    let on = self.prefs.shows(&id);
                    let act = Act::Shown(id.clone(), !on);
                    let control = h_flex()
                        .gap(px(12.))
                        .child(div().text_color(ink.mute).child(format!("Shown {place}")))
                        .child(self.placed(&id, &title, on, act, cx));
                    out = out.child(row(title, control, ink).pl(px(92.)));
                }
            }
            if plugin.parted && plugin.enabled {
                out = out.child(self.plugin_parts(&plugin.name, ink, cx).pl(px(92.)));
            }
            let act = |verb| Act::Confirm(Some((verb, plugin.name.clone())));
            out = out.child(
                h_flex()
                    .py(ink.gap(10.))
                    .pl(px(92.))
                    .gap(px(8.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .when(!plugin.asks.is_empty(), |s| {
                        s.child(press("allow", "Permissions", act("capabilities"), cx))
                    })
                    .when(plugin.newer, |s| s.child(update(cx)))
                    .child(press("remove", "Remove", act("remove"), cx)),
            );
        }
        let (none, label) = match self.plugin_page.plugins.is_empty() {
            true => ("No plugins installed", "Browse plugins"),
            false => ("No installed plugin found", "Look in Browse"),
        };
        out.when(!any, |s| {
            s.child(self.no_plugins(none, label, Act::Shelf(true), cx))
        })
    }

    pub fn settings(&self, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let tab = self.settings.unwrap_or(Tab::General);
        let tabs = TABS
            .into_iter()
            .filter(|(_, t)| *t != Tab::Spend || plugins::owned(Owner::Spend))
            .map(|(name, t)| (name.to_string(), t == tab, Act::Tab(t)))
            .collect();
        let body = match tab {
            Tab::General => self.basics(&ink, cx),
            Tab::Layout => self.layout(&ink, cx),
            Tab::Appearance => self.appearance(&ink, cx),
            Tab::Shortcuts => self.shortcuts(&ink, cx),
            Tab::Accounts if self.accounts.none() => self.accounts_tab(&ink, cx),
            Tab::Accounts => self
                .accounts_tab(&ink, cx)
                .when(self.prefs.limits_shown(), |s| {
                    s.child(section("Usage under the message box", &ink))
                        .child(self.usage_options(&ink, cx))
                }),
            Tab::Spend => self.spend_tab(&ink, cx),
            Tab::Plugins => self.plugins(&ink, cx),
        }
        .children(self.page_settings(tab, &ink, cx));
        let page = self
            .plugin_page
            .details
            .as_ref()
            .filter(|_| tab == Tab::Plugins);
        let page = page.map_or("", |d| d.name.as_str());
        let wide = if tab == Tab::Plugins && self.shelf {
            1060.
        } else {
            760.
        };
        let title = h_flex().child(self.segments("tab".into(), tabs, &ink, cx));
        v_flex()
            .track_focus(&self.settings_focus)
            .size_full()
            .child(
                self.topbar(Some(title), hidden, cx)
                    .h_auto()
                    .min_h(ink.row(52.))
                    .py(px(8.))
                    .child(self.icon_button(
                        "close-settings",
                        GIcon::Close,
                        "Close",
                        Act::Shut,
                        cx,
                    )),
            )
            .child(
                div()
                    .id(SharedString::from(format!("settings-{tab:?}{page}")))
                    .when(tab == Tab::Plugins && page.is_empty(), |s| {
                        s.track_scroll(&self.plugin_page.scroll)
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_start()
                    .px(px(24.))
                    .pb(px(32.))
                    .child(body.w_full().max_w(px(wide))),
            )
            .when(tab == Tab::Plugins, |s| {
                s.children(
                    self.consent(&ink, cx)
                        .map(|q| h_flex().flex_none().justify_center().p(px(20.)).child(q)),
                )
            })
            .into_any_element()
    }
}

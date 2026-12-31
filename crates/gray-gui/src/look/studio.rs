mod shop;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::app::{Act, Gray, complain};
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::config::prefs::{colors_key, theme_key, write_object};
use crate::extend::plugins::{self, Owner};
use crate::look::openvsx;
use crate::look::recipe::{self, Recipe, faint, free_name, slug, tones};
use crate::look::theme::{self, Ink, Skin, built_in, find, hex, ink, is_dark, px, rgb_of, scale};
use crate::look::vscode;
use crate::look::wallpaper::sweep;
use crate::view::choice;
use shop::{Shop, origin};

pub const WIDE: f32 = 348.;
const LARGEST: u64 = 24 * 1024 * 1024;

const GROUPS: [(&str, &[(&str, &str)]); 5] = [
    (
        "Surfaces",
        &[
            ("page", "Background"),
            ("frame", "Menus and boxes"),
            ("code", "Code blocks"),
            ("hover", "Under the pointer"),
            ("pick", "Selected row"),
            ("line", "Divider lines"),
            ("tick", "Scrollbars and switches"),
            ("accent", "Accent"),
        ],
    ),
    (
        "Text",
        &[
            ("text", "Text"),
            ("mute", "Quiet text"),
            ("accent_text", "Links"),
            ("on_accent", "Text on the accent"),
        ],
    ),
    ("Sidebar", &[("side", "Sidebar")]),
    (
        "Code",
        &[
            ("key", "Keywords"),
            ("str", "Strings"),
            ("func", "Functions"),
            ("kind", "Types"),
            ("num", "Numbers"),
        ],
    ),
    (
        "Status",
        &[
            ("add", "Added and done"),
            ("del", "Removed and errors"),
            ("warn", "Warnings"),
        ],
    ),
];

const SLIDERS: [(&str, f32); 3] = [("Hue", 360.), ("Saturation", 100.), ("Darkness", 100.)];

#[derive(Clone, Copy, PartialEq)]
pub enum Do {
    New,
    Edit,
    Copy,
    Rename,
    Import,
    Find,
    Export,
    Delete,
    Sure,
    Never,
}

pub enum Question {
    Delete(String, bool),
    Replace(PathBuf, Map<String, Value>),
}

pub enum Said {
    Paint,
    Close,
    Saved {
        wear: Vec<(bool, String)>,
        gone: Option<String>,
    },
}

#[derive(PartialEq)]
enum Ask {
    Replace,
    Discard,
}

#[derive(PartialEq)]
enum Page {
    Edit,
    Import,
    Find,
    Choose,
}

struct Source {
    id: String,
    name: String,
}

pub struct Studio {
    page: Page,
    title: &'static str,
    source: Option<Source>,
    base: Option<Map<String, Value>>,
    recipe: Recipe,
    start: Recipe,
    mate: Option<(Recipe, Recipe)>,
    fresh: bool,
    unsaved: bool,
    name: Entity<InputState>,
    filter: Entity<InputState>,
    pasted: Entity<TextareaState>,
    pickers: Vec<(&'static str, bool, Entity<ColorPickerState>)>,
    tones: [f32; 3],
    anchor: (u32, Vec<(String, u32)>),
    tracks: [Rc<Cell<Bounds<Pixels>>>; 3],
    knobs: [FocusHandle; 3],
    advanced: bool,
    ask: Option<Ask>,
    problem: Option<String>,
    focus: FocusHandle,
    shop: Shop,
    _subs: Vec<Subscription>,
}

struct Slide(usize);

impl EventEmitter<Said> for Studio {}

fn read_all(path: &std::path::Path, most: u64) -> Result<Vec<u8>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let said = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => format!("There is no file called {name}."),
        _ => format!("{name} could not be read: {e}."),
    };
    let size = std::fs::metadata(path).map_err(said)?;
    if !size.is_file() || size.len() > most {
        return Err(format!("{name} is not a theme file."));
    }
    std::fs::read(path).map_err(said)
}

fn understand(name: &str, text: &str) -> Result<Vec<Recipe>, String> {
    let text = vscode::plain_json(text);
    let mut found = Vec::new();
    for theme in serde_json::Deserializer::from_str(&text).into_iter::<Value>() {
        let theme = theme.map_err(|e| {
            format!(
                "{name} could not be read. It has a mistake on line {}.",
                e.line()
            )
        })?;
        let own = theme["name"].as_str().map(str::trim);
        let title = own.filter(|n| !n.is_empty()).unwrap_or(name);
        found.push(if vscode::is_theme(&theme) {
            vscode::convert(&theme, title)?
        } else {
            Recipe::read(&theme, name)
                .filter(|_| recipe::colored(&theme))
                .ok_or(format!("There are no colors in {name}."))?
        });
    }
    match found.len() {
        0 => Err(format!("{name} is empty.")),
        1 | 2 => Ok(found),
        _ => Err("Choose one theme, or a dark one and a light one.".into()),
    }
}

impl Studio {
    pub fn new(from: &Skin, what: Do, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut recipe = from.recipe.clone();
        let mut source = None;
        let mut base = None;
        let title = match what {
            Do::New => {
                recipe = Recipe::new(
                    free_name("My theme"),
                    from.dark,
                    theme::plain_seed(from.dark),
                );
                "New theme"
            }
            Do::Edit | Do::Rename if from.own => {
                base = recipe::load(&from.id).ok();
                source = Some(Source {
                    id: from.id.clone(),
                    name: from.name.clone(),
                });
                "Edit theme"
            }
            _ => {
                if from.own {
                    base = recipe::load(&from.id).ok();
                }
                recipe.name = free_name(&format!("{} copy", from.name));
                recipe.pair = None;
                "New copy"
            }
        };
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("Name");
            input.set_value(recipe.name.clone(), window, cx);
            input
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a color"));
        let pasted = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 14)
                .placeholder("Paste a theme, or type where its file is")
        });
        let mut pickers = Vec::new();
        for name in ["page", "accent"] {
            pickers.push((name, true));
        }
        for (_, colors) in GROUPS {
            pickers.extend(colors.iter().map(|c| (c.0, false)));
        }
        let pickers: Vec<_> = pickers
            .into_iter()
            .map(|(name, simple)| {
                let state = cx.new(|cx| ColorPickerState::new(window, cx));
                (name, simple, state)
            })
            .collect();
        let (shop, heard) = Shop::new(window, cx);
        let mut subs = vec![
            heard,
            cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe_in(&name, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.ask = None;
                    this.problem = None;
                    cx.notify();
                }
            }),
        ];
        subs.extend(pickers.iter().map(|(name, simple, state)| {
            let (name, simple) = (*name, *simple);
            cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                this.chosen(name, simple, rgb_of(*color), window, cx);
            })
        }));
        let mut this = Self {
            page: if what == Do::Import {
                Page::Import
            } else {
                Page::Edit
            },
            title,
            source,
            base,
            start: recipe.clone(),
            recipe,
            mate: None,
            fresh: what == Do::New,
            unsaved: false,
            name,
            filter,
            pasted,
            pickers,
            tones: [0.; 3],
            anchor: (0, Vec::new()),
            tracks: Default::default(),
            knobs: [(); 3].map(|_| cx.focus_handle().tab_stop(true)),
            advanced: false,
            ask: None,
            problem: None,
            focus: cx.focus_handle(),
            shop,
            _subs: subs,
        };
        this.settle(window, cx);
        match what {
            Do::New | Do::Copy | Do::Rename => {
                let name = this.name.clone();
                name.update(cx, |name, cx| name.focus(window, cx));
            }
            Do::Import => {
                let pasted = this.pasted.clone();
                pasted.update(cx, |pasted, cx| pasted.focus(window, cx));
            }
            Do::Find => this.enter_shop(window, cx),
            _ => this.focus.focus(window, cx),
        }
        this
    }

    pub fn recipe(&self) -> Option<&Recipe> {
        (self.page == Page::Edit).then_some(&self.recipe)
    }

    pub fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub fn state(&self, cx: &App) -> Value {
        let shade = self.recipe.shade();
        let colors: Map<String, Value> = self
            .pickers
            .iter()
            .map(|p| (p.0.into(), json!(format!("#{:06x}", shade.named(p.0)))))
            .collect();
        json!({
            "title": self.title,
            "name": self.name.read(cx).value(),
            "dark": self.recipe.dark,
            "pair": self.mate.is_some(),
            "advanced": self.advanced,
            "importing": self.page == Page::Import,
            "shop": self.shop.state(),
            "asking": self.ask.is_some(),
            "problem": self.problem,
            "changed": self.dirty(cx),
            "tones": self.tones,
            "colors": colors,
        })
    }

    fn dirty(&self, cx: &App) -> bool {
        self.page == Page::Edit
            && (self.unsaved
                || self.recipe != self.start
                || self.mate.as_ref().is_some_and(|(now, then)| now != then)
                || self.name.read(cx).value().trim() != self.start.name)
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tones = tones(self.recipe.seed.page);
        self.anchor = (self.recipe.seed.page, self.recipe.family());
        self.show(window, cx);
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask = None;
        self.problem = None;
        let shade = self.recipe.shade();
        for (name, simple, state) in &self.pickers {
            let color = match (*simple, *name) {
                (true, "accent") => self.recipe.seed.accent,
                _ => shade.named(name),
            };
            state.update(cx, |state, cx| {
                if state.value().map(rgb_of) != Some(color) {
                    state.set_value(hex(color), window, cx);
                }
            });
        }
        cx.emit(Said::Paint);
        cx.notify();
    }

    fn follow_page(&mut self) {
        let dark = recipe::dark_page(self.recipe.seed.page);
        if dark == self.recipe.dark || self.mate.is_some() {
            return;
        }
        self.recipe.dark = dark;
        if self.fresh {
            let (page, accent) = (self.recipe.seed.page, self.recipe.seed.accent);
            let own = self.recipe.seed;
            self.recipe.seed = theme::plain_seed(dark);
            self.recipe.seed.page = page;
            self.recipe.seed.accent = accent;
            for name in self.recipe.pins.keys() {
                if let (Some(slot), Some(old)) = (self.recipe.seed.slot(name), own.named(name)) {
                    *slot = old;
                }
            }
            let plain = theme::plain_seed(dark);
            self.start.seed = plain;
        }
    }

    fn chosen(
        &mut self,
        name: &'static str,
        simple: bool,
        color: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if name == "accent" && simple {
            self.recipe.seed.accent = color;
            self.recipe.pins.remove(name);
        } else {
            self.recipe.choose(name, color);
        }
        if name == "page" {
            self.follow_page();
        }
        self.settle(window, cx);
    }

    fn slid(&mut self, at: usize, value: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.tones[at] = value.clamp(0., SLIDERS[at].1);
        let (page, family) = &self.anchor;
        self.recipe.shift(*page, family, self.tones);
        self.follow_page();
        self.show(window, cx);
    }

    fn drag(&mut self, at: usize, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.tracks[at].get();
        let travel = (f32::from(bounds.size.width) / scale() - 12.).max(1.);
        let fraction = (f32::from(x - bounds.left()) / scale() - 6.).clamp(0., travel) / travel;
        self.slid(at, (fraction * SLIDERS[at].1).round(), window, cx);
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((now, then)) = &mut self.mate {
            std::mem::swap(now, &mut self.recipe);
            std::mem::swap(then, &mut self.start);
            self.settle(window, cx);
        }
    }

    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self
            .pickers
            .iter()
            .map(|p| &p.2)
            .find(|p| p.read(cx).is_open())
        {
            open.update(cx, |state, cx| state.set_open(false, cx));
            self.focus.focus(window, cx);
        } else if self.ask.take().is_some() {
            cx.notify();
        } else if self.page == Page::Choose && self.shop.can_go_back() && self.waiting().is_none() {
            self.go_back(window, cx);
        } else if self.dirty(cx) {
            self.ask = Some(Ask::Discard);
            cx.notify();
        } else {
            cx.emit(Said::Close);
        }
    }

    fn fail(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        cx.notify();
    }

    fn save(&mut self, sure: bool, cx: &mut Context<Self>) {
        self.problem = None;
        let name = self.name.read(cx).value().trim().to_string();
        let id = slug(&name);
        let kept = self
            .source
            .as_ref()
            .is_some_and(|s| slug(&s.name) == id || s.name == name);
        if name.is_empty() {
            return self.fail("Give the theme a name first.".into(), cx);
        }
        if !kept && (built_in(&name) || matches!(id.as_str(), "gray" | "default")) {
            return self.fail(
                format!("{name} is a built-in theme. Choose another name."),
                cx,
            );
        }
        let ids: Vec<String> = match (&self.mate, &self.source) {
            (Some(_), _) => [self.recipe.dark, !self.recipe.dark]
                .map(|dark| format!("{id}-{}", if dark { "dark" } else { "light" }))
                .into(),
            (None, Some(source)) if kept => vec![source.id.clone()],
            _ => vec![id],
        };
        let ours = |id: &String| self.source.as_ref().is_some_and(|s| s.id == *id);
        if !sure && ids.iter().any(|id| !ours(id) && recipe::place(id).exists()) {
            self.ask = Some(Ask::Replace);
            return cx.notify();
        }
        let mut recipes = vec![self.recipe.clone()];
        recipes.extend(self.mate.as_ref().map(|m| m.0.clone()));
        let mut wear = Vec::new();
        for (i, recipe) in recipes.iter_mut().enumerate() {
            recipe.name = name.clone();
            if let Some(Err(e)) = recipe.wallpaper.as_mut().map(|w| w.keep(&slug(&name))) {
                return self.fail(e, cx);
            }
            if ids.len() == 2 {
                recipe.pair = Some(ids[1 - i].clone());
            }
            let theme = recipe.write(self.base.as_ref().filter(|_| i == 0));
            if let Err(e) = recipe::store(&ids[i], &theme) {
                return self.fail(e, cx);
            }
            wear.push((recipe.dark, ids[i].clone()));
        }
        let gone = self.source.as_ref().filter(|s| s.id != ids[0]);
        let gone = gone.map(|s| s.id.clone());
        if let Some(old) = &gone {
            if let Some(pair) = &self.recipe.pair
                && let Err(e) = relink(pair, Some(&ids[0]))
            {
                return self.fail(e, cx);
            }
            if let Err(e) = std::fs::remove_file(recipe::place(old)) {
                return self.fail(
                    format!("The theme is saved, but its old file could not be removed: {e}."),
                    cx,
                );
            }
        }
        cx.emit(Said::Saved { wear, gone });
    }

    fn take(&mut self, found: Vec<Recipe>, window: &mut Window, cx: &mut Context<Self>) {
        let mut found = found.into_iter();
        let Some(mut first) = found.next() else {
            return self.fail("There are no colors in this file.".into(), cx);
        };
        let mut second = found.next();
        let shared = second.as_ref().and_then(|s| {
            let name = vscode::bare(&first.name);
            (!name.is_empty() && name == vscode::bare(&s.name)).then_some(name)
        });
        let name = free_name(shared.as_ref().unwrap_or(&first.name));
        for recipe in [Some(&mut first), second.as_mut()].into_iter().flatten() {
            recipe.name = name.clone();
            recipe.pair = None;
        }
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.title = "Imported theme";
        self.page = Page::Edit;
        self.source = None;
        self.base = None;
        self.fresh = false;
        self.unsaved = true;
        self.start = first.clone();
        self.recipe = first;
        self.mate = second.map(|s| (s.clone(), s));
        self.focus.focus(window, cx);
        self.settle(window, cx);
    }

    pub fn offer(
        &mut self,
        title: &'static str,
        found: Vec<Recipe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take(found, window, cx);
        self.title = title;
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.pasted.read(cx).value().to_string();
        let text = text.trim();
        if text.is_empty() {
            return self.fail("Paste a theme or choose a file first.".into(), cx);
        }
        if !text.contains('{') {
            let home = crate::user_home();
            let paths = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(
                    |l| match l.strip_prefix("~/").or_else(|| l.strip_prefix("~\\")) {
                        Some(rest) => home
                            .as_deref()
                            .map_or_else(|| PathBuf::from(rest), |h| h.join(rest)),
                        None => PathBuf::from(l),
                    },
                )
                .collect();
            return self.read(paths, window, cx);
        }
        match understand("This theme", text) {
            Ok(found) => self.receive("Pasted themes".into(), found, window, cx),
            Err(e) => self.fail(e, cx),
        }
    }

    fn read(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.len() > 2 {
            return self.fail(
                "Choose one theme, or a dark one and a light one.".into(),
                cx,
            );
        }
        let reading = cx.background_executor().spawn(async move {
            let mut found = Vec::new();
            for path in paths {
                if path.extension().is_some_and(|e| e == "vsix") {
                    found.extend(openvsx::unpack(&read_all(&path, openvsx::LARGEST)?)?);
                    continue;
                }
                let bytes = read_all(&path, LARGEST)?;
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let text = String::from_utf8_lossy(&bytes);
                let mut inside = understand(&theme::titled(&stem), &text)?;
                for paper in inside.iter_mut().filter_map(|r| r.wallpaper.as_mut()) {
                    paper.found_near(&path);
                }
                found.extend(inside);
            }
            Ok::<_, String>(found)
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = reading.await;
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(found) => this.receive("Themes".into(), found, window, cx),
                Err(e) => this.fail(e, cx),
            });
        })
        .detach();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => this.read(paths, window, cx),
                Ok(Err(_)) => this.fail(
                    "The file chooser could not be opened. Type where the file is instead.".into(),
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    fn slider(&self, at: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let (title, most) = SLIDERS[at];
        let value = self.tones[at];
        let track = self.tracks[at].clone();
        let width = 150.;
        h_flex()
            .h(ink.row(32.))
            .justify_between()
            .child(title)
            .child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .id(title)
                            .role(Role::Slider)
                            .aria_label(title)
                            .aria_value(format!("{value:.0}"))
                            .track_focus(&self.knobs[at])
                            .tab_index(0)
                            .relative()
                            .w(px(width))
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .border_1()
                            .border_color(transparent_black())
                            .focus(|s| s.border_color(cx.theme().ring))
                            .cursor_pointer()
                            .child(
                                canvas(move |bounds, _, _| track.set(bounds), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            )
                            .child(div().w_full().h(px(4.)).bg(ink.pick))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(3.))
                                    .left(px(value / most * (width - 14.)))
                                    .size(px(12.))
                                    .rounded(ink.round)
                                    .bg(ink.text),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.knobs[at].focus(window, cx);
                                    this.drag(at, ev.position.x, window, cx);
                                }),
                            )
                            .on_drag(Slide(at), |_, _, _, cx| cx.new(|_| Empty))
                            .on_drag_move(cx.listener(
                                move |this, ev: &DragMoveEvent<Slide>, window, cx| {
                                    if ev.drag(cx).0 == at {
                                        this.drag(at, ev.event.position.x, window, cx);
                                    }
                                },
                            ))
                            .on_key_down(cx.listener(
                                move |this, ev: &KeyDownEvent, window, cx| {
                                    let now = this.tones[at].round();
                                    let next = match ev.keystroke.key.as_str() {
                                        "left" | "down" => now - 1.,
                                        "right" | "up" => now + 1.,
                                        "pagedown" => now - 10.,
                                        "pageup" => now + 10.,
                                        "home" => 0.,
                                        "end" => most,
                                        _ => return,
                                    };
                                    cx.stop_propagation();
                                    this.slid(at, next, window, cx);
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(28.))
                            .text_right()
                            .text_color(ink.mute)
                            .child(format!("{value:.0}")),
                    ),
            )
    }

    fn color(
        &self,
        name: &'static str,
        title: &'static str,
        simple: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let state = &self
            .pickers
            .iter()
            .find(|p| p.0 == name && p.1 == simple)?
            .2;
        let shade = self.recipe.shade();
        let weak = faint(name, &shade).filter(|_| !simple);
        let changed = !simple && self.recipe.changed(name, &self.start);
        let id = |what: &str| SharedString::from(format!("{what}-{name}-{simple}"));
        Some(
            v_flex()
                .child(
                    h_flex()
                        .h(ink.row(32.))
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .when(changed, |s| {
                            s.child(
                                Button::new(id("reset"))
                                    .ghost()
                                    .xsmall()
                                    .label("Reset")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.recipe.reset(name, &this.start);
                                        if name == "page" {
                                            this.follow_page();
                                        }
                                        this.settle(window, cx);
                                    })),
                            )
                        })
                        .child(
                            div()
                                .text_color(ink.mute)
                                .font_family(ink.mono.clone())
                                .text_size(ink.mono_size)
                                .children(
                                    state
                                        .read(cx)
                                        .value()
                                        .map(|c| format!("{:06x}", rgb_of(c))),
                                ),
                        )
                        .child(
                            div().p(px(2.)).bg(ink.pick).child(
                                ColorPicker::new(state)
                                    .small()
                                    .anchor(Anchor::TopRight)
                                    .accessibility_label(title),
                            ),
                        ),
                )
                .when_some(weak, |s, weak| {
                    let better = weak.better;
                    s.child(
                        h_flex()
                            .pb(ink.gap(6.))
                            .gap(px(8.))
                            .items_start()
                            .text_size(ink.size(12.))
                            .text_color(ink.warn)
                            .child(div().flex_1().min_w_0().child(match better {
                                Some(_) => {
                                    format!("Hard to read on {}, {:.1} to 1.", weak.on, weak.ratio)
                                }
                                None => format!(
                                    "Hard to read on {}. No one color suits every place it is used.",
                                    weak.on
                                ),
                            }))
                            .when_some(better, |s, better| {
                                s.child(
                                    Button::new(id("fix"))
                                        .xsmall()
                                        .label("Fix")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.recipe.choose(name, better);
                                            this.settle(window, cx);
                                        })),
                                )
                            }),
                    )
                }),
        )
    }

    fn everything(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let wanted = self.filter.read(cx).value().trim().to_lowercase();
        let mut out = v_flex().child(
            div()
                .mt(ink.gap(8.))
                .bg(ink.frame)
                .rounded(ink.round)
                .child(Input::new(&self.filter).appearance(false)),
        );
        let mut any = false;
        for (group, colors) in GROUPS {
            let rows: Vec<Div> = colors
                .iter()
                .filter(|(name, title)| {
                    if wanted.is_empty() && matches!(*name, "page" | "accent") {
                        return false;
                    }
                    group.to_lowercase().contains(&wanted) || title.to_lowercase().contains(&wanted)
                })
                .filter_map(|(name, title)| self.color(name, title, false, ink, cx))
                .collect();
            if rows.is_empty() {
                continue;
            }
            any = true;
            out = out.child(heading(group, ink)).children(rows);
        }
        out.when(!any, |s| {
            s.child(
                div()
                    .py(ink.gap(14.))
                    .text_color(ink.mute)
                    .child("Nothing matches"),
            )
        })
    }

    fn editing(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let hidden = if self.advanced {
            0
        } else {
            let shade = self.recipe.shade();
            GROUPS
                .iter()
                .flat_map(|g| g.1)
                .filter(|(name, _)| faint(name, &shade).is_some())
                .count()
        };
        let kind = if self.recipe.dark {
            "For dark mode"
        } else {
            "For light mode"
        };
        v_flex()
            .children(origin(&self.recipe, ink))
            .child(
                div()
                    .bg(ink.frame)
                    .rounded(ink.round)
                    .child(Input::new(&self.name).appearance(false)),
            )
            .child(
                h_flex()
                    .h(ink.row(36.))
                    .justify_between()
                    .text_color(ink.mute)
                    .child(kind)
                    .when(self.mate.is_some(), |s| {
                        s.child(
                            Button::new("swap")
                                .ghost()
                                .small()
                                .label(if self.recipe.dark {
                                    "Show the light one"
                                } else {
                                    "Show the dark one"
                                })
                                .on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))),
                        )
                    }),
            )
            .children(self.color("page", "Background", true, ink, cx))
            .children(self.color("accent", "Accent", true, ink, cx))
            .child(
                div()
                    .py(ink.gap(6.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child("Every other color follows these two."),
            )
            .child(heading("Background shades", ink))
            .children((0..3).map(|at| self.slider(at, ink, cx)))
            .child(
                h_flex().pt(ink.gap(14.)).ml(px(-10.)).child(
                    Button::new("advanced")
                        .ghost()
                        .small()
                        .child(
                            h_flex()
                                .gap(px(6.))
                                .child(
                                    Icon::new(if self.advanced {
                                        GIcon::ChevronDown
                                    } else {
                                        GIcon::ChevronRight
                                    })
                                    .size(px(12.)),
                                )
                                .child("Advanced"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.advanced = !this.advanced;
                            cx.notify();
                        })),
                ),
            )
            .when(hidden > 0, |s| {
                s.child(
                    div()
                        .pt(ink.gap(6.))
                        .text_size(ink.size(12.))
                        .text_color(ink.warn)
                        .child(if hidden == 1 {
                            "One text color is hard to read. Open Advanced to fix it.".to_string()
                        } else {
                            format!(
                                "{hidden} text colors are hard to read. Open Advanced to fix them."
                            )
                        }),
                )
            })
            .when(self.advanced, |s| s.child(self.everything(ink, cx)))
    }

    fn importing(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(ink.gap(12.))
            .child(
                div()
                    .text_color(ink.mute)
                    .child("Themes made for Gray or for VS Code work here, and so do VS Code extensions (.vsix). Choose a dark and a light one together to keep them as a pair."),
            )
            .child(
                div()
                    .bg(ink.frame)
                    .rounded(ink.round)
                    .font_family(ink.mono.clone())
                    .text_size(ink.mono_size)
                    .child(Textarea::new(&self.pasted).appearance(false)),
            )
            .child(
                h_flex().child(
                    Button::new("choose-theme")
                        .label("Choose a file")
                        .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                ),
            )
    }

    fn footer(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let bar = |said: String| {
            v_flex()
                .gap(ink.gap(10.))
                .when(!said.is_empty(), |s| s.child(said))
        };
        match &self.ask {
            Some(Ask::Replace) => bar(format!(
                "There is already a theme called {}. Replace it?",
                self.name.read(cx).value().trim()
            ))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        Button::new("replace")
                            .danger()
                            .label("Replace")
                            .on_click(cx.listener(|this, _, _, cx| this.save(true, cx))),
                    )
                    .child(
                        Button::new("back")
                            .ghost()
                            .label("Go back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ask = None;
                                cx.notify();
                            })),
                    ),
            ),
            Some(Ask::Discard) => bar("Leave without saving this theme?".into()).child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        Button::new("discard")
                            .danger()
                            .label("Leave")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Said::Close))),
                    )
                    .child(Button::new("back").ghost().label("Keep editing").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.ask = None;
                            cx.notify();
                        }),
                    )),
            ),
            None => bar(self
                .problem
                .clone()
                .or_else(|| self.waiting())
                .unwrap_or_default())
            .child(
                h_flex()
                    .gap(px(8.))
                    .when(self.page == Page::Find && self.problem.is_some(), |s| {
                        s.child(self.again(cx))
                    })
                    .children(match self.page {
                        Page::Find | Page::Choose => None,
                        Page::Edit => Some(
                            Button::new("save-theme")
                                .primary()
                                .label(if self.mate.is_some() {
                                    "Save both"
                                } else {
                                    "Save"
                                })
                                .disabled(self.name.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
                        ),
                        Page::Import => Some(
                            Button::new("import-theme")
                                .primary()
                                .label("Import")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.import(window, cx)),
                                ),
                        ),
                    })
                    .when(
                        matches!(self.page, Page::Edit | Page::Choose) && self.shop.can_go_back(),
                        |s| {
                            s.child(Button::new("shop-back").ghost().label("Back").on_click(
                                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
                            ))
                        },
                    )
                    .child(
                        Button::new("cancel-theme")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Said::Close))),
                    ),
            ),
        }
    }
}

fn heading(title: &'static str, ink: &Ink) -> Div {
    div()
        .pt(ink.gap(16.))
        .pb(ink.gap(4.))
        .text_size(ink.size(12.))
        .text_color(ink.mute)
        .child(title)
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let title = match self.page {
            Page::Import => "Import a theme".into(),
            Page::Edit => self.title.to_string(),
            Page::Find => "Find a theme".into(),
            Page::Choose => self.shop_title(),
        };
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .bg(ink.side)
            .text_color(ink.text)
            .text_size(ink.size(13.))
            .child(
                h_flex()
                    .flex_none()
                    .h(ink.row(48.))
                    .px(px(16.))
                    .text_size(ink.size(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .id("studio-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pb(ink.gap(16.))
                    .child(match self.page {
                        Page::Edit => self.editing(&ink, cx),
                        Page::Import => self.importing(&ink, cx),
                        Page::Find => self.finding(&ink, cx),
                        Page::Choose => self.choosing(&ink, cx),
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(ink.gap(14.))
                    .border_t(ink.edge)
                    .border_color(ink.line)
                    .child(self.footer(&ink, cx)),
            )
    }
}

fn relink(id: &str, to: Option<&str>) -> Result<(), String> {
    let Ok(mut theme) = recipe::load(id) else {
        return Ok(());
    };
    let Some(gui) = theme.get_mut("_gui").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    match to {
        Some(to) => gui.insert("pair".into(), json!(to)),
        None => gui.remove("pair"),
    };
    recipe::store(id, &theme)
}

impl Gray {
    pub fn preview(&self, cx: &App) -> Option<Skin> {
        let Some((studio, _)) = &self.studio else {
            return self.tried();
        };
        let recipe = studio.read(cx).recipe()?;
        Some(Skin::grown(String::new(), true, recipe.clone()))
    }

    pub fn guarded(&self, act: &Act) -> bool {
        self.studio.is_some()
            && match act {
                Act::Set(at, _) => {
                    matches!(at.first(), Some(&("mode" | "dark_theme" | "light_theme")))
                }
                Act::Pick(crate::app::Kinds::Themes) => true,
                Act::Wear(..) | Act::Look(_) | Act::Clear | Act::Uncolor => true,
                Act::Theme(what) => !matches!(what, Do::Never),
                _ => false,
            }
    }

    fn worn(&self, window: &Window) -> Option<Skin> {
        self.skin(is_dark(self.prefs.mode(), window)).cloned()
    }

    pub fn wear(&mut self, id: &str, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut worn = vec![(dark, id.to_string())];
        let pair = find(&self.skins, id, dark).and_then(|s| s.recipe.pair.clone());
        if let Some(pair) = pair.filter(|p| find(&self.skins, p, !dark).is_some()) {
            worn.push((!dark, pair));
        }
        self.follow_mode(dark, window, cx);
        self.put_on(worn, None, window, cx);
    }

    fn follow_mode(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if is_dark(self.prefs.mode(), window) == dark {
            return;
        }
        let mode = json!(if dark { "dark" } else { "light" });
        if let Err(e) = self.prefs.clone().set(&["mode"], Some(mode)) {
            complain(e, window, cx);
        }
    }

    fn put_on(
        &mut self,
        worn: Vec<(bool, String)>,
        cleared: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut prefs = self.prefs.clone();
        let mut write = || -> Result<(), String> {
            for (dark, id) in &worn {
                prefs.set(&[theme_key(*dark)], Some(json!(id)))?;
                if let Some(old) = cleared {
                    prefs.set(&[colors_key(*dark), old], None)?;
                    prefs.set(&[colors_key(*dark), id], None)?;
                }
            }
            Ok(())
        };
        if let Err(e) = write() {
            complain(e, window, cx);
        }
        self.renew_look(window, cx);
    }

    pub fn themed(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        if !plugins::owned(Owner::Themes) {
            return;
        }
        let Some(skin) = self.worn(window) else {
            return;
        };
        match what {
            Do::Export => return self.export(&skin, window, cx),
            Do::Delete => {
                if skin.own {
                    self.asking = Some(Question::Delete(skin.id, skin.dark));
                }
                return cx.notify();
            }
            Do::Never => {
                self.asking = None;
                return cx.notify();
            }
            Do::Sure => {
                match self.asking.take() {
                    Some(Question::Delete(id, dark)) => self.delete(&id, dark, window, cx),
                    Some(Question::Replace(path, theme)) => {
                        if let Err(e) = write_object(&path, &theme) {
                            complain(e, window, cx);
                        }
                    }
                    None => {}
                }
                return cx.notify();
            }
            _ => {}
        }
        self.asking = None;
        let studio = cx.new(|cx| Studio::new(&skin, what, window, cx));
        let heard = cx.subscribe_in(&studio, window, |this, _, said, window, cx| match said {
            Said::Paint => {
                this.paint(window, cx);
                this.snapshot(cx);
            }
            Said::Close => {
                this.studio = None;
                this.refocus(window, cx);
                this.paint(window, cx);
                this.snapshot(cx);
                cx.notify();
            }
            Said::Saved { wear, gone } => {
                this.studio = None;
                this.refocus(window, cx);
                this.follow_mode(wear[0].0, window, cx);
                let cleared = gone.clone().unwrap_or_default();
                this.put_on(wear.clone(), Some(&cleared), window, cx);
            }
        });
        self.studio = Some((studio, heard));
        self.paint(window, cx);
        cx.notify();
    }

    fn delete(&mut self, id: &str, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pair) = find(&self.skins, id, dark).and_then(|s| s.recipe.pair.clone())
            && let Err(e) = relink(&pair, None)
        {
            return complain(e, window, cx);
        }
        let worn = find(&self.skins, id, dark);
        let picture = worn.and_then(|s| Some(s.recipe.wallpaper.as_ref()?.picture.clone()));
        if let Err(e) = std::fs::remove_file(recipe::place(id)) {
            return complain(format!("The theme could not be deleted: {e}."), window, cx);
        }
        if let Some(picture) = picture {
            sweep(id, &picture);
        }
        let mut prefs = self.prefs.clone();
        let cleared = prefs
            .set(&[theme_key(dark)], None)
            .and_then(|()| prefs.set(&[colors_key(dark), id], None));
        if let Err(e) = cleared {
            complain(e, window, cx);
        }
        self.renew_look(window, cx);
    }

    fn export(&mut self, skin: &Skin, window: &mut Window, cx: &mut Context<Self>) {
        let base = skin.own.then(|| recipe::load(&skin.id).ok()).flatten();
        let mut recipe = skin.recipe.clone();
        recipe.wallpaper = self.worn_wallpaper(skin);
        let home = crate::app::home();
        let picked = cx.prompt_for_new_path(&home, Some(&format!("{}.json", slug(&skin.name))));
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let packed = cx.background_spawn(async move {
                if let Some(paper) = &mut recipe.wallpaper {
                    paper.embed()?;
                }
                Ok::<_, String>(recipe.write(base.as_ref()))
            });
            let theme = packed.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let theme = match theme {
                    Ok(theme) => theme,
                    Err(e) => return complain(e, window, cx),
                };
                match picked {
                    Ok(Ok(Some(path))) if path.exists() => {
                        this.asking = Some(Question::Replace(path, theme));
                        cx.notify();
                    }
                    Ok(Ok(Some(path))) => {
                        if let Err(e) = write_object(&path, &theme) {
                            complain(e, window, cx);
                        }
                    }
                    Ok(Err(_)) => complain(
                        format!(
                            "The file chooser could not be opened. Your own themes are in {}.",
                            crate::config::prefs::gray_home().join("themes").display()
                        ),
                        window,
                        cx,
                    ),
                    _ => {}
                }
            });
        })
        .detach();
    }

    pub fn theme_rows(&self, all: usize, cx: &mut Context<Self>) -> Vec<(String, Div)> {
        if !plugins::owned(Owner::Themes) {
            return Vec::new();
        }
        let button = |label: &'static str, what: Do| {
            Button::new(label)
                .ghost()
                .small()
                .label(label)
                .disabled(self.studio.is_some())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(Act::Theme(what), window, cx)),
                )
        };
        let line = || h_flex().flex_wrap().justify_end().gap(px(4.));
        if let Some(question) = &self.asking {
            let (said, yes) = match question {
                Question::Delete(id, dark) => {
                    let name = find(&self.skins, id, *dark).map_or(id, |s| &s.name);
                    (format!("Delete {name}? This cannot be undone."), "Delete")
                }
                Question::Replace(path, _) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    (format!("There is already a file called {name}."), "Replace")
                }
            };
            let row = line()
                .child(Button::new("sure").danger().small().label(yes).on_click(
                    cx.listener(|this, _, window, cx| this.act(Act::Theme(Do::Sure), window, cx)),
                ))
                .child(button("Keep", Do::Never));
            return vec![(said, row)];
        }
        let worn = self.skin(cx.theme().mode.is_dark());
        let own = worn.is_some_and(|s| s.own);
        let name = worn.map(|s| s.name.clone()).unwrap_or_default();
        let me = cx.weak_entity();
        let wall = self.wall(cx).is_some();
        let more = Button::new("themes-more")
            .ghost()
            .small()
            .icon(GIcon::More)
            .tooltip("More for themes")
            .disabled(self.studio.is_some())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |name, what| choice(&me, name, Act::Theme(what));
                let from = me.clone();
                let pictured = PopupMenuItem::new("Make a theme from the wallpaper")
                    .disabled(!wall)
                    .on_click(move |_, window, cx| {
                        let _ = from.update(cx, |this, cx| this.theme_from_wall(window, cx));
                    });
                let menu = menu
                    .item(item("New", Do::New))
                    .item(pictured)
                    .item(item("Import", Do::Import))
                    .item(item("Find online", Do::Find))
                    .separator()
                    .item(item("Export", Do::Export));
                match own {
                    true => menu
                        .item(item("Duplicate", Do::Copy))
                        .item(item("Rename", Do::Rename))
                        .item(item("Delete", Do::Delete)),
                    false => menu,
                }
            });
        let browse = Button::new("all-themes")
            .ghost()
            .small()
            .label(format!("Browse all {all}"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.act(Act::Pick(crate::app::Kinds::Themes), window, cx)
            }));
        let edit = if own { "Edit" } else { "Edit a copy" };
        vec![(
            format!("{name} theme"),
            line()
                .child(browse)
                .child(button(edit, Do::Edit))
                .child(more),
        )]
    }

    pub fn studio_panel(&self, docked: bool, ink: &Ink) -> Option<AnyElement> {
        if !plugins::owned(Owner::Themes) {
            return None;
        }
        let studio = self.studio.as_ref()?.0.clone();
        Some(
            div()
                .flex_none()
                .w(px(WIDE))
                .max_w_full()
                .h_full()
                .occlude()
                .when(!docked, |s| {
                    s.absolute().top_0().right_0().bg(ink.side).shadow_lg()
                })
                .child(motion::slid(
                    "studio-in",
                    div().size_full().child(studio),
                    10.,
                    ink.moves,
                ))
                .into_any_element(),
        )
    }
}

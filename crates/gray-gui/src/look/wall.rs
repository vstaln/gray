use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, complain};
use crate::art::assets::ART;
use crate::chat::model::now;
use crate::config::settings::row;
use crate::extend::plugins::{self, Owner};
use crate::look::fade::Behind;
use crate::look::hexart::{self, Light};
use crate::look::palette;
use crate::look::pictures::{self, COLLECTIONS, Coming, Picture, ShowAll};
use crate::look::recipe;
use crate::look::studio::Do;
use crate::look::theme::{Ink, Skin, contrast, ink, painted, px, rgb_of, titled, worn_dark};
use crate::look::wallpaper::{Bytes, STRENGTH, Source, Wallpaper, shelve};
use crate::view::whole;

const BRIGHT: [f32; 2] = [0.25, 0.45];
const FAINT: [f32; 2] = [0.1, 0.13];
const FIRST: usize = 9;
const OWN: &str = "Your picture";

fn over(under: u32, top: u32, much: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |out, at| {
        let [a, b] = [under, top].map(|c| (c >> at & 255) as f32);
        out << 8 | (a + (b - a) * much).round() as u32
    })
}

fn readable(asked: f32, light: Option<Light>, full: bool, ink: &Ink) -> f32 {
    let Some(light) = light else {
        return asked;
    };
    let page = rgb_of(ink.page);
    let words = [
        (rgb_of(ink.text), 4.5),
        (rgb_of(ink.mute), if full { 3. } else { 4.5 }),
    ]
    .map(|(color, least)| (color, f32::min(least, contrast(color, page) * 0.94)));
    let clear = |ground: u32| words.iter().all(|w| contrast(w.0, ground) >= w.1);
    let fine = |much: f32| match full {
        true => {
            light.bar.iter().all(|c| clear(over(page, *c, much)))
                && light
                    .middle
                    .iter()
                    .all(|c| clear(over(over(page, *c, much), page, 0.6)))
        }
        false => light.all.iter().all(|c| clear(over(page, *c, much))),
    };
    let mut much = asked;
    while much > 0.02 && !fine(much) {
        much -= 0.01;
    }
    much
}

impl Gray {
    fn paper(&self, skin: &Skin) -> Wallpaper {
        let mut paper = self.prefs.wallpaper().unwrap_or_else(|| {
            let own = skin.recipe.wallpaper.clone();
            own.unwrap_or_else(|| Wallpaper::new(ART[0]))
        });
        paper.strength = self.prefs.strength().or(paper.strength);
        paper
    }

    fn shown_skin(&self, cx: &App) -> Option<Skin> {
        self.preview(cx)
            .or_else(|| self.skin(worn_dark(cx)).cloned())
    }

    pub fn wall(&self, cx: &App) -> Option<(Wallpaper, Source)> {
        if self.prefs.plain() || !plugins::owned(Owner::Themes) {
            return None;
        }
        let skin = self.shown_skin(cx)?;
        let paper = self.paper(&skin);
        let source = paper.source(&skin.recipe)?;
        Some((paper, source))
    }

    pub fn wall_of(&self, skin: &Skin) -> Option<Source> {
        if self.prefs.plain() || !plugins::owned(Owner::Themes) {
            return None;
        }
        self.paper(skin).source(&skin.recipe)
    }

    pub fn tints(&self, cx: &App) -> Option<(u32, u32)> {
        match self.wall(cx)?.1 {
            Source::BuiltIn { name, colors, .. } => hexart::tints(name, colors),
            _ => None,
        }
    }

    fn strengths(&self, paper: &Wallpaper, cx: &App) -> (f32, f32) {
        let at = usize::from(worn_dark(cx));
        let full = paper.strength.map_or(BRIGHT[at], |s| s / 100.);
        (full, (full * FAINT[at] / BRIGHT[at]).min(1.))
    }

    pub fn backdrop(&self, slot: usize, full: bool, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let (source, opacity) = self.shade(slot, full, cx)?;
        let picture = div().size_full().opacity(opacity).child(match source {
            Source::Drawing(path) => img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            source => hexart::picture(slot, source).into_any_element(),
        });
        let out = div()
            .absolute()
            .inset_0()
            .when(slot != 0, |s| s.bg(ink.page))
            .child(picture);
        let out = out.when(slot == 0, |s| {
            let seen = |bounds, _: &mut Window, cx: &mut App| cx.set_global(Behind(bounds));
            s.child(
                canvas(seen, |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
        });
        Some(out.when(full, |s| {
            s.child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(ink.page.opacity(0.15), 0.45),
                linear_color_stop(ink.page.opacity(0.92), 0.95),
            )))
        }))
    }

    fn shade(&self, slot: usize, full: bool, cx: &App) -> Option<(Source, f32)> {
        let ink = ink(cx);
        let (paper, source) = self.wall(cx)?;
        let (bright, faint) = self.strengths(&paper, cx);
        let drawn = matches!(source, Source::BuiltIn { .. });
        let asked = if full { bright } else { faint };
        let light = hexart::light(slot, cx).filter(|_| !(full && drawn));
        Some((source, readable(asked, light, full, &ink)))
    }

    pub fn faint_art(&self, cx: &App) -> Option<(Source, f32)> {
        self.prefs
            .art_in_chats()
            .then(|| self.shade(0, false, cx))
            .flatten()
    }

    pub fn wall_state(&self, cx: &App) -> Value {
        let Some((paper, source)) = self.wall(cx).filter(|_| painted(cx)) else {
            return Value::Null;
        };
        let ink = ink(cx);
        let (bright, faint) = self.strengths(&paper, cx);
        let drawn = matches!(source, Source::BuiltIn { .. });
        let light = hexart::light(0, cx);
        let kind = match &source {
            Source::BuiltIn { .. } => "built in",
            Source::Picture { .. } => "picture",
            Source::Drawing(_) => "drawing",
        };
        json!({
            "picture": paper.picture,
            "kind": kind,
            "dithered": paper.dithered,
            "position": paper.position,
            "asked": [bright, faint],
            "used": [readable(bright, light.filter(|_| !drawn), true, &ink), readable(faint, light, false, &ink)],
        })
    }

    pub fn worn_wallpaper(&self, skin: &Skin) -> Option<Wallpaper> {
        self.wall_of(skin)
            .map(|_| self.paper(skin))
            .or_else(|| skin.recipe.wallpaper.clone())
    }

    fn wall_card(
        &self,
        name: &str,
        value: Option<Value>,
        source: Option<Source>,
        on: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = source.map(|source| match source {
            Source::Drawing(path) => img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            source => {
                let slot = hexart::slot(&format!("wall {}", source.key()));
                hexart::preview(slot, source).into_any_element()
            }
        });
        self.wall_tile(name, shown, on, ink, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.set_global(Coming::default());
                this.act(Act::Set(vec!["art"], value.clone()), window, cx)
            }))
            .into_any_element()
    }

    fn wall_tile(
        &self,
        name: &str,
        shown: Option<AnyElement>,
        on: bool,
        ink: &Ink,
        cx: &App,
    ) -> Stateful<Div> {
        let ring = cx.theme().ring;
        v_flex()
            .id(SharedString::from(format!("wall-{name}")))
            .min_w_0()
            .gap(px(6.))
            .cursor_pointer()
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .hover(|s| s.opacity(0.85))
            .child(
                div()
                    .h(px(123.))
                    .overflow_hidden()
                    .border_2()
                    .border_color(if on { ink.text } else { ink.line })
                    .bg(ink.page)
                    .children(shown),
            )
            .child(
                div()
                    .px(px(2.))
                    .truncate()
                    .text_size(ink.size(12.))
                    .text_color(if on { ink.text } else { ink.mute })
                    .child(name.to_string()),
            )
    }

    fn picture_card(
        &self,
        picture: &'static Picture,
        on: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let coming = pictures::coming(cx) == Some(picture.id.as_str());
        let name = if coming {
            "Downloading…"
        } else {
            &picture.title
        };
        let source = Source::Picture {
            bytes: Bytes::File(picture.preview(), None),
            dithered: false,
            at: (0.5, 0.5),
        };
        let slot = hexart::slot(&format!("wall {}", source.key()));
        let shown = hexart::preview(slot, source).into_any_element();
        self.wall_tile(name, Some(shown), on || coming, ink, cx)
            .id(picture.id.as_str())
            .tooltip(whole(picture.credit()))
            .on_click(
                cx.listener(move |this, _, window, cx| this.hang_picture(picture, window, cx)),
            )
            .into_any_element()
    }

    fn hang_picture(
        &mut self,
        picture: &'static Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if pictures::coming(cx) == Some(picture.id.as_str()) {
            return;
        }
        let brought = cx.background_spawn(async move { picture.bring() });
        let work = cx.spawn_in(window, async move |this, cx| {
            let brought = brought.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match brought {
                    Ok(path) => {
                        let position = Some(picture.position.as_str()).filter(|p| *p != "center");
                        let position = position.map(|p| json!(p));
                        let _ = this.prefs.clone().set(&["art_position"], position);
                        let path = json!(path.to_string_lossy());
                        this.act(Act::Set(vec!["art"], Some(path)), window, cx);
                    }
                    Err(e) => complain(e, window, cx),
                }
                cx.notify();
                cx.defer(|cx| cx.set_global(Coming::default()));
            });
        });
        cx.set_global(Coming(Some((&picture.id, work))));
        cx.notify();
    }

    pub fn turn_wall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(every) = self.prefs.art_every().1 else {
            return;
        };
        let Some((paper, _)) = self.wall(cx).filter(|_| pictures::due(every)) else {
            return;
        };
        let drawn = ART.into_iter().map(String::from);
        let files = pictures::here().into_iter();
        let mut next: Vec<String> = drawn
            .chain(files.map(|p| p.to_string_lossy().into()))
            .filter(|p| *p != paper.picture && Wallpaper::new(p).moves() == paper.moves())
            .collect();
        if next.is_empty() {
            return;
        }
        let picture = next.swap_remove(now() as usize % next.len());
        let position = pictures::hung(Path::new(&picture)).map(|p| p.position.as_str());
        let position = position.filter(|p| *p != "center").map(|p| json!(p));
        let _ = self.prefs.clone().set(&["art_position"], position);
        self.act(Act::Set(vec!["art"], Some(json!(picture))), window, cx);
    }

    pub fn wall_rows(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        if !plugins::owned(Owner::Themes) {
            return None;
        }
        let skin = self.shown_skin(cx)?;
        let chosen = self.prefs.wallpaper();
        let own = chosen.as_ref().filter(|p| p.is_picture()).cloned();
        let said = chosen.as_ref().map(|p| p.picture.to_lowercase());
        let themed = skin.recipe.wallpaper.clone();
        let themed = themed.unwrap_or_else(|| Wallpaper::new(ART[0]));
        let mut cards = div()
            .grid()
            .grid_cols(3)
            .gap(px(12.))
            .pt(px(12.))
            .pb(px(8.));
        let none = own.is_none()
            && chosen
                .as_ref()
                .is_some_and(|p| p.source(&skin.recipe).is_none());
        cards = cards.child(self.wall_card("None", Some(json!("none")), None, none, ink, cx));
        cards = cards.child(self.wall_card(
            &match ART.contains(&themed.picture.as_str()) {
                true => format!("{} (theme)", titled(&themed.picture)),
                false => "The theme's own".into(),
            },
            None,
            themed.source(&skin.recipe),
            chosen.is_none() || said.as_deref() == Some(themed.picture.as_str()),
            ink,
            cx,
        ));
        for name in ART.into_iter().filter(|name| *name != themed.picture) {
            let on = said.as_deref() == Some(name);
            let source = Wallpaper::new(name).source(&skin.recipe);
            cards =
                cards.child(self.wall_card(&titled(name), Some(json!(name)), source, on, ink, cx));
        }
        let hung = own.as_ref().and_then(|own| {
            let picture = pictures::hung(Path::new(&own.picture))?;
            Some(picture.id.as_str())
        });
        if let Some(own) = own.as_ref().filter(|_| hung.is_none()) {
            let value = Some(json!(own.picture));
            cards =
                cards.child(self.wall_card(OWN, value, own.source(&skin.recipe), true, ink, cx));
        }
        let pictures: Vec<&'static Picture> =
            COLLECTIONS.iter().flat_map(|c| &c.pictures).collect();
        let far = pictures
            .iter()
            .position(|p| hung == Some(p.id.as_str()))
            .is_some_and(|at| at >= FIRST);
        let all = far || pictures.len() <= FIRST || cx.has_global::<ShowAll>();
        let few = if all { pictures.len() } else { FIRST };
        for picture in &pictures[..few] {
            let on = hung == Some(picture.id.as_str());
            cards = cards.child(self.picture_card(picture, on, ink, cx));
        }
        let more = (!all).then(|| {
            Button::new("all-pictures")
                .ghost()
                .small()
                .label(format!("Show all {}", pictures.len()))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.set_global(ShowAll);
                    cx.notify();
                }))
        });
        let buttons = Button::new("choose-picture")
            .ghost()
            .small()
            .label("Choose a picture or video")
            .on_click(cx.listener(|this, _, window, cx| this.choose_wall(window, cx)));
        let over = cx.theme().primary;
        let mut out = v_flex()
            .id("wallpapers")
            .on_drag_move(cx.listener(|_, _: &DragMoveEvent<ExternalPaths>, _, cx| cx.notify()))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(over.opacity(0.12)))
            .child(row("Your own picture", buttons, ink));
        if let Some(own) = &own {
            out = out
                .when(!own.moves(), |s| {
                    s.child(row(
                        "Drawn",
                        self.options(
                            vec!["art_drawn"],
                            if own.dithered { "dithered" } else { "plain" },
                            &[("Plain", "plain"), ("Dithered", "dithered")],
                            ink,
                            cx,
                        ),
                        ink,
                    ))
                })
                .child(row(
                    "Position",
                    self.options(
                        vec!["art_position"],
                        &own.position,
                        &[
                            ("Left", "left"),
                            ("Top", "top"),
                            ("Center", "center"),
                            ("Bottom", "bottom"),
                            ("Right", "right"),
                        ],
                        ink,
                        cx,
                    ),
                    ink,
                ));
        }
        let out = out.when_some(self.wall(cx), |s, (paper, source)| {
            let (bright, _) = self.strengths(&paper, cx);
            let drawn = matches!(source, Source::BuiltIn { .. });
            let light = hexart::light(0, cx).filter(|_| !drawn);
            let most = (readable(1., light, true, ink) * 100.).floor();
            let most = most.max(STRENGTH.0);
            let asked = (bright * 100.).round();
            let steps = self.stepper(
                "art_strength",
                asked.min(most),
                (STRENGTH.0, most, 5.),
                ink,
                cx,
            );
            s.child(
                div()
                    .id("strength")
                    .when(asked >= most && most < STRENGTH.1, |s| {
                        s.tooltip(whole("Any stronger and text on it is hard to read".into()))
                    })
                    .child(row("Wallpaper strength", steps, ink)),
            )
            .child(row(
                "Switch to another wallpaper",
                self.options(
                    vec!["art_every"],
                    self.prefs.art_every().0,
                    &[
                        ("Never", "never"),
                        ("Every 15 minutes", "15 minutes"),
                        ("Every hour", "hour"),
                        ("Every day", "day"),
                    ],
                    ink,
                    cx,
                ),
                ink,
            ))
        });
        Some(div().child(out.child(cards).children(more.map(|b| h_flex().child(b)))))
    }

    fn choose_wall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => this.hang(&paths, window, cx),
                Ok(Err(_)) => complain(
                    "The file chooser could not be opened. Drop the picture on this page instead."
                        .into(),
                    window,
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    pub fn hang(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = paths.first().cloned() else {
            return;
        };
        let kept = cx.background_spawn(async move {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.extension().is_some_and(|e| e == "svg") {
                return Ok(path);
            }
            let bytes = Bytes::File(path.clone(), None);
            if hexart::open(&bytes).is_none() {
                if crate::look::film::is(&path) {
                    return Err(crate::look::film::MISSING.into());
                }
                return Err(format!("{name} is not a picture Gray can open."));
            }
            let raw = bytes.read().ok_or(format!("{name} could not be read."))?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            shelve(&crate::data_dir().join("wallpapers"), &stem, &raw)
        });
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            let _ = this.update_in(cx, |this, window, cx| match kept {
                Ok(path) => {
                    let _ = this.prefs.clone().set(&["art_position"], None);
                    let picture = json!(path.to_string_lossy());
                    this.act(Act::Set(vec!["art"], Some(picture)), window, cx);
                }
                Err(e) => complain(e, window, cx),
            });
        })
        .detach();
    }

    pub fn theme_from_wall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((paper, source)) = self.wall(cx) else {
            return;
        };
        let dark = worn_dark(cx);
        let stem = Path::new(&paper.picture).file_stem().unwrap_or_default();
        let name = recipe::free_name(&titled(&stem.to_string_lossy()));
        let made = cx.background_spawn(async move {
            let colors = hexart::sketch(&source, 192, 108)?;
            Some([dark, !dark].map(|dark| palette::recipe(&name, &colors, dark, &paper)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Some(made) => {
                    this.act(Act::Theme(Do::New), window, cx);
                    if let Some((studio, _)) = &this.studio {
                        studio.clone().update(cx, |studio, cx| {
                            studio.offer("Theme from a picture", made.into(), window, cx)
                        });
                    }
                }
                None => complain("The picture could not be read.".into(), window, cx),
            });
        })
        .detach();
    }
}

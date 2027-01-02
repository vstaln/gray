use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray, complain};
use crate::art::icons::GIcon;
use crate::chat::model::Picture;
use crate::look::theme::{Ink, ink, px};
use crate::panes::float::{Panel, Showing};
use crate::panes::loupe::{Loupe, Tracks, magnified, picture_buttons, picture_menu};
use crate::system::remote;

const NEAREST: f32 = 12.;
const CLOSER: f32 = 2.5;
const STILL: f32 = 4.;
const PRESS: Duration = Duration::from_millis(180);

pub struct Lens {
    pictures: Vec<Picture>,
    at: usize,
    zoom: f32,
    off: (f32, f32),
    held: Option<Held>,
    focus: FocusHandle,
    pub loupe: Loupe,
    pub tracks: Tracks,
    pub menu: Option<Point<Pixels>>,
    glass: Option<Arc<RenderImage>>,
    fills: bool,
}

struct Held {
    from: Point<Pixels>,
    off: (f32, f32),
    moved: bool,
    at: Point<Pixels>,
    since: Instant,
    glass: bool,
}

fn written(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|about| about.modified()).ok()
}

pub struct Easel {
    lens: Lens,
    written: Option<SystemTime>,
    area: Rc<Cell<Bounds<Pixels>>>,
}

impl Easel {
    fn place(&self, at: Point<Pixels>) -> (Point<Pixels>, (f32, f32)) {
        let area = self.area.get();
        let view = (f32::from(area.size.width), f32::from(area.size.height));
        (at - area.origin, view)
    }
}

fn dimensions(path: &Path) -> Option<(f32, f32)> {
    type Known = HashMap<(PathBuf, Option<SystemTime>), (f32, f32)>;
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let key = (path.to_path_buf(), written(path));
    let mut known = KNOWN
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(size) = known.get(&key) {
        return Some(*size);
    }
    let file = image::ImageReader::open(path).ok()?;
    let (w, h) = file.with_guessed_format().ok()?.into_dimensions().ok()?;
    let size = (w.max(1) as f32, h.max(1) as f32);
    known.insert(key, size);
    Some(size)
}

pub fn sized(files: &[PathBuf]) -> Vec<Picture> {
    let here = files.iter().filter_map(|path| remote::picture(path));
    here.map(|path| Picture {
        size: dimensions(&path).unwrap_or((440., 320.)),
        path,
    })
    .collect()
}

fn view(window: &Window) -> (f32, f32) {
    let size = window.viewport_size();
    (f32::from(size.width), f32::from(size.height))
}

fn fitted((w, h): (f32, f32), view: (f32, f32)) -> (f32, f32) {
    let fit = (view.0 * 0.9 / w).min(view.1 * 0.84 / h).min(1.);
    (w * fit, h * fit)
}

impl Lens {
    fn new(pictures: Vec<Picture>, at: usize, focus: FocusHandle, loupe: Loupe) -> Self {
        Self {
            pictures,
            at,
            zoom: 1.,
            off: (0., 0.),
            held: None,
            focus,
            loupe,
            tracks: Default::default(),
            menu: None,
            glass: None,
            fills: false,
        }
    }

    fn scrolls(&self, view: (f32, f32)) -> bool {
        self.fills && fitted(self.pictures[self.at].size, view).0 < view.0 * 0.5
    }

    fn drag(&mut self, to: Point<Pixels>, view: (f32, f32)) -> bool {
        let Some(held) = &mut self.held else {
            return false;
        };
        let x = f32::from(to.x - held.from.x);
        let y = f32::from(to.y - held.from.y);
        held.at = to;
        held.moved |= x.hypot(y) > STILL;
        if held.moved && !held.glass {
            self.off = (held.off.0 + x, held.off.1 + y);
            self.settle(view);
            return true;
        }
        held.moved
    }

    fn shown(&self, view: (f32, f32)) -> (f32, f32) {
        let size = self.pictures[self.at].size;
        let (w, h) = match self.scrolls(view) {
            true => fitted(size, (view.0, f32::INFINITY)),
            false => fitted(size, view),
        };
        (w * self.zoom, h * self.zoom)
    }

    fn settle(&mut self, view: (f32, f32)) {
        let (w, h) = self.shown(view);
        let room = |shown: f32, view: f32| ((shown - view) / 2.).max(0.);
        let (x, y) = (room(w, view.0), room(h, view.1));
        self.off = (self.off.0.clamp(-x, x), self.off.1.clamp(-y, y));
    }

    fn zoom(&mut self, to: f32, around: Point<Pixels>, view: (f32, f32)) {
        let to = to.clamp(1., NEAREST);
        let by = to / self.zoom;
        let keep = |at: Pixels, view: f32, off: f32| {
            let from = f32::from(at) - view / 2.;
            from - (from - off) * by
        };
        self.off = (
            keep(around.x, view.0, self.off.0),
            keep(around.y, view.1, self.off.1),
        );
        self.zoom = to;
        self.settle(view);
    }

    fn covers(&self, at: Point<Pixels>, view: (f32, f32)) -> bool {
        let (w, h) = self.shown(view);
        let x = f32::from(at.x) - view.0 / 2. - self.off.0;
        let y = f32::from(at.y) - view.1 / 2. - self.off.1;
        x.abs() <= w / 2. && y.abs() <= h / 2.
    }

    fn turn(&mut self, by: isize) {
        let count = self.pictures.len() as isize;
        self.at = (self.at as isize + by).rem_euclid(count) as usize;
        self.zoom = 1.;
        self.off = (0., 0.);
        self.held = None;
        self.menu = None;
    }

    fn peering(&self) -> Option<Point<Pixels>> {
        let held = self.held.as_ref()?;
        (held.glass && held.moved).then_some(held.at)
    }
}

/// About how much room `thumbnails` takes from top to bottom.
pub fn height(pictures: &[Picture], ink: &Ink) -> f32 {
    let (wide, tall) = ink.pictures;
    match pictures {
        [] => 0.,
        [Picture { size, .. }] => size.1 * (wide / size.0).min(tall / size.1).min(1.),
        many => ((tall / 2.).min(240.) + 8.) * many.len().div_ceil(3) as f32,
    }
}

impl Gray {
    pub fn magnify(
        &mut self,
        pictures: Vec<Picture>,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.lens = Some(Lens::new(pictures, at, focus, Loupe::load(&self.prefs)));
        cx.notify();
    }

    pub fn put_up(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(picture) = remote::picture(path) else {
            self.easel = None;
            return;
        };
        let written = written(&picture);
        if let Some(easel) = &self.easel
            && easel.lens.pictures[0].path == picture
        {
            if easel.written == written {
                return;
            }
            cx.remove_asset::<ImgResourceLoader>(&Resource::from(picture.clone()));
        }
        let pictures = sized(&[path.to_path_buf()]);
        let loupe = Loupe::load(&self.prefs);
        self.easel = (!pictures.is_empty()).then(|| Easel {
            lens: Lens {
                fills: true,
                off: (0., 1e6),
                ..Lens::new(pictures, 0, cx.focus_handle(), loupe)
            },
            written,
            area: Default::default(),
        });
    }

    fn easel_in(&mut self, afloat: bool) -> Option<&mut Easel> {
        match afloat {
            true => self.float.pictures.as_mut(),
            false => self.easel.as_mut(),
        }
    }

    pub fn keep_pictures(&mut self, pictures: Vec<Picture>, at: usize, cx: &mut Context<Self>) {
        if pictures.is_empty() {
            return;
        }
        self.float.pictures = Some(Easel {
            written: None,
            lens: Lens::new(pictures, at, cx.focus_handle(), Loupe::load(&self.prefs)),
            area: Default::default(),
        });
        self.surface(Showing::Pictures, cx);
    }

    pub fn pictures_panel(&self, cx: &mut Context<Self>) -> Option<Panel> {
        let lens = &self.float.pictures.as_ref()?.lens;
        let ink = ink(cx);
        let path = &lens.pictures[lens.at].path;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let hashed = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
        let name = match hashed {
            true => "Picture".to_string(),
            false => name.into_owned(),
        };
        let count = lens.pictures.len();
        let tool = |id: &'static str, icon, about: &'static str| {
            Button::new(id)
                .ghost()
                .size(px(24.))
                .p_0()
                .child(Icon::new(icon).size(px(13.)).text_color(ink.mute))
                .tooltip(about)
        };
        let turn = |id, icon, about, by: isize, cx: &mut Context<Self>| {
            tool(id, icon, about).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(easel) = this.easel_in(true) {
                    easel.lens.turn(by);
                    cx.notify();
                }
            }))
        };
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .text_size(ink.size(13.))
            .child(div().min_w_0().truncate().child(name))
            .when(count > 1, |s| {
                let said = format!("{} of {count}", lens.at + 1);
                s.child(div().flex_none().text_color(ink.mute).child(said))
            });
        let tools = h_flex()
            .flex_none()
            .when(count > 1, |s| {
                s.child(turn("float-before", GIcon::ChevronLeft, "Previous", -1, cx))
                    .child(turn("float-after", GIcon::ChevronRight, "Next", 1, cx))
            })
            .child(
                tool("float-large", GIcon::Expand, "Enlarge").on_click(cx.listener(
                    |this, _, window, cx| {
                        if let Some(easel) = &this.float.pictures {
                            let (all, at) = (easel.lens.pictures.clone(), easel.lens.at);
                            this.magnify(all, at, window, cx);
                        }
                    },
                )),
            );
        Some(Panel {
            title: title.into_any_element(),
            tools: tools.into_any_element(),
            body: self.easel_view(true, cx)?,
        })
    }

    pub fn easel_view(&self, afloat: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let easel = match afloat {
            true => self.float.pictures.as_ref()?,
            false => self.easel.as_ref()?,
        };
        let path = easel.lens.pictures[easel.lens.at].path.clone();
        let raw = gpui_kit::px;
        let (zoom, off) = (easel.lens.zoom, easel.lens.off);
        let area = easel.area.clone();
        let me = cx.entity().downgrade();
        let drawn = canvas(
            move |now, _, cx| {
                if area.replace(now) != now {
                    let me = me.clone();
                    cx.defer(move |cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(easel) = this.easel_in(afloat) {
                                let (_, view) = easel.place(Default::default());
                                easel.lens.settle(view);
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        );
        let (_, view) = easel.place(Default::default());
        let (w, h) = easel.lens.shown(view);
        let body = div()
            .id(("file-picture", usize::from(afloat)))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .map(|s| match zoom > 1. {
                true => s.cursor_grab(),
                false => s.cursor_pointer(),
            })
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                let Some(easel) = this.easel_in(afloat) else {
                    return;
                };
                let (at, view) = easel.place(event.position);
                let delta = event.delta.pixel_delta(gpui_kit::px(40.));
                if easel.lens.scrolls(view) && !event.modifiers.secondary() {
                    easel.lens.off.0 += f32::from(delta.x);
                    easel.lens.off.1 += f32::from(delta.y);
                    easel.lens.settle(view);
                } else {
                    let by = (f32::from(delta.y) * 0.002 * easel.lens.loupe.speed()).exp();
                    easel.lens.zoom(easel.lens.zoom * by, at, view);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    let Some(easel) = this.easel_in(afloat) else {
                        return;
                    };
                    easel.lens.held = Some(Held {
                        from: event.position,
                        off: easel.lens.off,
                        moved: false,
                        at: event.position,
                        since: Instant::now(),
                        glass: false,
                    });
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let Some(easel) = this.easel_in(afloat) else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    easel.lens.held = None;
                }
                let (_, view) = easel.place(event.position);
                if easel.lens.drag(event.position, view) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    let Some(easel) = this.easel_in(afloat) else {
                        return;
                    };
                    let (at, view) = easel.place(event.position);
                    let still = easel.lens.held.take().is_some_and(|held| !held.moved);
                    if still && easel.lens.covers(at, view) {
                        let to = if easel.lens.zoom > 1. { 1. } else { CLOSER };
                        easel.lens.zoom(to, at, view);
                        cx.notify();
                    }
                }),
            )
            .child(
                img(path.clone())
                    .absolute()
                    .left(raw((view.0 - w) / 2. + off.0))
                    .top(raw((view.1 - h) / 2. + off.1))
                    .w(raw(w))
                    .h(raw(h))
                    .object_fit(ObjectFit::Contain)
                    .id(("file-picture-image", usize::from(afloat))),
            )
            .child(drawn.absolute().inset_0());
        Some(picture_menu(body, path, cx).into_any_element())
    }

    pub fn put_down(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(lens) = self.lens.take() else {
            return false;
        };
        if let Some(glass) = lens.glass {
            cx.drop_image(glass, Some(window));
        }
        if lens.loupe != Loupe::load(&self.prefs)
            && let Err(e) = lens.loupe.save(&mut self.prefs)
        {
            complain(e, window, cx);
        }
        self.refocus(window, cx);
        cx.notify();
        true
    }

    pub fn close_lens_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let menu = self.lens.as_mut().and_then(|lens| lens.menu.take());
        if menu.is_some() {
            cx.notify();
        }
        menu.is_some()
    }

    fn peer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = view(window);
        let lens = self.lens.as_mut()?;
        if let Some(old) = lens.glass.take() {
            cx.drop_image(old, Some(window));
        }
        let at = lens.peering()?;
        let source = Resource::from(lens.pictures[lens.at].path.clone());
        let picture = window.get_asset::<ImgResourceLoader>(&source, cx)?.ok()?;
        let (w, h) = lens.shown(view);
        let x = (f32::from(at.x) - view.0 / 2. - lens.off.0) / w + 0.5;
        let y = (f32::from(at.y) - view.1 / 2. - lens.off.1) / h + 0.5;
        let loupe = lens.loupe;
        let across = loupe.size() * window.scale_factor();
        let glass = magnified(&picture, (x, y), w, across, loupe)?;
        lens.glass = Some(glass.clone());
        let raw = gpui_kit::px;
        let round = match loupe.square {
            true => raw(0.),
            false => raw(loupe.size() / 2.),
        };
        let place = |s: Div| {
            s.absolute()
                .left(at.x - raw(loupe.size() / 2.))
                .top(at.y - raw(loupe.size() / 2.))
                .size(raw(loupe.size()))
                .rounded(round)
        };
        Some(
            place(div())
                .child(img(glass).size_full().rounded(round))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(round)
                        .border_1()
                        .border_color(white().opacity(0.35)),
                )
                .into_any_element(),
        )
    }

    pub fn thumbnails(
        &self,
        name: String,
        pictures: Vec<Picture>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let alone = pictures.len() == 1;
        let (wide, tall) = ink.pictures;
        let tile = (tall / 2.).min(240.);
        let mut out = h_flex().flex_wrap().items_start().gap(px(8.));
        for (n, Picture { path, size }) in pictures.iter().enumerate() {
            let fit = (wide / size.0).min(tall / size.1).min(1.);
            let (across, down, how) = match alone {
                true => (size.0 * fit, size.1 * fit, ObjectFit::Contain),
                false => (tile, tile, ObjectFit::Cover),
            };
            let all = pictures.clone();
            let id = SharedString::from(format!("{name}-{n}"));
            let roomy = across >= 72. && down >= 40.;
            let buttons = roomy.then(|| picture_buttons(id.clone(), path, ink, cx));
            out = out.child(picture_menu(
                div()
                    .id(id.clone())
                    .group(id)
                    .relative()
                    .flex_none()
                    .max_w_full()
                    .overflow_hidden()
                    .rounded(ink.round)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.magnify(all.clone(), n, window, cx)
                    }))
                    .child(
                        img(path.clone())
                            .w(px(across))
                            .h(px(down))
                            .max_w_full()
                            .when(!alone, |s| s.aspect_square())
                            .object_fit(how)
                            .rounded(ink.round),
                    )
                    .children(buttons),
                path.clone(),
                cx,
            ));
        }
        out
    }

    /// The pictures of a step, small enough to share its line. A click opens them.
    pub fn miniatures(
        &self,
        (side, t, i): (usize, usize, usize),
        pictures: &[Picture],
        faint: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        const SHOWN: usize = 4;
        let more = pictures.len().saturating_sub(SHOWN);
        let mut out = h_flex()
            .id(SharedString::from(format!("small-{side}-{t}-{i}")))
            .flex_none()
            .ml_auto()
            .pl(px(8.))
            .gap(px(5.))
            .when(faint, |s| s.opacity(0.))
            .when(more > 0, |s| {
                let said = format!("+{more}");
                s.child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(said),
                )
            });
        for (n, Picture { path, .. }) in pictures.iter().enumerate().skip(more) {
            let all = pictures.to_vec();
            out = out.child(picture_menu(
                div()
                    .id(SharedString::from(format!("small-{side}-{t}-{i}-{n}")))
                    .flex_none()
                    .w(px(44.))
                    .h(px(27.).min(ink.row(24.)))
                    .overflow_hidden()
                    .rounded(ink.round.min(px(4.)))
                    .border_1()
                    .border_color(ink.mute.opacity(0.35))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.magnify(all.clone(), n, window, cx)
                    }))
                    .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover)),
                path.clone(),
                cx,
            ));
        }
        (!pictures.is_empty()).then(|| out.into_any_element())
    }

    pub fn lens_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let glass = self.peer(window, cx);
        let lens = self.lens.as_ref()?;
        let ink = ink(cx);
        let view = view(window);
        let (w, h) = lens.shown(view);
        let raw = gpui_kit::px;
        let path = lens.pictures[lens.at].path.clone();
        let tool = |id: &'static str, icon: GIcon, about: &'static str| {
            Button::new(id)
                .ghost()
                .size(px(36.))
                .p_0()
                .child(Icon::new(icon).size(px(20.)).text_color(white()))
                .tooltip(about)
        };
        let still = |s: Div| s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let beside = |id, icon, about, by: isize, cx: &mut Context<Self>| {
            let button = div()
                .id(id)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .opacity(0.35)
                .hover(|s| s.opacity(1.).bg(black().opacity(0.5)))
                .role(Role::Button)
                .aria_label(about)
                .child(Icon::new(icon).size(px(16.)).text_color(white()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(lens) = &mut this.lens {
                        lens.turn(by);
                        cx.notify();
                    }
                }));
            still(div().absolute().top(raw(view.1 / 2.) - px(16.)))
                .map(|s| match by {
                    1 => s.right(px(6.)),
                    _ => s.left(px(6.)),
                })
                .child(button)
        };
        let many = lens.pictures.len() > 1;
        let arrows = (many && glass.is_none()).then(|| {
            [
                beside("lens-before", GIcon::ChevronLeft, "Previous", -1, cx),
                beside("lens-after", GIcon::ChevronRight, "Next", 1, cx),
            ]
        });
        let corner = still(h_flex().absolute().top(px(12.)).right(px(16.)).gap(px(4.)))
            .child(
                tool("lens-keep", GIcon::Corner, "Keep in a corner").on_click(cx.listener(
                    |this, _, window, cx| {
                        let Some(lens) = &this.lens else { return };
                        let (all, at) = (lens.pictures.clone(), lens.at);
                        this.put_down(window, cx);
                        this.keep_pictures(all, at, cx);
                    },
                )),
            )
            .child(
                tool("lens-out", GIcon::ExternalLink, "Open in another app").on_click(cx.listener(
                    move |this, _, window, cx| this.act(Act::Reveal(path.clone()), window, cx),
                )),
            )
            .child(
                tool("lens-close", GIcon::Close, "Close").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.put_down(window, cx);
                    },
                )),
            );
        let menu = lens.menu.map(|at| {
            let path = lens.pictures[lens.at].path.clone();
            self.loupe_menu(at, path, lens.loupe, &ink, cx)
        });
        let layer = div()
            .id("lens")
            .track_focus(&lens.focus)
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .rounded(ink.round)
            .bg(black().opacity(0.86))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let view = self::view(window);
                let middle = point(gpui_kit::px(view.0 / 2.), gpui_kit::px(view.1 / 2.));
                let Some(lens) = &mut this.lens else { return };
                match event.keystroke.key.as_str() {
                    "left" => lens.turn(-1),
                    "right" => lens.turn(1),
                    "=" | "+" => lens.zoom(lens.zoom * 1.25, middle, view),
                    "-" => lens.zoom(lens.zoom / 1.25, middle, view),
                    "0" => lens.zoom(1., middle, view),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                let view = self::view(window);
                let Some(lens) = &mut this.lens else { return };
                let delta = event.delta.pixel_delta(gpui_kit::px(40.));
                let by = match delta.y.is_zero() {
                    true => f32::from(delta.x),
                    false => f32::from(delta.y),
                };
                let by = (by * 0.002 * lens.loupe.speed()).exp();
                match lens.peering() {
                    Some(_) => lens.loupe.stretch(usize::from(event.modifiers.shift), by),
                    None => lens.zoom(lens.zoom * by, event.position, view),
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if this.close_lens_menu(cx) {
                        return;
                    }
                    let view = self::view(window);
                    let Some(lens) = &mut this.lens else { return };
                    let since = Instant::now();
                    let glass = lens.zoom <= 1. && lens.covers(event.position, view);
                    lens.held = Some(Held {
                        from: event.position,
                        off: lens.off,
                        moved: false,
                        at: event.position,
                        since,
                        glass,
                    });
                    if !glass {
                        return;
                    }
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PRESS).await;
                        let _ = this.update(cx, |this, cx| {
                            let held = this.lens.as_mut().and_then(|lens| lens.held.as_mut());
                            if let Some(held) = held.filter(|held| held.since == since) {
                                held.moved = true;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(lens) = &mut this.lens {
                        lens.held = None;
                        lens.menu = Some(event.position);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let view = self::view(window);
                let Some(lens) = &mut this.lens else { return };
                if event.pressed_button != Some(MouseButton::Left) && lens.held.take().is_some() {
                    cx.notify();
                }
                if lens.drag(event.position, view) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    let view = self::view(window);
                    let Some(lens) = &mut this.lens else { return };
                    if lens.held.take().is_none_or(|held| held.moved) {
                        cx.notify();
                        return;
                    }
                    if lens.covers(event.position, view) {
                        let to = if lens.zoom > 1. { 1. } else { CLOSER };
                        lens.zoom(to, event.position, view);
                        cx.notify();
                    } else {
                        this.put_down(window, cx);
                    }
                }),
            )
            .child(
                img(lens.pictures[lens.at].path.clone())
                    .absolute()
                    .left(raw((view.0 - w) / 2. + lens.off.0))
                    .top(raw((view.1 - h) / 2. + lens.off.1))
                    .w(raw(w))
                    .h(raw(h))
                    .object_fit(ObjectFit::Contain)
                    .id(("lens-picture-image", lens.at)),
            )
            .children(arrows.into_iter().flatten())
            .child(corner)
            .children(glass)
            .children(menu);
        Some(deferred(layer).with_priority(2).into_any_element())
    }
}

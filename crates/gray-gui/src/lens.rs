use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray};
use crate::icons::GIcon;
use crate::model::Picture;
use crate::remote;
use crate::theme::{Ink, ink, px};

const NEAREST: f32 = 12.;
const CLOSER: f32 = 2.5;
const STILL: f32 = 4.;

pub struct Lens {
    pictures: Vec<Picture>,
    at: usize,
    zoom: f32,
    off: (f32, f32),
    held: Option<Held>,
    focus: FocusHandle,
}

struct Held {
    from: Point<Pixels>,
    off: (f32, f32),
    moved: bool,
}

fn dimensions(path: &Path) -> Option<(f32, f32)> {
    static KNOWN: OnceLock<Mutex<HashMap<PathBuf, (f32, f32)>>> = OnceLock::new();
    let mut known = KNOWN
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(size) = known.get(path) {
        return Some(*size);
    }
    let (w, h) = image::image_dimensions(path).ok()?;
    let size = (w.max(1) as f32, h.max(1) as f32);
    known.insert(path.to_path_buf(), size);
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

impl Lens {
    fn fitted(&self, view: (f32, f32)) -> (f32, f32) {
        let (w, h) = self.pictures[self.at].size;
        let fit = (view.0 * 0.9 / w).min(view.1 * 0.84 / h).min(1.);
        (w * fit, h * fit)
    }

    fn shown(&self, view: (f32, f32)) -> (f32, f32) {
        let (w, h) = self.fitted(view);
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
        self.lens = Some(Lens {
            pictures,
            at,
            zoom: 1.,
            off: (0., 0.),
            held: None,
            focus,
        });
        cx.notify();
    }

    pub fn put_down(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.lens.take().is_some();
        if open {
            self.refocus(window, cx);
            cx.notify();
        }
        open
    }

    pub fn thumbnails(
        &self,
        name: String,
        pictures: Vec<Picture>,
        (wide, tall): (f32, f32),
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = h_flex().flex_wrap().items_start().gap(px(8.));
        for (n, Picture { path, size }) in pictures.iter().enumerate() {
            let fit = (wide / size.0).min(tall / size.1).min(1.);
            let all = pictures.clone();
            out = out.child(
                div()
                    .id(SharedString::from(format!("{name}-{n}")))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.magnify(all.clone(), n, window, cx)
                    }))
                    .child(
                        img(path.clone())
                            .w(px(size.0 * fit))
                            .h(px(size.1 * fit))
                            .object_fit(ObjectFit::Contain)
                            .rounded(ink.round),
                    ),
            );
        }
        out
    }

    pub fn lens_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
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
            let button = tool(id, icon, about).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(lens) = &mut this.lens {
                    lens.turn(by);
                    cx.notify();
                }
            }));
            still(div().absolute().top(raw(view.1 / 2. - 18.)))
                .map(|s| match by {
                    1 => s.right(px(16.)),
                    _ => s.left(px(16.)),
                })
                .child(button)
        };
        let many = lens.pictures.len() > 1;
        let arrows = many.then(|| {
            [
                beside("lens-before", GIcon::ChevronLeft, "Previous", -1, cx),
                beside("lens-after", GIcon::ChevronRight, "Next", 1, cx),
            ]
        });
        let corner = still(h_flex().absolute().top(px(12.)).right(px(16.)).gap(px(4.)))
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
                let by = f32::from(event.delta.pixel_delta(gpui_kit::px(40.)).y);
                lens.zoom(lens.zoom * (by * 0.002).exp(), event.position, view);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some(lens) = &mut this.lens {
                        lens.held = Some(Held {
                            from: event.position,
                            off: lens.off,
                            moved: false,
                        });
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let view = self::view(window);
                let Some(lens) = &mut this.lens else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    lens.held = None;
                }
                let Some(held) = &mut lens.held else { return };
                let x = f32::from(event.position.x - held.from.x);
                let y = f32::from(event.position.y - held.from.y);
                held.moved |= x.hypot(y) > STILL;
                if held.moved {
                    lens.off = (held.off.0 + x, held.off.1 + y);
                    lens.settle(view);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    let view = self::view(window);
                    let Some(lens) = &mut this.lens else { return };
                    if lens.held.take().is_none_or(|held| held.moved) {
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
                    .object_fit(ObjectFit::Contain),
            )
            .children(arrows.into_iter().flatten())
            .child(corner);
        Some(deferred(layer).with_priority(2).into_any_element())
    }
}

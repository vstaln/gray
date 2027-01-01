use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use crate::agents::jobs::Watched;
use crate::app::{Gray, NARROW};
use crate::art::icons::GIcon;
use crate::look::theme::{ink, px, scale};
use crate::panes::lens::Easel;

const KEY: &str = "float_corner";
const WIDE: f32 = 440.;
const TALL: f32 = 380.;
const GAP: f32 = 16.;
const FADES: Duration = Duration::from_millis(140);
const STALE: Duration = Duration::from_millis(80);
const PULL: f32 = 380.;
const DRAG: f32 = 31.;
const THROW: f32 = 0.16;
const RIGHT: u8 = 1;
const BOTTOM: u8 = 2;

type Pair = (f32, f32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    Subagent,
    Pictures,
    Job,
}

impl Showing {
    fn about(self) -> (GIcon, &'static str) {
        match self {
            Self::Subagent => (GIcon::Bot, "Subagent"),
            Self::Pictures => (GIcon::Image, "Picture"),
            Self::Job => (GIcon::SquareTerminal, "Background"),
        }
    }
}

pub struct Panel {
    pub title: AnyElement,
    pub tools: AnyElement,
    pub body: AnyElement,
}

struct Shifting;

struct Unseen;

impl Render for Unseen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct Grab {
    from: Point<Pixels>,
    at: Pair,
    moved: bool,
}

pub struct Float {
    pub pictures: Option<Easel>,
    pub job: Option<Watched>,
    front: Showing,
    corner: Option<u8>,
    at: Option<Pair>,
    speed: Pair,
    tick: Instant,
    born: Instant,
    leaving: Option<Instant>,
    grab: Option<Grab>,
    pub blank: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for Float {
    fn default() -> Self {
        Self {
            pictures: None,
            job: None,
            front: Showing::Subagent,
            corner: None,
            at: None,
            speed: (0., 0.),
            tick: Instant::now(),
            born: Instant::now(),
            leaving: None,
            grab: None,
            blank: Rc::default(),
        }
    }
}

impl Float {
    fn spring(&mut self, to: Pair, passed: f32) -> bool {
        let Some(at) = &mut self.at else { return true };
        let step = passed / 4.;
        for _ in 0..4 {
            self.speed.0 += ((to.0 - at.0) * PULL - self.speed.0 * DRAG) * step;
            self.speed.1 += ((to.1 - at.1) * PULL - self.speed.1 * DRAG) * step;
            at.0 += self.speed.0 * step;
            at.1 += self.speed.1 * step;
        }
        let far = (to.0 - at.0).hypot(to.1 - at.1);
        let still = far < 0.5 && self.speed.0.hypot(self.speed.1) < 12.;
        if still {
            *at = to;
            self.speed = (0., 0.);
        }
        still
    }
}

impl Gray {
    fn afloat(&self) -> Vec<Showing> {
        [
            self.pane_view
                .inspector
                .is_some()
                .then_some(Showing::Subagent),
            self.float.pictures.is_some().then_some(Showing::Pictures),
            self.float.job.is_some().then_some(Showing::Job),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub fn in_front(&self, what: Showing) -> bool {
        self.float.leaving.is_none() && self.float.front == what && self.afloat().contains(&what)
    }

    fn sink(&mut self, what: Showing) {
        match what {
            Showing::Subagent => self.pane_view.inspector = None,
            Showing::Pictures => self.float.pictures = None,
            Showing::Job => self.float.job = None,
        }
    }

    pub fn surface(&mut self, what: Showing, cx: &mut Context<Self>) {
        if self.float.leaving.take().is_some() {
            for other in self.afloat().into_iter().filter(|o| *o != what) {
                self.sink(other);
            }
        }
        if self.afloat().len() < 2 && self.float.front != what || self.float.at.is_none() {
            self.float.born = Instant::now();
        }
        self.float.front = what;
        cx.notify();
    }

    pub fn close_float(&mut self, what: Showing, cx: &mut Context<Self>) {
        match self.afloat().len() {
            0 | 1 => self.float.leaving = Some(Instant::now()),
            _ => self.sink(what),
        }
        cx.notify();
    }

    pub fn keep_picture(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let shown = crate::panes::lens::sized(&[path]);
        self.keep_pictures(shown, 0, cx);
    }

    fn room(&self, window: &Window) -> Bounds<Pixels> {
        let view = window.viewport_size();
        let top = gpui_kit::px(40. * scale());
        let docked = self.sidebar_view.sidebar && f32::from(view.width) / scale() >= NARROW;
        let side = match docked {
            true => px(self.sidebar_view.sidebar_width),
            false => gpui_kit::px(0.),
        };
        let left = match self.prefs.sidebar_left() {
            true => side,
            false => gpui_kit::px(0.),
        };
        let whole = Bounds::new(point(left, top), size(view.width - side, view.height - top));
        if self.settings.is_some() || self.home && !self.boxed {
            return whole;
        }
        let least = gpui_kit::px(280. * scale());
        let roomy = |area: &Bounds<Pixels>| area.size.width > least && area.size.height > least;
        let blank = Some(self.float.blank.get()).filter(roomy).unwrap_or(whole);
        if self.home {
            return blank;
        }
        let chats = self.grid.slots().filter_map(|side| {
            let talk = self.talks.get(side)?;
            let area = talk.list.viewport_bounds();
            (!talk.rows.is_empty() && !area.is_empty()).then_some(area)
        });
        chats
            .reduce(|all, one| all.union(&one))
            .filter(roomy)
            .unwrap_or(blank)
    }

    fn rest_at(&mut self, middle: Pair, window: &mut Window, cx: &mut Context<Self>) {
        let room = self.room(window).center();
        let float = &mut self.float;
        if float.tick.elapsed() > STALE {
            float.speed = (0., 0.);
        }
        let x = middle.0 + float.speed.0 * THROW;
        let y = middle.1 + float.speed.1 * THROW;
        let right = if x > f32::from(room.x) { RIGHT } else { 0 };
        let bottom = if y > f32::from(room.y) { BOTTOM } else { 0 };
        let corner = right | bottom;
        float.tick = Instant::now();
        if float.corner.replace(corner) != Some(corner)
            && let Err(e) = self.prefs.set(&[KEY], Some(json!(corner)))
        {
            crate::app::complain(e, window, cx);
        }
    }

    pub fn float_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let gone = self.float.leaving.is_some_and(|at| at.elapsed() >= FADES);
        if gone {
            for what in self.afloat() {
                self.sink(what);
            }
        }
        let open = self.afloat();
        let Some(last) = open.last().copied() else {
            self.float.at = None;
            self.float.leaving = None;
            self.float.grab = None;
            return None;
        };
        if !open.contains(&self.float.front) {
            self.float.front = last;
        }
        let front = self.float.front;
        let ink = ink(cx);
        let gap = GAP * scale();
        let room = self.room(window);
        let (left, top) = (f32::from(room.left()), f32::from(room.top()));
        let (right, bottom) = (f32::from(room.right()), f32::from(room.bottom()));
        let wide = (WIDE * scale()).min(right - left - gap * 2.);
        let tall = (TALL * scale()).min(bottom - top - gap * 2.);

        let dropped =
            !cx.has_active_drag() && self.float.grab.as_ref().is_some_and(|grab| grab.moved);
        if dropped {
            self.float.grab = None;
            let at = self.float.at.unwrap_or_default();
            self.rest_at((at.0 + wide / 2., at.1 + tall / 2.), window, cx);
        }
        let corner = *self.float.corner.get_or_insert_with(|| {
            let saved = self.prefs.all.get(KEY).and_then(|v| v.as_u64());
            saved.map_or(RIGHT | BOTTOM, |c| c as u8 & (RIGHT | BOTTOM))
        });
        let to = (
            match corner & RIGHT {
                0 => left + gap,
                _ => right - gap - wide,
            },
            match corner & BOTTOM {
                0 => top + gap,
                _ => bottom - gap - tall,
            },
        );
        let float = &mut self.float;
        let held = float.grab.as_ref().is_some_and(|grab| grab.moved);
        if float.at.is_none() {
            let rise = if corner & BOTTOM == 0 { -gap } else { gap };
            float.at = Some((to.0, to.1 + rise));
            float.speed = (0., 0.);
            float.tick = Instant::now();
        }
        let settled = held || {
            let passed = float.tick.elapsed().as_secs_f32().min(0.05);
            float.tick = Instant::now();
            float.spring(to, passed)
        };
        let share = |since: Instant| (since.elapsed().as_secs_f32() / FADES.as_secs_f32()).min(1.);
        let seen = match float.leaving {
            Some(since) => 1. - share(since),
            None => share(float.born),
        };
        if !settled || seen < 1. {
            window.request_animation_frame();
        }
        let at = float.at.unwrap_or(to);

        let panel = match front {
            Showing::Subagent => self.inspector_panel(cx),
            Showing::Pictures => self.pictures_panel(cx),
            Showing::Job => self.job_panel(cx),
        }?;
        let tabs = (open.len() > 1).then(|| {
            h_flex()
                .flex_none()
                .gap(px(2.))
                .children(open.iter().map(|what| {
                    let what = *what;
                    let (icon, about) = what.about();
                    let tint = if what == front { ink.text } else { ink.mute };
                    Button::new(about)
                        .ghost()
                        .xsmall()
                        .when(what == front, |s| s.bg(ink.pick))
                        .child(Icon::new(icon).size(px(13.)).text_color(tint))
                        .tooltip(about)
                        .on_click(cx.listener(move |this, _, _, cx| this.surface(what, cx)))
                }))
        });
        let header = h_flex()
            .id("float-grip")
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.float.grab = this.float.at.map(|at| Grab {
                        from: event.position,
                        at,
                        moved: false,
                    });
                }),
            )
            .on_drag(Shifting, |_, _, _, cx| cx.new(|_| Unseen))
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<Shifting>, window, cx| {
                    let view = window.viewport_size();
                    let float = &mut this.float;
                    let Some(grab) = &mut float.grab else { return };
                    grab.moved = true;
                    let by = drag.event.position - grab.from;
                    let next = (
                        (grab.at.0 + f32::from(by.x))
                            .clamp(0., (f32::from(view.width) - wide).max(0.)),
                        (grab.at.1 + f32::from(by.y))
                            .clamp(0., (f32::from(view.height) - tall).max(0.)),
                    );
                    let was = float.at.replace(next).unwrap_or(next);
                    let passed = float.tick.elapsed().as_secs_f32().clamp(0.004, 0.1);
                    float.tick = Instant::now();
                    float.speed = (
                        float.speed.0 * 0.4 + (next.0 - was.0) / passed * 0.6,
                        float.speed.1 * 0.4 + (next.1 - was.1) / passed * 0.6,
                    );
                    cx.notify();
                }),
            )
            .flex_none()
            .h(ink.row(46.))
            .line_height(relative(1.3))
            .px(px(12.))
            .gap(px(8.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .children(tabs)
            .child(panel.title)
            .child(panel.tools)
            .child(
                Button::new("float-close")
                    .ghost()
                    .xsmall()
                    .child(Icon::new(GIcon::Close).size(px(13.)).text_color(ink.mute))
                    .tooltip("Close")
                    .on_click(cx.listener(move |this, _, _, cx| this.close_float(front, cx))),
            );
        let raw = gpui_kit::px;
        Some(
            v_flex()
                .id("float")
                .absolute()
                .left(raw(at.0))
                .top(raw(at.1))
                .w(raw(wide))
                .h(raw(tall))
                .opacity(seen)
                .occlude()
                .overflow_hidden()
                .rounded(ink.round)
                .border(ink.edge)
                .border_color(ink.line)
                .bg(ink.frame)
                .shadow_lg()
                .child(header)
                .child(panel.body)
                .into_any_element(),
        )
    }
}

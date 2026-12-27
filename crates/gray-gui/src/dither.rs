use std::time::{Duration, Instant};

use gpui_kit::*;

const CELL: f32 = 3.;
pub const HEX: f32 = 7.;
const SETTLE: f32 = 0.055;
const GROW: f32 = 0.16;
const CALM: f32 = 0.22;
const DRIFT_FRAME: Duration = Duration::from_millis(33);

pub fn between(from: Hsla, to: Hsla, along: f32) -> Hsla {
    let turn = (to.h - from.h + 1.5).rem_euclid(1.) - 0.5;
    let mix = |a: f32, b: f32| a + (b - a) * along;
    Hsla {
        h: (from.h + turn * along).rem_euclid(1.),
        s: mix(from.s, to.s),
        l: mix(from.l, to.l),
        a: mix(from.a, to.a),
    }
}

pub fn hexagon(center: Point<Pixels>, radius: f32) -> Path<Pixels> {
    let (wide, high) = (radius * 0.5, radius * 3f32.sqrt() / 2.);
    let at = |x: f32, y: f32| center + point(px(x), px(y));
    let (left, right) = (at(-radius, 0.), at(radius, 0.));
    let (top_left, top_right) = (at(-wide, -high), at(wide, -high));
    let (low_left, low_right) = (at(-wide, high), at(wide, high));
    let mut path = Path::new(left);
    let solid = (point(0., 1.), point(0., 1.), point(0., 1.));
    path.push_triangle((left, top_left, low_left), solid);
    path.push_triangle((top_left, top_right, low_left), solid);
    path.push_triangle((top_right, low_right, low_left), solid);
    path.push_triangle((top_right, right, low_right), solid);
    path
}

fn half_hexagon(center: Point<Pixels>, radius: f32) -> Path<Pixels> {
    let high = radius.abs() * 3f32.sqrt() / 2.;
    let at = |x: f32, y: f32| center + point(px(x), px(y));
    let (top, low, tip) = (at(0., -high), at(0., high), at(radius, 0.));
    let (top_out, low_out) = (at(radius * 0.5, -high), at(radius * 0.5, high));
    let mut path = Path::new(top);
    let solid = (point(0., 1.), point(0., 1.), point(0., 1.));
    path.push_triangle((top, top_out, low), solid);
    path.push_triangle((top_out, low_out, low), solid);
    path.push_triangle((top_out, tip, low_out), solid);
    path
}

pub fn capped_hexagon(center: Point<Pixels>, radius: f32, way: f32) -> Path<Pixels> {
    let high = radius * 3f32.sqrt() / 2. * way;
    let at = |x: f32, y: f32| center + point(px(x), px(y));
    let (left, right) = (at(-radius, 0.), at(radius, 0.));
    let (left_out, right_out) = (at(-radius * 0.5, high), at(radius * 0.5, high));
    let mut path = Path::new(left);
    let solid = (point(0., 1.), point(0., 1.), point(0., 1.));
    path.push_triangle((left, left_out, right), solid);
    path.push_triangle((left_out, right_out, right), solid);
    path
}

pub fn flush_row(y: usize, columns: usize) -> impl Iterator<Item = f32> {
    let odd = y % 2;
    (0..columns + odd).map(move |x| x as f32 + 0.5 * (1 - odd) as f32)
}

pub fn flush_cell(center: Point<Pixels>, radius: f32, across: f32, columns: usize) -> Path<Pixels> {
    match across {
        a if a <= 0. => half_hexagon(center, radius),
        a if a >= columns as f32 => half_hexagon(center, -radius),
        _ => hexagon(center, radius),
    }
}

pub fn comb(bounds: Bounds<Pixels>, cells: Vec<(Path<Pixels>, Hsla)>, window: &mut Window) {
    window.paint_layer(bounds, |window| {
        for (path, color) in cells {
            window.paint_path(path, color);
        }
    });
}

pub fn hidden(bounds: Bounds<Pixels>, window: &Window) -> bool {
    !window.content_mask().bounds.intersects(&bounds)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Moves {
    Never,
    Follow,
    Grow,
    Drift,
}

struct Flow {
    shown: f32,
    stir: f32,
    beat: f32,
    grown: bool,
    waking: bool,
    seen: Option<Instant>,
}

#[derive(Clone, Copy)]
pub struct Pose {
    pub shown: f32,
    stir: f32,
    beat: f32,
}

impl Pose {
    fn wave(&self, x: f32, y: f32) -> f32 {
        let slow = (x * 0.021 - self.beat + y * 0.9).sin();
        let quick = (x * 0.055 - self.beat * 2. + y * 0.5).sin();
        (slow + quick) * 0.5 * self.stir
    }
}

fn ease(from: &mut f32, to: f32, lag: f32, passed: f32) -> bool {
    *from += (to - *from) * (1. - (-passed / lag).exp());
    if (to - *from).abs() < 0.002 {
        *from = to;
    }
    *from != to
}

pub fn flow(id: ElementId, full: f32, moves: Moves, window: &mut Window, cx: &mut App) -> Pose {
    if moves == Moves::Never || cx.reduce_motion() {
        return Pose {
            shown: full,
            stir: 0.,
            beat: 0.,
        };
    }
    let grows = matches!(moves, Moves::Grow | Moves::Drift);
    let state = window.use_keyed_state(id, cx, |_, _| Flow {
        shown: if grows { 0. } else { full },
        stir: 0.,
        beat: 0.,
        grown: !grows,
        waking: false,
        seen: None,
    });
    let drifts = moves == Moves::Drift;
    let (pose, busy, wake) = state.update(cx, |flow, _| {
        let now = Instant::now();
        let passed = flow
            .seen
            .map_or(0., |seen| now.duration_since(seen).as_secs_f32().min(0.1));
        let lag = if flow.grown { SETTLE } else { GROW };
        let moving = ease(&mut flow.shown, full, lag, passed);
        flow.grown |= !moving;
        let calming = ease(&mut flow.stir, f32::from(drifts), CALM, passed);
        flow.beat += passed * (0.8 + flow.shown * 2.8);
        let busy = moving || calming;
        flow.seen = (busy || drifts).then_some(now);
        let wake = drifts && !busy && !flow.waking;
        flow.waking |= wake;
        let pose = Pose {
            shown: flow.shown,
            stir: flow.stir,
            beat: flow.beat,
        };
        (pose, busy, wake)
    });
    if busy {
        window.request_animation_frame();
    } else if wake {
        let view = window.current_view();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(DRIFT_FRAME).await;
            state.update(cx, |flow, _| flow.waking = false);
            cx.update(|cx| cx.notify(view));
        })
        .detach();
    }
    pose
}

struct Honeycomb {
    pitch: f32,
    reach: f32,
    columns: usize,
    rows: usize,
    top: f32,
}

impl Honeycomb {
    fn over(wide: f32, high: f32) -> Self {
        let columns = (wide / HEX).floor().max(1.);
        let pitch = wide / columns;
        let reach = pitch / 3f32.sqrt();
        let rows = ((high - reach * 2.) / (reach * 1.5)).floor().max(0.) as usize + 1;
        Self {
            pitch,
            reach,
            columns: columns as usize,
            rows,
            top: (high - (rows as f32 - 1.) * reach * 1.5) / 2.,
        }
    }

    fn cells(&self) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        (0..self.rows).flat_map(move |y| {
            let top = self.top + y as f32 * self.reach * 1.5;
            flush_row(y, self.columns).map(move |across| (y, across, top))
        })
    }
}

#[derive(Clone, Copy)]
pub struct Paint {
    pub ends: (Hsla, Hsla),
    pub unlit: Hsla,
    pub solid: bool,
}

fn fill_gauge(bounds: Bounds<Pixels>, pose: Pose, closing: f32, paint: Paint, window: &mut Window) {
    if hidden(bounds, window) {
        return;
    }
    let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let tone = |along: f32| match along <= pose.shown {
        true => between(paint.ends.0, paint.ends.1, along),
        false => paint.unlit,
    };
    if paint.solid {
        let columns = (wide / CELL).ceil() as usize;
        for x in 0..columns {
            let origin = bounds.origin + point(px(x as f32 * CELL), px(0.));
            let area = Bounds::new(origin, size(px(CELL), px(high)));
            let color = tone((x as f32 + 0.5) / columns as f32);
            window.paint_quad(fill(area.intersect(&bounds), color));
        }
        return;
    }
    let honey = Honeycomb::over(wide, high);
    let mut drawn = Vec::new();
    for (y, across, top) in honey.cells() {
        let left = across * honey.pitch;
        let along = left / wide;
        let mut share = 0.3 + along * 0.62;
        if along <= pose.shown {
            share += closing * 0.3 * (1. - along);
            share *= 1. + pose.wave(left, y as f32) * 0.42;
        }
        let center = bounds.origin + point(px(left), px(top));
        let radius = honey.reach * share.clamp(0.12, 0.96);
        let cell = flush_cell(center, radius, across, honey.columns);
        drawn.push((cell, tone(along)));
    }
    comb(bounds, drawn, window);
}

pub fn gauge(
    id: impl Into<ElementId>,
    full: f32,
    paint: Paint,
    moves: Moves,
) -> impl IntoElement + Styled {
    let id = id.into();
    canvas(
        move |_, window, cx| flow(id, full, moves, window, cx),
        move |bounds, pose, window, _| fill_gauge(bounds, pose, 0., paint, window),
    )
    .absolute()
    .inset_0()
}

pub struct Dial {
    pub at: Option<f32>,
    pub paint: Paint,
    pub thumb: Hsla,
    pub floor: Hsla,
    pub rounded: Pixels,
    pub moves: bool,
}

pub fn dial(id: impl Into<ElementId>, dial: Dial) -> impl IntoElement + Styled {
    let id = id.into();
    let at = dial.at.unwrap_or_default();
    let moves = match dial.moves {
        false => Moves::Never,
        true if dial.paint.solid || dial.at.is_none() => Moves::Follow,
        true => Moves::Drift,
    };
    canvas(
        move |_, window, cx| flow(id, at, moves, window, cx),
        move |bounds, pose, window, _| {
            let wide = f32::from(bounds.size.width);
            let high = f32::from(bounds.size.height);
            let top = ((pose.shown - 0.9) / 0.1).clamp(0., 1.);
            if top > 0. {
                let glow = dial.paint.ends.1;
                let ring =
                    BoxShadow::new(px(0.), px(0.), glow.opacity(0.55 * top)).spread_radius(px(1.));
                let halo =
                    BoxShadow::new(px(0.), px(0.), glow.opacity(0.34 * top)).blur_radius(px(18.));
                window.paint_drop_shadows(bounds, Corners::all(dial.rounded), &[halo, ring]);
                window.paint_quad(fill(bounds, dial.floor).corner_radii(dial.rounded));
            }
            fill_gauge(bounds, pose, top, dial.paint, window);
            if dial.at.is_some() {
                let left = pose.shown * (wide - THUMB);
                let area = Bounds::new(
                    bounds.origin + point(px(left), px(0.)),
                    size(px(THUMB), px(high)),
                );
                if let Some(path) = tall(area) {
                    window.paint_path(path, dial.thumb);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

const THUMB: f32 = 13.;

fn tall(area: Bounds<Pixels>) -> Option<Path<Pixels>> {
    let (wide, high) = (f32::from(area.size.width), f32::from(area.size.height));
    let cut = wide / 2. / 3f32.sqrt();
    let corners = [
        (wide / 2., 0.),
        (wide, cut),
        (wide, high - cut),
        (wide / 2., high),
        (0., high - cut),
        (0., cut),
    ]
    .map(|(x, y)| area.origin + point(px(x), px(y)));
    let mut path = PathBuilder::fill();
    path.add_polygon(&corners, true);
    path.build().ok()
}

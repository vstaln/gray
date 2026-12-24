use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;
use serde::Deserialize;

use crate::theme::{Ink, px};

const DRAW_MS: u64 = 1200;
const LASTS: Duration = Duration::from_millis(DRAW_MS);
const MARK_FADE_MS: f32 = 300.0;
const TITLE_FADE_START_MS: f32 = 600.0;
const TITLE_FADE_END_MS: f32 = 1100.0;

#[derive(Deserialize)]
struct Stroke {
    path: Vec<[f32; 2]>,
    start: f32,
    dur: f32,
    ease: [f32; 4],
}

#[derive(Deserialize)]
struct Pens {
    band: f32,
    hull: Vec<[f32; 2]>,
    end: f32,
    strokes: Vec<Stroke>,
}

static PENS: LazyLock<Pens> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../gray/assets/logo-pens.json"))
        .expect("bundled logo-pens.json parses")
});

fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn intro_progress(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    0.6 * t + 0.4 * (1.0 - (1.0 - t) * (1.0 - t))
}

fn cubic_bezier(x: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    let curve = |s: f32, p1: f32, p2: f32| {
        3.0 * (1.0 - s) * (1.0 - s) * s * p1 + 3.0 * (1.0 - s) * s * s * p2 + s * s * s
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if curve(mid, x1, x2) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve((lo + hi) / 2.0, y1, y2).clamp(0.0, 1.0)
}

fn drawn(path: &[[f32; 2]], frac: f32) -> Vec<[f32; 2]> {
    let lens: Vec<f32> = path
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .collect();
    let mut want = frac * lens.iter().sum::<f32>();
    let mut out = vec![path[0]];
    for (w, len) in path.windows(2).zip(lens) {
        if want <= len {
            let k = if len > 0.0 { want / len } else { 0.0 };
            out.push([
                w[0][0] + (w[1][0] - w[0][0]) * k,
                w[0][1] + (w[1][1] - w[0][1]) * k,
            ]);
            return out;
        }
        want -= len;
        out.push(w[1]);
    }
    out
}

fn clip_to_hull(mut poly: Vec<[f32; 2]>, hull: &[[f32; 2]]) -> Vec<[f32; 2]> {
    for i in 0..hull.len() {
        let [ax, ay] = hull[i];
        let [bx, by] = hull[(i + 1) % hull.len()];
        let side = |p: [f32; 2]| (bx - ax) * (p[1] - ay) - (by - ay) * (p[0] - ax);
        let mut next = Vec::with_capacity(poly.len() + 1);
        for k in 0..poly.len() {
            let p1 = poly[k];
            let p2 = poly[(k + 1) % poly.len()];
            let d1 = side(p1);
            let d2 = side(p2);
            if d1 >= 0.0 {
                next.push(p1);
                if d2 < 0.0 {
                    let t = d1 / (d1 - d2);
                    next.push([p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t]);
                }
            } else if d2 >= 0.0 {
                let t = d1 / (d1 - d2);
                next.push([p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t]);
            }
        }
        poly = next;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

fn paint_poly(
    poly: Vec<[f32; 2]>,
    hull: &[[f32; 2]],
    origin: Point<Pixels>,
    x0: f32,
    y0: f32,
    scale: f32,
    color: Hsla,
    window: &mut Window,
) {
    let clipped = clip_to_hull(poly, hull);
    if clipped.len() < 3 {
        return;
    }
    let pts: Vec<Point<Pixels>> = clipped
        .into_iter()
        .map(|[x, y]| origin + point(px((x - x0) * scale), px((y - y0) * scale)))
        .collect();
    let mut path = PathBuilder::fill();
    path.add_polygon(&pts, true);
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn disc(center: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    (0..10)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 10.0;
            [center[0] + a.cos() * radius, center[1] + a.sin() * radius]
        })
        .collect()
}

fn mark(at: f32, plain: Hsla, bright: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let pens = &*PENS;
            let (x0, x1) = pens
                .hull
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p[0]), hi.max(p[0]))
                });
            let (y0, y1) = pens
                .hull
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p[1]), hi.max(p[1]))
                });
            let (mw, mh) = (x1 - x0, y1 - y0);
            let scale = (f32::from(bounds.size.width) / mw).min(f32::from(bounds.size.height) / mh);
            let origin = bounds.center() - point(px(mw * scale / 2.0), px(mh * scale / 2.0));

            let first = pens
                .strokes
                .iter()
                .map(|s| s.start)
                .fold(f32::INFINITY, f32::min);
            let progress = intro_progress(at);
            let time = first + progress * (pens.end - first);
            let mark_alpha = if at >= 1.0 {
                1.0
            } else {
                ease_out_cubic((at * DRAW_MS as f32) / MARK_FADE_MS)
            };
            let settled = ease_out_cubic((at - 0.65) / 0.35);
            let stroke_color = plain
                .blend(bright.opacity(0.7 + 0.3 * settled))
                .opacity(mark_alpha);
            let half = pens.band / 2.0;

            let mut tips: Vec<[f32; 2]> = Vec::new();
            for s in &pens.strokes {
                if time <= s.start {
                    continue;
                }
                let frac = if time >= s.start + s.dur {
                    1.0
                } else {
                    cubic_bezier(((time - s.start) / s.dur).clamp(0.0, 1.0), s.ease)
                };
                if frac <= 1e-6 {
                    continue;
                }
                let path = drawn(&s.path, frac);
                if frac < 1.0 {
                    if let Some(&tip) = path.last() {
                        tips.push(tip);
                    }
                }
                for w in path.windows(2) {
                    let (ax, ay) = (w[0][0], w[0][1]);
                    let (dx, dy) = (w[1][0] - ax, w[1][1] - ay);
                    let len = dx.hypot(dy);
                    if len <= f32::EPSILON {
                        continue;
                    }
                    let (nx, ny) = (-dy / len * half, dx / len * half);
                    let quad = vec![
                        [ax + nx, ay + ny],
                        [w[1][0] + nx, w[1][1] + ny],
                        [w[1][0] - nx, w[1][1] - ny],
                        [ax - nx, ay - ny],
                    ];
                    paint_poly(
                        quad,
                        &pens.hull,
                        origin,
                        x0,
                        y0,
                        scale,
                        stroke_color,
                        window,
                    );
                }
                for &joint in path.iter().skip(1).take(path.len().saturating_sub(2)) {
                    paint_poly(
                        disc(joint, half),
                        &pens.hull,
                        origin,
                        x0,
                        y0,
                        scale,
                        stroke_color,
                        window,
                    );
                }
            }

            for tip in tips {
                paint_poly(
                    disc(tip, half * 1.5),
                    &pens.hull,
                    origin,
                    x0,
                    y0,
                    scale,
                    bright.opacity(0.35 * mark_alpha),
                    window,
                );
                paint_poly(
                    disc(tip, half * 1.05),
                    &pens.hull,
                    origin,
                    x0,
                    y0,
                    scale,
                    bright.opacity(0.95 * mark_alpha),
                    window,
                );
            }
        },
    )
    .size_full()
}

fn brand_line(at: f32, mute: Hsla, text: Hsla, title_size: Pixels) -> Div {
    let title_alpha = if at >= 1.0 {
        1.0
    } else {
        let ms = at * DRAW_MS as f32;
        ease_out_cubic((ms - TITLE_FADE_START_MS) / (TITLE_FADE_END_MS - TITLE_FADE_START_MS))
    };
    let version = env!("CARGO_PKG_VERSION");
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .opacity(title_alpha)
        .text_size(title_size)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text)
                .child("Gray"),
        )
        .child(div().text_color(mute).child("\u{25c6}"))
        .child(div().text_color(mute).child(version))
}

fn welcome_frame(at: f32, mute: Hsla, text: Hsla, title_size: Pixels) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .pb(px(24.))
        .child(div().w(px(92.)).h(px(80.)).child(mark(at, mute, text)))
        .child(brand_line(at, mute, text, title_size))
}

pub fn welcome_header(key: usize, animate: bool, ink: &Ink) -> AnyElement {
    let mute = ink.mute;
    let text = ink.text;
    let title_size = ink.size(16.);
    if animate {
        div()
            .with_animation(
                ("welcome-intro", key),
                Animation::new(LASTS),
                move |s, at| s.child(welcome_frame(at, mute, text, title_size)),
            )
            .into_any_element()
    } else {
        welcome_frame(1.0, mute, text, title_size).into_any_element()
    }
}

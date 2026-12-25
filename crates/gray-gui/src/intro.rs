use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;
use serde::Deserialize;

use crate::theme::px;

const TOTAL_MS: u64 = 2200;
const WASH_MS: u64 = 500;
const LOADING_MS: u64 = 2000;
const LOADING_FADE_MS: f32 = 350.0;
const DRAW_START_MS: f32 = 150.0;
const DRAW_END_MS: f32 = 1050.0;
const SETTLE_END_MS: f32 = 1200.0;

pub const INTRO_DURATION: Duration = Duration::from_millis(TOTAL_MS + 600);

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

#[allow(clippy::too_many_arguments)]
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
        .map(|[x, y]| {
            origin
                + point(
                    gpui_kit::px((x - x0) * scale),
                    gpui_kit::px((y - y0) * scale),
                )
        })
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

fn mark(at: f32, color: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let ms = at * SETTLE_END_MS;
            if at < 1.0 && ms < DRAW_START_MS {
                return;
            }
            let pens = &*PENS;
            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
            for &[x, y] in &pens.hull {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            let pw = (max_x - min_x).max(1.0);
            let ph = (max_y - min_y).max(1.0);
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            let scale = (bw / pw).min(bh / ph);
            let ox = f32::from(bounds.origin.x) + (bw - pw * scale) * 0.5;
            let oy = f32::from(bounds.origin.y) + (bh - ph * scale) * 0.5;
            let origin = point(gpui_kit::px(ox), gpui_kit::px(oy));
            let x0 = min_x;
            let y0 = min_y;

            let (complete, time, stroke_alpha) = if at >= 1.0 {
                (true, pens.end, 1.0)
            } else if ms >= DRAW_END_MS {
                let settle = ((ms - DRAW_END_MS) / (SETTLE_END_MS - DRAW_END_MS)).clamp(0.0, 1.0);
                (true, pens.end, 0.9 + 0.1 * ease_out_cubic(settle))
            } else {
                let draw_t = ((ms - DRAW_START_MS) / (DRAW_END_MS - DRAW_START_MS)).clamp(0.0, 1.0);
                (
                    false,
                    intro_progress(draw_t) * pens.end,
                    0.78 + 0.12 * draw_t,
                )
            };

            let stroke_color = color.opacity(stroke_alpha);
            let half = pens.band * 0.5;
            let mut tips = Vec::new();

            for s in &pens.strokes {
                let frac = if complete {
                    1.0
                } else if time <= s.start {
                    0.0
                } else if time >= s.start + s.dur {
                    1.0
                } else {
                    cubic_bezier(((time - s.start) / s.dur).clamp(0.0, 1.0), s.ease)
                };
                if frac <= 1e-6 {
                    continue;
                }
                let path = drawn(&s.path, frac);
                if !complete
                    && frac < 1.0
                    && let Some(&tip) = path.last()
                {
                    tips.push(tip);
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
                for &pt in &path {
                    paint_poly(
                        disc(pt, half),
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
                    disc(tip, half * 1.45),
                    &pens.hull,
                    origin,
                    x0,
                    y0,
                    scale,
                    color,
                    window,
                );
            }
        },
    )
    .size_full()
}

pub fn welcome_wash(page: Hsla) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .with_animation(
            "welcome-wash",
            Animation::new(Duration::from_millis(WASH_MS)),
            move |s, at| s.bg(page.opacity(0.7 * (1.0 - ease_out_cubic(at)))),
        )
        .into_any_element()
}

pub fn loading_mark(width: f32, color: Hsla) -> AnyElement {
    div()
        .w(px(width))
        .h(px(width * (139.0 / 160.0)))
        .with_animation(
            "loading-mark",
            Animation::new(Duration::from_millis(LOADING_MS)).repeat(),
            move |s, at| {
                let ms = at * LOADING_MS as f32;
                let left = (LOADING_MS as f32 - ms) / LOADING_FADE_MS;
                s.opacity(left.clamp(0.0, 1.0))
                    .child(mark((ms / SETTLE_END_MS).min(1.0), color))
            },
        )
        .into_any_element()
}

pub fn welcome_mark(width: f32, color: Hsla, chat: Option<usize>) -> AnyElement {
    let height = width * (139.0 / 160.0);
    let plate = div()
        .flex_none()
        .size(px(width * 1.3))
        .flex()
        .items_center()
        .justify_center();
    let sized = div().w(px(width)).h(px(height));
    match chat {
        Some(chat) => plate
            .child(sized.with_animation(
                ("welcome-mark", chat),
                Animation::new(Duration::from_millis(SETTLE_END_MS as u64)),
                move |s, at| s.child(mark(at, color)),
            ))
            .into_any_element(),
        None => plate
            .child(sized.child(mark(1.0, color)))
            .into_any_element(),
    }
}

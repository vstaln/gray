use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::art::dither::{
    HEX, Moves, Paint, between, capped_hexagon, comb, flow, flush_cell, flush_row, hexagon, hidden,
};

fn risen(grown: f32, along: f32) -> f32 {
    let at = (grown * 1.7 - along * 0.7).clamp(0., 1.);
    1. - (1. - at).powi(3)
}

pub fn skyline(
    id: impl Into<ElementId>,
    heights: Vec<f32>,
    over: Option<usize>,
    paint: Paint,
    bright: Hsla,
    moves: Moves,
    seen: Rc<Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    let id = id.into();
    canvas(
        move |bounds, window, cx| {
            seen.set(bounds);
            flow(id, 1., moves, window, cx)
        },
        move |bounds, pose, window, _| {
            if hidden(bounds, window) {
                return;
            }
            let mut drawn = Vec::new();
            let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let each = wide / heights.len().max(1) as f32;
            let room = each - (each * 0.16).clamp(2., 8.);
            let fits = (room / HEX).floor().clamp(1., 14.);
            let pitch = (room / fits).min(HEX * 1.35);
            let reach = pitch / 3f32.sqrt();
            let step = reach * 1.5;
            for (i, height) in heights.iter().enumerate() {
                let tone = |up: f32| match over == Some(i) {
                    true => bright,
                    false => between(paint.ends.0, paint.ends.1, up),
                };
                let left = i as f32 * each + (each - pitch * fits) / 2.;
                let tall = height * risen(pose.shown, (i as f32 + 0.5) / heights.len() as f32);
                if paint.solid {
                    let tall = (tall * (high - 2.)).max(2.);
                    let area = Bounds::new(
                        bounds.origin + point(px(left), px(high - tall)),
                        size(px(pitch * fits), px(tall)),
                    );
                    let color = if *height > 0. { tone(0.) } else { paint.unlit };
                    window.paint_quad(fill(area, color));
                    continue;
                }
                let lit = (tall * (high - reach * 2.) / step).ceil() as usize;
                for y in 0..lit.max(1) {
                    let up = y as f32 * step / high;
                    let color = if y < lit { tone(up) } else { paint.unlit };
                    let share = if y < lit { 0.42 + up * 0.52 } else { 0.42 };
                    for across in flush_row(y, fits as usize) {
                        let center = bounds.origin
                            + point(
                                px(left + across * pitch),
                                px(high - reach - y as f32 * step),
                            );
                        let cell = flush_cell(center, reach * share, across, fits as usize);
                        drawn.push((cell, color));
                    }
                }
            }
            comb(bounds, drawn, window);
        },
    )
    .size_full()
}

const WEEKS: f32 = 53.;
const YEAR_SHAPE: f32 = (WEEKS + 0.34) / (7. * 1.1547);

fn day_spots(area: Bounds<Pixels>, i: usize) -> impl Iterator<Item = (Point<Pixels>, f32)> {
    let column = f32::from(area.size.width) / (WEEKS + 0.34);
    let (week, day) = (i / 7, i % 7);
    let spots = match (week % 2, day) {
        (0, _) => [Some((day as f32 + 0.5, 0.)), None],
        (_, 6) => [Some((7., -1.)), Some((0., 1.))],
        _ => [Some((day as f32 + 1., 0.)), None],
    };
    spots.into_iter().flatten().map(move |(down, cut)| {
        let across = px((week as f32 + 0.67) * column);
        let at = point(across, px(down * column * 1.1547));
        (area.origin + at, cut)
    })
}

pub fn year_cell(area: Bounds<Pixels>, at: Point<Pixels>) -> Option<usize> {
    let column = f32::from(area.size.width) / (WEEKS + 0.34);
    let far = |i: &usize| {
        let spots = day_spots(area, *i).map(|(center, _)| {
            let (x, y) = (f32::from(center.x - at.x), f32::from(center.y - at.y));
            x * x + y * y
        });
        spots.fold(f32::MAX, f32::min)
    };
    let week = (f32::from(at.x - area.origin.x) / column - 0.67).round();
    let near = (week - 1.).max(0.) as usize * 7..(week + 2.).clamp(0., WEEKS) as usize * 7;
    near.min_by(|a, b| far(a).total_cmp(&far(b)))
        .filter(|i| far(i) < column * column)
}

pub fn year(
    id: impl Into<ElementId>,
    shades: Vec<u8>,
    over: Option<usize>,
    paint: Paint,
    bright: Hsla,
    moves: Moves,
    seen: Rc<Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    let id = id.into();
    let mut chart = canvas(
        move |bounds, window, cx| {
            seen.set(bounds);
            flow(id, 1., moves, window, cx)
        },
        move |bounds, pose, window, _| {
            if hidden(bounds, window) {
                return;
            }
            let mut drawn = Vec::new();
            let reach = f32::from(bounds.size.width) / (WEEKS + 0.34) / 1.5;
            for i in 0..WEEKS as usize * 7 {
                let shade = shades.get(i).unwrap_or(&0);
                let grown = risen(pose.shown, (i / 7) as f32 / WEEKS);
                let much = f32::from(*shade) / 4.;
                let color = match (over == Some(i), shade) {
                    (true, _) => bright,
                    (_, 0) => paint.unlit,
                    _ => between(
                        paint.ends.0.opacity(0.45 + much * 0.55),
                        paint.ends.1,
                        much * much,
                    ),
                };
                let share = match (paint.solid, shade) {
                    (true, _) => 0.86,
                    (_, 0) => 0.3,
                    _ => 0.3 + (0.18 + much * 0.46) * grown,
                };
                drawn.extend(day_spots(bounds, i).map(|(center, cut)| {
                    let cell = match cut {
                        0. => hexagon(center, reach * share),
                        way => capped_hexagon(center, reach * share, way),
                    };
                    (cell, color)
                }));
            }
            comb(bounds, drawn, window);
        },
    )
    .w_full();
    chart.style().aspect_ratio = Some(YEAR_SHAPE);
    chart
}

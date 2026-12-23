use std::sync::LazyLock;
use std::time::Instant;

use gpui_kit::*;

const CELL: f32 = 3.;
const BAYER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn swell(x: f32, y: f32, at: f32) -> f32 {
    let a = (x * 0.021 + at * 0.5).sin();
    let b = (x * 0.047 - at * 0.8 + y * 0.12).sin();
    let c = (x * 0.009 + 1.7).cos();
    (a * 0.45 + b * 0.25 + c * 0.3) * 0.5 + 0.5
}

pub fn gauge(full: f32, lit: Hsla, unlit: Hsla, solid: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let columns = (f32::from(bounds.size.width) / CELL).ceil() as usize;
            let rows = (f32::from(bounds.size.height) / CELL).ceil() as usize;
            for (y, line) in (0..rows).map(|y| (y, &BAYER[y % 8])) {
                for x in 0..columns {
                    let along = (x as f32 + 0.5) / columns as f32;
                    let least = (f32::from(line[x % 8]) + 0.5) / 64.;
                    if !solid && 0.12 + along * 0.88 <= least {
                        continue;
                    }
                    let origin = bounds.origin + point(px(x as f32 * CELL), px(y as f32 * CELL));
                    let area = Bounds::new(origin, size(px(CELL), px(CELL)));
                    let color = if along <= full { lit } else { unlit };
                    window.paint_quad(fill(area.intersect(&bounds), color));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

pub fn dither(body: Hsla, spark: Hsla, moving: bool) -> impl IntoElement {
    let at = if moving {
        (START.elapsed().as_millis() / 120) as f32 * 0.12
    } else {
        0.
    };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let columns = (f32::from(bounds.size.width) / CELL).ceil() as usize;
            let rows = (f32::from(bounds.size.height) / CELL).ceil() as usize;
            let mut dot = |from: usize, to: usize, y: usize, color: Hsla| {
                let origin = bounds.origin + point(px(from as f32 * CELL), px(y as f32 * CELL));
                let area = Bounds::new(origin, size(px((to - from) as f32 * CELL), px(CELL)));
                window.paint_quad(fill(area.intersect(&bounds), color));
            };
            for y in 0..rows {
                let down = y as f32 / rows as f32;
                let mut run: Option<(usize, bool)> = None;
                for x in 0..=columns {
                    let lit = (x < columns)
                        .then(|| {
                            let along = x as f32 / columns as f32;
                            let wave = swell(x as f32, y as f32, at);
                            let rise = (along * 1.7).min((1. - along) * 5.).min(1.);
                            let much = rise * (1.05 - down) * (0.25 + wave * 0.75);
                            let least = (f32::from(BAYER[y % 8][x % 8]) + 0.5) / 64.;
                            (much > least).then_some(much > least + 0.4)
                        })
                        .flatten();
                    if run.map(|(_, hot)| hot) == lit {
                        continue;
                    }
                    if let Some((from, hot)) = run {
                        dot(from, x, y, if hot { spark } else { body });
                    }
                    run = lit.map(|hot| (x, hot));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

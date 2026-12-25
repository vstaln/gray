use gpui_kit::*;

const CELL: f32 = 3.;
const HEX: f32 = 7.;

fn between(from: Hsla, to: Hsla, along: f32) -> Hsla {
    let turn = (to.h - from.h + 1.5).rem_euclid(1.) - 0.5;
    let mix = |a: f32, b: f32| a + (b - a) * along;
    Hsla {
        h: (from.h + turn * along).rem_euclid(1.),
        s: mix(from.s, to.s),
        l: mix(from.l, to.l),
        a: mix(from.a, to.a),
    }
}

fn hexagon(center: Point<Pixels>, radius: f32) -> Option<Path<Pixels>> {
    let corners: [Point<Pixels>; 6] = std::array::from_fn(|i| {
        let (up, right) = (i as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
        center + point(px(up * radius), px(right * radius))
    });
    let mut path = PathBuilder::fill();
    path.add_polygon(&corners, true);
    path.build().ok()
}

pub fn gauge(full: f32, ends: (Hsla, Hsla), unlit: Hsla, solid: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let tone = |along: f32| match along <= full {
                true => between(ends.0, ends.1, along),
                false => unlit,
            };
            if solid {
                let columns = (wide / CELL).ceil() as usize;
                for x in 0..columns {
                    let origin = bounds.origin + point(px(x as f32 * CELL), px(0.));
                    let area = Bounds::new(origin, size(px(CELL), px(high)));
                    let color = tone((x as f32 + 0.5) / columns as f32);
                    window.paint_quad(fill(area.intersect(&bounds), color));
                }
                return;
            }
            let columns = (wide / HEX).floor();
            let pitch = wide / (columns + 0.5);
            let reach = pitch / 3f32.sqrt();
            let rows = ((high - reach * 2.) / (reach * 1.5)).floor() as usize + 1;
            let top = (high - (rows as f32 - 1.) * reach * 1.5) / 2.;
            for y in 0..rows {
                for x in 0..columns as usize {
                    let left = (x as f32 + 0.5 + (y % 2) as f32 * 0.5) * pitch;
                    let along = left / wide;
                    let center = bounds.origin + point(px(left), px(top + y as f32 * reach * 1.5));
                    if let Some(path) = hexagon(center, reach * (0.3 + along * 0.62)) {
                        window.paint_path(path, tone(along));
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

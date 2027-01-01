use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, Frame, RgbaImage};

use crate::extend::plugins;
use crate::look::theme::ink;

pub const CARD: [u32; 2] = [480, 360];
pub const LEAD: [u32; 2] = [1040, 520];
pub const PAGE: [u32; 2] = [1176, 444];
pub const SMALL: [u32; 2] = [152, 114];

const EDITION: u32 = 1;
const KEPT: usize = 64;
const SIDE: usize = 384;
const ICON: usize = 288;

const SPAN: f32 = 32.;
const HEIGHT: f32 = 5.5;
const BEVEL: f32 = 0.07;
const BOARD: f32 = 1.05;
const SMOOTH: usize = 2;

type Vec3 = [f32; 3];

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: Vec3, by: f32) -> Vec3 {
    a.map(|v| v * by)
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: Vec3) -> Vec3 {
    mul(a, 1. / dot(a, a).sqrt())
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn linear(color: u32) -> Vec3 {
    [16, 8, 0].map(|at| ((color >> at & 255) as f32 / 255.).powf(2.2))
}

fn hash(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ (z as u32).wrapping_mul(715_827_882);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xff_ffff) as f32 / 16_777_215.
}

fn noise(p: Vec3) -> f32 {
    let at = p.map(|v| v.floor() as i32);
    let t = p.map(|v| {
        let t = v - v.floor();
        t * t * (3. - 2. * t)
    });
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let edge = |y: i32, z: i32| {
        let row = |x: i32| hash(at[0] + x, at[1] + y, at[2] + z);
        mix(row(0), row(1), t[0])
    };
    let face = |z: i32| mix(edge(0, z), edge(1, z), t[1]);
    mix(face(0), face(1), t[2])
}

fn rough(p: Vec3) -> f32 {
    (0..3)
        .map(|i| noise(mul(p, 2f32.powi(i))) * 0.5f32.powi(i + 1))
        .sum::<f32>()
        / 0.875
}

fn nearest(line: &[f32], out: &mut [f32]) {
    let cross = |a: usize, b: usize| {
        let square = |i: usize| line[i] + (i * i) as f32;
        (square(a) - square(b)) / (2. * (a as f32 - b as f32))
    };
    let mut low: Vec<(usize, f32)> = vec![(0, f32::MIN)];
    for i in 1..line.len() {
        while low.len() > 1 && cross(i, low[low.len() - 1].0) <= low[low.len() - 1].1 {
            low.pop();
        }
        low.push((i, cross(i, low[low.len() - 1].0)));
    }
    let mut at = 0;
    for (i, out) in out.iter_mut().enumerate() {
        while low.get(at + 1).is_some_and(|next| next.1 < i as f32) {
            at += 1;
        }
        let from = low[at].0;
        *out = (i as f32 - from as f32).powi(2) + line[from];
    }
}

fn distances(solid: impl Fn(usize) -> bool) -> Vec<f32> {
    let far = (4 * SIDE * SIDE) as f32;
    let mut out: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| if solid(i) { 0. } else { far })
        .collect();
    let mut made = vec![0.; SIDE];
    for x in 0..SIDE {
        let column: Vec<f32> = (0..SIDE).map(|y| out[y * SIDE + x]).collect();
        nearest(&column, &mut made);
        (0..SIDE).for_each(|y| out[y * SIDE + x] = made[y]);
    }
    for row in out.chunks_mut(SIDE) {
        nearest(row, &mut made);
        row.copy_from_slice(&made);
    }
    out.into_iter().map(f32::sqrt).collect()
}

struct Plan(Vec<f32>);

impl Plan {
    fn new(shape: &[u8]) -> Self {
        let outside = distances(|i| shape[i] > 127);
        let inside = distances(|i| shape[i] <= 127);
        let mut plan: Vec<f32> = (0..SIDE * SIDE)
            .map(|i| (outside[i] - inside[i]) * SPAN / SIDE as f32 - 0.12)
            .collect();
        for _ in 0..SMOOTH {
            let had = plan.clone();
            for y in 1..SIDE - 1 {
                for x in 1..SIDE - 1 {
                    let row = |y: usize| had[y * SIDE + x - 1..][..3].iter().sum::<f32>();
                    plan[y * SIDE + x] = (row(y - 1) + row(y) + row(y + 1)) / 9.;
                }
            }
        }
        Self(plan)
    }

    fn across(&self, x: f32, z: f32) -> f32 {
        let at = |v: f32| ((v / SPAN + 0.5) * SIDE as f32 - 0.5).clamp(0., SIDE as f32 - 1.001);
        let (u, v) = (at(x), at(z));
        let (i, j) = (u as usize, v as usize);
        let (a, b) = (u - i as f32, v - j as f32);
        let row = |j: usize| {
            let from = j * SIDE + i;
            self.0[from] * (1. - a) + self.0[from + 1] * a
        };
        row(j) * (1. - b) + row(j + 1) * b
    }

    fn body(&self, p: Vec3) -> f32 {
        let (a, b) = (self.across(p[0], p[2]) + BEVEL, p[1] - HEIGHT + BEVEL);
        a.max(b).min(0.) + a.max(0.).hypot(b.max(0.)) - BEVEL
    }

    fn scene(&self, p: Vec3) -> f32 {
        self.body(p).min(p[1])
    }

    fn normal(&self, p: Vec3) -> Vec3 {
        unit([0, 1, 2].map(|i| {
            let mut by = [0.; 3];
            by[i] = 0.06;
            self.scene(add(p, by)) - self.scene(add(p, mul(by, -1.)))
        }))
    }

    fn shadow(&self, from: Vec3, sun: Vec3) -> f32 {
        let (mut light, mut t) = (1f32, 0.06);
        for _ in 0..48 {
            let p = add(from, mul(sun, t));
            if p[1] > HEIGHT {
                break;
            }
            let near = self.body(p);
            light = light.min(18. * near / t);
            if light < 0.01 {
                return 0.;
            }
            t += near.clamp(0.06, 1.5);
        }
        light
    }

    fn openness(&self, p: Vec3, normal: Vec3) -> f32 {
        let steps = [(0.3, 0.5), (0.9, 0.32), (2., 0.2), (3.6, 0.11)];
        let closed: f32 = steps
            .iter()
            .map(|(far, weight)| (far - self.scene(add(p, mul(normal, *far))).min(*far)) * weight)
            .sum();
        (1. - closed * 0.62).clamp(0.12, 1.)
    }
}

fn concrete(p: Vec3, normal: Vec3, built: bool) -> f32 {
    let mut shade = 1.
        + (rough(mul(p, 0.33)) - 0.5) * 0.3
        + (rough(mul(p, 3.1)) - 0.5) * 0.34
        + (noise(mul(p, 17.)) - 0.5) * 0.12;
    let pit = noise(add(mul(p, 4.3), [9., 4., 2.])) - 0.87;
    shade *= 1. - (pit.max(0.) * 9.).min(0.5);
    if !built || normal[1] > 0.5 {
        return shade;
    }
    let side = if normal[0].abs() > normal[2].abs() {
        p[2]
    } else {
        p[0]
    };
    let board = p[1] / BOARD;
    if !(0.05..0.97).contains(&board.fract()) {
        shade *= 0.72;
    }
    shade *= 0.9 + 0.2 * hash(board as i32, 7, 3);
    shade *= 0.93 + 0.14 * noise([p[1] * 9., side * 0.5, 1.]);
    let stain = noise([side * 1.7, 3., 0.]) * noise([side * 5., 8., 0.]);
    shade *= 1. - stain * 0.35 * p[1] / HEIGHT;
    let (u, v) = (
        (side / 2.6).rem_euclid(1.) * 2.6 - 1.3,
        (board / 2.).fract() * BOARD * 2. - BOARD,
    );
    if u.hypot(v) < 0.12 {
        shade * 0.3
    } else {
        shade
    }
}

fn draw(shape: &[u8], [body, ground]: [u32; 2], night: bool, size: [u32; 2]) -> Vec<u8> {
    let [wide, high] = size.map(|v| v as usize);
    let plan = Plan::new(shape);
    let (body, ground) = (linear(body), linear(ground));
    let body = match night {
        true => mul(body, 1. + 0.05 / dot(body, [0.21, 0.72, 0.07]).max(0.02)),
        false => body,
    };
    let (key, sky, ground) = match night {
        true => ([2.3, 2., 1.7], [0.16, 0.21, 0.34], mul(ground, 0.16)),
        false => ([2.55, 2.42, 2.2], [0.38, 0.45, 0.56], ground),
    };
    let (yaw, pitch) = (-0.56f32, 0.8f32);
    let view = [
        yaw.sin() * pitch.cos(),
        -pitch.sin(),
        -yaw.cos() * pitch.cos(),
    ];
    let right = unit(cross(view, [0., 1., 0.]));
    let up = cross(right, view);
    let sun = unit([-0.75, 0.62, 0.28]);

    let mut edge = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for i in (0..SIDE * SIDE).filter(|i| plan.0[*i] < 0.) {
        let at = |v: usize| (v as f32 / SIDE as f32 - 0.5) * SPAN;
        for y in [0., HEIGHT] {
            let p = [at(i % SIDE), y, at(i / SIDE)];
            let (u, v) = (dot(p, right), dot(p, up));
            edge = [
                edge[0].min(u),
                edge[1].max(u),
                edge[2].min(v),
                edge[3].max(v),
            ];
        }
    }
    if edge[0] > edge[1] {
        edge = [-8., 8., -8., 8.];
    }
    let zoom = ((edge[3] - edge[2]) / 0.8)
        .max((edge[1] - edge[0]) / (0.78 * wide as f32 / high as f32))
        .max(18.)
        / high as f32;
    let middle = add(
        mul(right, (edge[0] + edge[1]) / 2. + 0.5),
        mul(up, (edge[2] + edge[3]) / 2.),
    );

    let light = |x: f32, y: f32| -> Vec3 {
        let from = add(
            add(middle, mul(view, -60.)),
            add(
                mul(right, (x - wide as f32 / 2.) * zoom),
                mul(up, (high as f32 / 2. - y) * zoom),
            ),
        );
        let mut t = (from[1] - HEIGHT) / -view[1];
        let mut p = add(from, mul(view, t));
        for _ in 0..96 {
            let near = plan.scene(p);
            if near < 0.005 {
                break;
            }
            t += near;
            p = add(from, mul(view, t));
        }
        let normal = plan.normal(p);
        let built = p[1] > 0.03;
        let color = if built { body } else { ground };
        let facing = dot(normal, sun).max(0.);
        let lit = match facing > 0. {
            true => facing * plan.shadow(add(p, mul(normal, 0.04)), sun),
            false => 0.,
        };
        let open = plan.openness(p, normal);
        let above = (0.55 + 0.45 * normal[1]) * open;
        let below = 0.55 * (1. - normal[1]).max(0.) * open * (1. - p[1] / HEIGHT * 0.6);
        let shade = concrete(p, normal, built);
        [0, 1, 2].map(|i| color[i] * shade * (key[i] * lit + sky[i] * above + ground[i] * below))
    };

    let mut out = Vec::with_capacity(wide * high * 4);
    for i in 0..wide * high {
        let (x, y) = ((i % wide) as f32, (i / wide) as f32);
        let sum = [(0.13, 0.38), (0.38, 0.87), (0.62, 0.13), (0.87, 0.62)]
            .iter()
            .fold([0.; 3], |sum, (a, b)| add(sum, light(x + a, y + b)));
        let tone = |v: f32| {
            let v = v / 4. * 0.62;
            ((v * (1. + v * 0.12) / (1. + v * 0.35))
                .clamp(0., 1.)
                .powf(1. / 2.2)
                * 255.) as u8
        };
        out.extend([tone(sum[0]), tone(sum[1]), tone(sum[2]), 255]);
    }
    out
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    icon: String,
    paint: [u32; 2],
    night: bool,
    size: [u32; 2],
}

#[derive(Default)]
struct Casts {
    made: HashMap<Key, Option<Arc<RenderImage>>>,
    order: VecDeque<Key>,
}

impl Global for Casts {}

fn icon(name: &str) -> String {
    if let Some(icon) = plugins::drawing(name) {
        return icon.to_string();
    }
    let title = plugins::titled(name);
    let first = title.chars().find(|c| c.is_alphanumeric()).unwrap_or('?');
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24'>\
         <text x='12' y='21' text-anchor='middle' font-family='sans-serif' font-size='25' \
         font-weight='900'>{}</text></svg>",
        first.to_uppercase()
    )
}

impl Key {
    fn file(&self) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        (self, EDITION).hash(&mut hasher);
        let name = format!("{:016x}.jpg", hasher.finish());
        crate::data_dir().join("casts").join(name)
    }

    fn make(&self, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
        let file = self.file();
        let kept = std::fs::read(&file).ok();
        let mut image = match kept.and_then(|b| image::load_from_memory(&b).ok()) {
            Some(image) => image.into_rgba8(),
            None => {
                let image = self.cast(renderer)?;
                let mut out = Cursor::new(Vec::new());
                let encoder = JpegEncoder::new_with_quality(&mut out, 88);
                let flat = DynamicImage::from(image.clone()).into_rgb8();
                if flat.write_with_encoder(encoder).is_ok() {
                    let part = file.with_extension("part");
                    let _ = std::fs::create_dir_all(file.parent()?)
                        .and_then(|()| std::fs::write(&part, out.into_inner()))
                        .and_then(|()| std::fs::rename(&part, &file));
                }
                image
            }
        };
        image.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Some(Arc::new(RenderImage::new(vec![Frame::new(image)])))
    }

    fn cast(&self, renderer: &SvgRenderer) -> Option<RgbaImage> {
        let side = size(DevicePixels(ICON as i32), DevicePixels(ICON as i32));
        let svg = renderer.parse_svg(self.icon.as_bytes()).ok()?;
        let flat = renderer
            .render_parsed(&svg, SvgSize::ExactSize(side))
            .ok()?;
        let mut shape = vec![0; SIDE * SIDE];
        for (i, pixel) in flat.as_bytes(0)?.as_chunks::<4>().0.iter().enumerate() {
            let edge = (SIDE - ICON) / 2;
            shape[(i / ICON + edge) * SIDE + i % ICON + edge] = pixel[3];
        }
        let [wide, high] = self.size;
        RgbaImage::from_raw(wide, high, draw(&shape, self.paint, self.night, self.size))
    }
}

fn start(key: Key, cx: &mut App) {
    cx.default_global::<Casts>().made.insert(key.clone(), None);
    let renderer = cx.svg_renderer();
    cx.spawn(async move |cx| {
        let asked = key.clone();
        let work = cx
            .background_executor()
            .spawn(async move { asked.make(&renderer) });
        let Some(image) = work.await else { return };
        cx.update(|cx| {
            let casts = cx.default_global::<Casts>();
            casts.made.insert(key.clone(), Some(image));
            casts.order.push_back(key);
            let old = (casts.order.len() > KEPT).then(|| casts.order.pop_front());
            let old = old.flatten().and_then(|old| casts.made.remove(&old));
            if let Some(image) = old.flatten() {
                cx.drop_image(image, None);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn picture(name: &str, size: [u32; 2], cx: &App) -> impl IntoElement + use<> {
    let key = Key {
        icon: icon(name),
        paint: plugins::paint(name),
        night: cx.theme().mode.is_dark(),
        size,
    };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| paint(key, bounds, window, cx),
    )
    .size_full()
}

fn paint(key: Key, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    if !bounds.intersects(&window.content_mask().bounds) {
        return;
    }
    let corners = Corners::all(ink(cx).round);
    let ground = rgb(key.paint[1]).opacity(if key.night { 0.3 } else { 1. });
    window.paint_quad(fill(bounds, ground).corner_radii(corners));
    let made = cx.default_global::<Casts>().made.get(&key).cloned();
    let Some(image) = made else {
        start(key, cx);
        return;
    };
    let Some(image) = image else { return };
    let [wide, high] = key.size.map(|v| v as f32);
    let grow = (bounds.size.width / px(wide)).max(bounds.size.height / px(high));
    let whole = Bounds::centered_at(bounds.center(), size(px(wide * grow), px(high * grow)));
    let _ = window.paint_image(bounds, whole, corners, image, 0, false);
}

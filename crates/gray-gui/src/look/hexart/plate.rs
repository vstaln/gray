use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};

use image::ImageFormat;

use super::dye::redye;

const WIDE: usize = 960;
const HIGH: usize = 540;
const SMALLEST: f32 = 2.8;
const LINES: usize = 6;
const LESS: usize = 4;
const SHADES: usize = 4;

type Rgb = [f32; 3];
type Ramps = Vec<Vec<Rgb>>;
type Dyes = Vec<(&'static [u32], usize)>;
type Inks = fn(&[f32], f32, f32, &Ramps) -> Rgb;

struct Mark {
    file: &'static [u8],
    left: f32,
    top: f32,
}

struct Plate {
    tones: &'static [u8],
    ink: Inks,
    ramps: Dyes,
    mark: Option<Mark>,
}

struct Tones {
    layers: Vec<Vec<f32>>,
    wide: usize,
    high: usize,
    ink: Inks,
    ramps: Ramps,
}

struct Cells {
    size: f32,
    left: f32,
    top: f32,
    first: i32,
    rows: Vec<(i32, Vec<Rgb>)>,
}

const ORANGE: [u32; 6] = [0x000000, 0x7a1030, 0xe0400a, 0xff8a1e, 0xffc27a, 0xfff0dc];
const VIOLET: [u32; 6] = [0x000000, 0x2a0a78, 0x5a1ee0, 0x8b46ff, 0xc09cff, 0xf0e4ff];
const CYAN: [u32; 6] = [0x000000, 0x003c6e, 0x0090d0, 0x10e0ff, 0x98f6ff, 0xffffff];
const STEEL: [u32; 4] = [0x000000, 0x0e1a3a, 0x96c4f0, 0xffffff];
const RED: [u32; 6] = [0x000000, 0x3d0212, 0xa80a22, 0xff1c30, 0xff7a66, 0xffffff];
const TEAL: [u32; 6] = [0x000000, 0x002b3a, 0x007d92, 0x00e0f0, 0x9af8ff, 0xffffff];
const BLUE: [u32; 5] = [0x000000, 0x0a18c8, 0x0a3cff, 0x1f7cff, 0x4cb0ff];
const GOLD: [u32; 5] = [0x000000, 0xf28a00, 0xffb000, 0xffd200, 0xfff02a];
const MAGENTA: [u32; 5] = [0x000000, 0x360032, 0x8a0076, 0xe800b2, 0xff18c8];
const GREEN: [u32; 5] = [0x000000, 0x002e18, 0x007632, 0x00ce4a, 0x10ff60];

static STRIPED: LazyLock<bool> = LazyLock::new(|| {
    cfg!(target_os = "linux")
        && Command::new("fc-match")
            .args(["--format", "%{rgba}"])
            .output()
            .is_ok_and(|said| said.stdout.trim_ascii() == b"1")
});

fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|at| (hex >> at & 255) as f32 / 255.)
}

fn step(tone: f32, least: f32, steps: usize) -> usize {
    ((tone.clamp(0., 1.) * steps as f32 + least * 0.999) as usize).min(steps)
}

fn athena(tones: &[f32], least: f32, _: f32, ramps: &Ramps) -> Rgb {
    let [a, b, c] = [0, 1, 2].map(|i| ramps[i][step(tones[i], least, 5)]);
    [0, 1, 2].map(|i| 1. - (1. - a[i]) * (1. - b[i]) * (1. - c[i]))
}

fn glitch(tones: &[f32], least: f32, _: f32, ramps: &Ramps) -> Rgb {
    if tones[6] > least {
        let lit = [3, 4, 5].map(|layer| tones[layer] > least);
        return match (lit, ramps.get(1..3)) {
            ([true, true, true], _) | ([false, false, false], _) | (_, None) => {
                lit.map(|on| f32::from(u8::from(on)))
            }
            ([true, _, _], Some([warm, _])) => warm[0],
            (_, Some([_, cool])) => cool[0],
            _ => [0.; 3],
        };
    }
    [0, 1, 2].map(|i| ramps[0][step(tones[i], least, 3)][i])
}

fn horizon(tones: &[f32], least: f32, other: f32, ramps: &Ramps) -> Rgb {
    ramps[usize::from(tones[1] > other)][step(tones[0], least, 5)]
}

fn saturn(tones: &[f32], least: f32, other: f32, ramps: &Ramps) -> Rgb {
    if tones[3] > other {
        ramps[0][3]
    } else if tones[0] > 0.8 && tones[1] > 0.8 {
        [1.; 3]
    } else if tones[2] > other {
        ramps[1][step(tones[0], least, 4)]
    } else {
        ramps[0][step(tones[1], least, 4)]
    }
}

fn victory(tones: &[f32], least: f32, _: f32, ramps: &Ramps) -> Rgb {
    let [mut pink, mut green] = [0, 1].map(|layer| step(tones[layer], least, 4));
    if (1..4).contains(&pink.min(green)) {
        if pink >= green {
            green -= 1;
        } else {
            pink -= 1;
        }
    }
    let (a, b) = (ramps[0][pink], ramps[1][green]);
    [0, 1, 2].map(|i| (a[i] + b[i]).min(1.))
}

fn photo(tones: &[f32], least: f32, _: f32, _: &Ramps) -> Rgb {
    [0, 1, 2].map(|i| step(tones[i], least, SHADES) as f32 / SHADES as f32)
}

fn plate(name: &str) -> Option<Plate> {
    macro_rules! art {
        ($file:literal) => {
            include_bytes!(concat!("../../../assets/art/", $file, ".webp"))
        };
    }
    let (tones, ink, ramps, mark): (&[u8], Inks, Dyes, _) = match name {
        "athena" => (
            art!("athena"),
            athena,
            vec![(&ORANGE, 1), (&VIOLET, 0), (&CYAN, 2)],
            Some(Mark {
                file: art!("athena-mark"),
                left: 3540.,
                top: 1800.,
            }),
        ),
        "glitch" => (art!("glitch"), glitch, vec![(&STEEL, 0)], None),
        "horizon" => (art!("horizon"), horizon, vec![(&RED, 0), (&TEAL, 1)], None),
        "saturn" => (art!("saturn"), saturn, vec![(&BLUE, 0), (&GOLD, 1)], None),
        "victory" => (
            art!("victory"),
            victory,
            vec![(&MAGENTA, 0), (&GREEN, 1)],
            Some(Mark {
                file: art!("victory-mark"),
                left: 150.,
                top: 150.,
            }),
        ),
        _ => return None,
    };
    Some(Plate {
        tones,
        ink,
        ramps,
        mark,
    })
}

fn rank(mut q: i32, mut r: i32) -> (f32, f32) {
    let mut digits = [0.; 5];
    for digit in &mut digits {
        let c = (q - r).rem_euclid(3);
        *digit = c as f32;
        q -= c;
        let v = (r - q).div_euclid(3);
        (q, r) = (q + v, v);
    }
    let read = |order: [usize; 5]| {
        let mut weight = 1.;
        let mut total = 0.;
        for at in order {
            weight /= 3.;
            total += digits[at] * weight;
        }
        total + weight / 2.
    };
    (read([0, 1, 2, 3, 4]), read([1, 0, 3, 2, 4]))
}

fn soften(tone: &[u8], wide: usize, sigma: f32) -> Vec<f32> {
    let reach = (4. * sigma + 0.5) as usize;
    let mut kernel: Vec<f32> = (0..=2 * reach)
        .map(|i| (-0.5 * ((i as f32 - reach as f32) / sigma).powi(2)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let high = tone.len() / wide;
    let mut across = vec![0.; tone.len()];
    let mut line = vec![0.; wide + 2 * reach];
    for (from, to) in tone.chunks(wide).zip(across.chunks_mut(wide)) {
        for (i, v) in line.iter_mut().enumerate() {
            *v = f32::from(from[i.saturating_sub(reach).min(wide - 1)]) / 255.;
        }
        for (i, k) in kernel.iter().enumerate() {
            for (v, a) in to.iter_mut().zip(&line[i..]) {
                *v += a * k;
            }
        }
    }
    let mut out = vec![0.; tone.len()];
    for (y, to) in out.chunks_mut(wide).enumerate() {
        for (i, k) in kernel.iter().enumerate() {
            let from = (y + i).saturating_sub(reach).min(high - 1) * wide;
            for (v, a) in to.iter_mut().zip(&across[from..]) {
                *v += a * k;
            }
        }
    }
    out
}

fn sample(tone: &[f32], wide: usize, high: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0., (wide - 1) as f32);
    let y = y.clamp(0., (high - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (right, under) = ((left + 1).min(wide - 1), (top + 1).min(high - 1));
    let (fx, fy) = (x - left as f32, y - top as f32);
    let along = |y: usize| tone[y * wide + left] * (1. - fx) + tone[y * wide + right] * fx;
    along(top) * (1. - fy) + along(under) * fy
}

impl Cells {
    fn row(&self, tones: &Tones, scale: f32, wide: usize, row: i32) -> (i32, Vec<Rgb>) {
        let lean = row as f32 / 2.;
        let from = ((self.left - 1.) / self.size - lean).floor() as i32 - 1;
        let to = ((self.left + wide as f32 + 1.) / self.size - lean).ceil() as i32 + 1;
        let y = self.pitch() * row as f32 / scale - 0.5;
        let mut here = vec![0.; tones.layers.len()];
        let inks = (from..=to)
            .map(|q| {
                let x = self.size * (q as f32 + lean) / scale - 0.5;
                for (tone, layer) in here.iter_mut().zip(&tones.layers) {
                    *tone = sample(layer, tones.wide, tones.high, x, y);
                }
                let (least, other) = rank(q, row);
                (tones.ink)(&here, least, other, &tones.ramps)
            })
            .collect();
        (from, inks)
    }

    fn pitch(&self) -> f32 {
        self.size * 3f32.sqrt() / 2.
    }

    fn line(&self, y: f32, striped: bool, jumps: &mut [Rgb]) {
        let row = (y / self.pitch()).floor();
        let edge = self.size / 3f32.sqrt();
        let half = ((edge - (y - row * self.pitch())) * 3f32.sqrt()).clamp(0., self.size / 2.);
        let at = row as i32 - self.first;
        let Some([(from, upper), (next, lower)]) = self.rows.get(at as usize..at as usize + 2)
        else {
            return;
        };
        let mut before = [0.; 3];
        for (i, ink) in upper.iter().enumerate() {
            let q = from + i as i32;
            let left = self.size * (q as f32 + row / 2.) - half - self.left;
            if half > 0. {
                turn(jumps, left, &before, ink, striped);
                before = *ink;
            }
            if half * 2. < self.size
                && let Some(ink) = usize::try_from(q - next).ok().and_then(|i| lower.get(i))
            {
                turn(jumps, left + 2. * half, &before, ink, striped);
                before = *ink;
            }
        }
    }
}

fn turn(jumps: &mut [Rgb], x: f32, before: &Rgb, after: &Rgb, striped: bool) {
    let most = (jumps.len() - 2) as f32;
    for channel in 0..3 {
        let jump = (after[channel] - before[channel]) / LINES as f32;
        if jump == 0. {
            continue;
        }
        let shift = if striped {
            (channel as f32 - 1.) / 3.
        } else {
            0.
        };
        let x = (x - shift).clamp(0., most);
        let pixel = x as usize;
        let past = x - pixel as f32;
        jumps[pixel][channel] += jump * (1. - past);
        jumps[pixel + 1][channel] += jump * past;
    }
}

fn open(file: &[u8]) -> Option<(usize, Vec<u8>)> {
    let image = image::load_from_memory_with_format(file, ImageFormat::WebP).ok()?;
    let image = image.into_rgb8();
    let wide = image.width() as usize;
    Some((wide, image.into_raw().chunks(3).map(|p| p[0]).collect()))
}

fn stamp(mark: &Mark, scale: f32, left: f32, top: f32, wide: usize, out: &mut [u8]) -> Option<()> {
    let (across, alpha) = open(mark.file)?;
    let down = alpha.len() / across;
    let spans = |start: f32, long: usize, most: usize| {
        let end = (start + long as f32 * scale).ceil().clamp(0., most as f32) as usize;
        (start.floor().max(0.) as usize..end).map(move |at| {
            let from = ((at as f32 - start) / scale).clamp(0., long as f32);
            let to = ((at as f32 + 1. - start) / scale).clamp(0., long as f32);
            (at, from, to)
        })
    };
    let high = out.len() / 4 / wide;
    for (y, top, bottom) in spans(mark.top * scale - top, down, high) {
        for (x, left, right) in spans(mark.left * scale - left, across, wide) {
            let mut cover = 0.;
            for v in top as usize..(bottom.ceil() as usize).min(down) {
                let tall = bottom.min(v as f32 + 1.) - top.max(v as f32);
                for u in left as usize..(right.ceil() as usize).min(across) {
                    let broad = right.min(u as f32 + 1.) - left.max(u as f32);
                    cover += f32::from(alpha[v * across + u]) * broad * tall;
                }
            }
            let cover = (cover * scale * scale / 255.).min(1.);
            for channel in &mut out[(y * wide + x) * 4..][..3] {
                *channel =
                    (f32::from(*channel) + (255. - f32::from(*channel)) * cover).round() as u8;
            }
        }
    }
    Some(())
}

fn smooth(raw: &[u8], wide: usize, high: usize, sigma: f32) -> Option<Vec<Vec<f32>>> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = raw
            .chunks(wide * high)
            .map(|tone| scope.spawn(move || soften(tone, wide, sigma)))
            .collect();
        jobs.into_iter().map(|job| job.join().ok()).collect()
    })
}

pub fn tints(name: &str, colors: Option<[u32; 3]>) -> Option<(u32, u32)> {
    let (main, second) = match name {
        "athena" => (0x5b2fd0, 0xff9142),
        "saturn" => (0x2348e0, 0xffa51f),
        "glitch" => (0x3a4a78, 0xdfe8ff),
        "horizon" => (0x0f7a86, 0xff3b45),
        "victory" => (0xb52bb0, 0x35e07a),
        _ => return None,
    };
    let Some([to, other, _]) = colors else {
        return Some((main, second));
    };
    Some((redye(&[0x5b2fd0], to)[0], redye(&[0xff9142], other)[0]))
}

type Shrunk = Mutex<HashMap<&'static str, Arc<Vec<u8>>>>;
static SHRUNK: LazyLock<Shrunk> = LazyLock::new(Mutex::default);

fn shrunk(name: &'static str, plate: &Plate) -> Option<Arc<Vec<u8>>> {
    if let Some(kept) = SHRUNK.lock().ok()?.get(name) {
        return Some(kept.clone());
    }
    let (_, raw) = open(plate.tones)?;
    let mut out = Vec::with_capacity(raw.len() / (LESS * LESS));
    for tone in raw.chunks(WIDE * HIGH) {
        for y in (0..HIGH).step_by(LESS) {
            for x in (0..WIDE).step_by(LESS) {
                let block = (y..y + LESS).flat_map(|y| &tone[y * WIDE + x..][..LESS]);
                let sum: usize = block.map(|v| usize::from(*v)).sum();
                out.push((sum / (LESS * LESS)) as u8);
            }
        }
    }
    let out = Arc::new(out);
    SHRUNK.lock().ok()?.insert(name, out.clone());
    Some(out)
}

pub fn draw(name: &'static str, colors: Option<[u32; 3]>, wide: u32, high: u32) -> Option<Vec<u8>> {
    let plate = plate(name)?;
    let cover = (wide as f32 / 1920.).max(high as f32 / 1080.);
    let scale = cover * 2.;
    let size = (4. * cover).max(SMALLEST);
    let left = ((1920. * cover - wide as f32) / 2.).round();
    let top = ((1080. * cover - high as f32) / 2.).round();
    let paint = |ramp: &[u32]| ramp.iter().map(|c| rgb(*c)).collect::<Vec<_>>();
    let small = size / scale > LESS as f32 * 2.;
    let less = if small { LESS } else { 1 };
    let raw = match small {
        true => shrunk(name, &plate)?,
        false => Arc::new(open(plate.tones)?.1),
    };
    let (across, down) = (WIDE / less, HIGH / less);
    let grain = scale * less as f32;
    let mut ramps: Ramps = plate
        .ramps
        .iter()
        .map(|(ramp, to)| match colors {
            Some(colors) => paint(&redye(ramp, colors[*to])),
            None => paint(ramp),
        })
        .collect();
    if let (Some([_, warm, cool]), "glitch") = (colors, name) {
        ramps.push(paint(&redye(&[0xff4a3d], warm)));
        ramps.push(paint(&redye(&[0x2f6bff], cool)));
    }
    let tones = Tones {
        layers: smooth(&raw, across, down, size / grain * 0.28)?,
        wide: across,
        high: down,
        ink: plate.ink,
        ramps,
    };
    let mut out = hexes(&tones, size, grain, (left, top), (wide, high));
    if let Some(mark) = &plate.mark {
        stamp(mark, scale / 4., left, top, wide as usize, &mut out);
    }
    Some(out)
}

pub fn grid(wide: u32, high: u32) -> (f32, u32, u32) {
    let size = (4. * (wide as f32 / 1920.).max(high as f32 / 1080.)).max(SMALLEST);
    let across = |long: u32| ((long as f32 * 2. / size).round() as u32).max(2);
    (size, across(wide), across(high))
}

pub fn dither(raw: &[u8], wide: u32, high: u32) -> Option<Vec<u8>> {
    let (size, across, down) = grid(wide, high);
    let tones = Tones {
        layers: smooth(raw, across as usize, down as usize, 0.56)?,
        wide: across as usize,
        high: down as usize,
        ink: photo,
        ramps: Vec::new(),
    };
    Some(hexes(&tones, size, size / 2., (0., 0.), (wide, high)))
}

fn hexes(
    tones: &Tones,
    size: f32,
    scale: f32,
    (left, top): (f32, f32),
    (wide, high): (u32, u32),
) -> Vec<u8> {
    let striped = *STRIPED;
    let (w, h) = (wide as usize, high as usize);
    let mut cells = Cells {
        size,
        left,
        top,
        first: 0,
        rows: Vec::new(),
    };
    cells.first = (top / cells.pitch()).floor() as i32 - 1;
    let last = ((top + high as f32) / cells.pitch()).ceil() as i32 + 1;
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let rows: Vec<i32> = (cells.first..=last).collect();
    cells.rows = std::thread::scope(|scope| {
        let cells = &cells;
        let jobs: Vec<_> = rows
            .chunks(rows.len().div_ceil(workers))
            .map(|part| {
                scope.spawn(move || {
                    let rows = part.iter().map(|row| cells.row(tones, scale, w, *row));
                    rows.collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter()
            .flat_map(|job| job.join().unwrap_or_default())
            .collect()
    });
    let mut out = vec![255; w * h * 4];
    let band = h.div_ceil(workers);
    std::thread::scope(|scope| {
        for (part, out) in out.chunks_mut(band * w * 4).enumerate() {
            let cells = &cells;
            scope.spawn(move || {
                let mut jumps = vec![[0.; 3]; w + 2];
                for (y, out) in out.chunks_mut(w * 4).enumerate() {
                    jumps.fill([0.; 3]);
                    for line in 0..LINES {
                        let down = (line as f32 + 0.5) / LINES as f32;
                        let y = cells.top + (part * band + y) as f32 + down;
                        cells.line(y, striped, &mut jumps);
                    }
                    let mut sum = [0.; 3];
                    for (pixel, jump) in out.chunks_mut(4).zip(&jumps) {
                        sum = [0, 1, 2].map(|i| sum[i] + jump[i]);
                        let light = [2, 1, 0].map(|i: usize| (sum[i] * 255. + 0.5) as u8);
                        pixel[..3].copy_from_slice(&light);
                    }
                }
            });
        }
    });
    out
}

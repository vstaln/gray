use crate::look::recipe::{Recipe, fit, polar};
use crate::look::theme::{Seed, lab};
use crate::look::wallpaper::Wallpaper;

const BINS: usize = 36;
const APART: usize = 4;

struct Peak {
    hue: f32,
    chroma: f32,
}

fn peaks(colors: &[u32]) -> Vec<Peak> {
    let mut bins = [[0f32; 2]; BINS];
    for color in colors {
        let [l, c, h] = polar(*color);
        if c < 0.03 || !(0.15..0.97).contains(&l) {
            continue;
        }
        let at = (h.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * BINS as f32)
            as usize
            % BINS;
        bins[at][0] += c;
        bins[at][1] += c * c;
    }
    let mut out = Vec::new();
    let near = |i: usize, by: isize| (i as isize + by).rem_euclid(BINS as isize) as usize;
    let mut weights: Vec<f32> = (0..BINS)
        .map(|i| bins[i][0] + 0.5 * (bins[near(i, -1)][0] + bins[near(i, 1)][0]))
        .collect();
    let least = colors.len() as f32 * 0.0006;
    while out.len() < 5 {
        let Some(best) = (0..BINS).max_by(|a, b| weights[*a].total_cmp(&weights[*b])) else {
            break;
        };
        if weights[best] <= least {
            break;
        }
        let around = [-1, 0, 1].map(|by| bins[near(best, by)]);
        let (weight, square) = around
            .iter()
            .fold((0., 0.), |(w, s), bin| (w + bin[0], s + bin[1]));
        let lean = (around[2][0] - around[0][0]) / weight.max(f32::EPSILON);
        out.push(Peak {
            hue: (best as f32 + 0.5 + lean * 0.5) / BINS as f32 * std::f32::consts::TAU,
            chroma: square / weight.max(f32::EPSILON),
        });
        for by in -(APART as isize)..=APART as isize {
            weights[near(best, by)] = 0.;
        }
    }
    out
}

fn ground(colors: &[u32], dark: bool) -> [f32; 2] {
    let mut all: Vec<[f32; 3]> = colors.iter().map(|c| lab(*c)).collect();
    all.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let half = all.len().div_ceil(2);
    let part = match dark {
        true => &all[..half],
        false => &all[all.len() - half..],
    };
    let count = part.len().max(1) as f32;
    let [a, b] = [1, 2].map(|i| part.iter().map(|c| c[i]).sum::<f32>() / count);
    [a.hypot(b), b.atan2(a)]
}

pub fn recipe(name: &str, colors: &[u32], dark: bool, wallpaper: &Wallpaper) -> Recipe {
    let found = peaks(colors);
    let [chroma, tint] = ground(colors, dark);
    let vivid = found.first().map_or(0., |p| p.chroma);
    let lively = (vivid / 0.1).clamp(0.25, 1.);
    let main = found.first().map_or(tint, |p| p.hue);
    let hue = |i: usize| {
        found
            .get(i)
            .map_or(main + [0., 0.8, -0.9, 1.9, -2.1][i], |p| p.hue)
    };
    let (word, bright) = if dark { (0.79, 0.76) } else { (0.5, 0.52) };
    let code = |i: usize| fit(word, 0.115 * lively, hue(i));
    let state = |degrees: f32| fit(word, 0.14, degrees.to_radians());
    let seed = Seed {
        page: match dark {
            true => fit(0.19, chroma.clamp(0.004, 0.024), tint),
            false => fit(0.972, chroma.clamp(0.003, 0.012), tint),
        },
        text: match dark {
            true => fit(0.93, chroma.clamp(0.004, 0.014), tint),
            false => fit(0.26, chroma.clamp(0.004, 0.02), tint),
        },
        accent: match found.is_empty() {
            true => fit(bright, 0.01, tint),
            false => fit(bright, (vivid * 1.25).clamp(0.08, 0.17), main),
        },
        del: state(25.),
        add: state(150.),
        warn: state(80.),
        key: code(1),
        str: code(2),
        func: code(0),
        kind: code(3),
        num: code(4),
    };
    let mut out = Recipe::new(name.into(), dark, seed);
    out.wallpaper = Some(wallpaper.clone());
    out
}

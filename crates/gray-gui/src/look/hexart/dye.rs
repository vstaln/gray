use std::collections::HashMap;

use image::RgbaImage;

use crate::look::recipe::{fit, polar};

const FULL: f32 = 0.13;
const BRIGHTEST: f32 = 0.66;

pub fn redye(ramp: &[u32], to: u32) -> Vec<u32> {
    let strongest = ramp
        .iter()
        .map(|c| polar(*c))
        .max_by(|a, b| a[1].total_cmp(&b[1]));
    let from = strongest.map_or(0., |s| s[2]);
    let [_, chroma, hue] = polar(to);
    let much = (chroma / FULL).min(1.);
    ramp.iter()
        .map(|color| {
            let [l, c, h] = polar(*color);
            if c < 0.004 {
                return *color;
            }
            let lean = (h - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            fit(l, c * much, hue + lean * 0.5)
        })
        .collect()
}

pub fn on_paper(image: &mut RgbaImage) {
    let mut known: HashMap<[u8; 4], [u8; 4]> = HashMap::new();
    for pixel in image.pixels_mut() {
        pixel.0 = *known.entry(pixel.0).or_insert_with_key(|p| {
            let most = p[0].max(p[1]).max(p[2]);
            if most == 0 {
                return [0; 4];
            }
            let full = |c: u8| u32::from(c) * 255 / u32::from(most);
            let [l, c, h] = polar(full(p[2]) << 16 | full(p[1]) << 8 | full(p[0]));
            let [_, r, g, b] = fit(l.min(BRIGHTEST), c, h).to_be_bytes();
            [b, g, r, most]
        });
    }
}

use crate::recipe::{fit, polar};

const FULL: f32 = 0.13;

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

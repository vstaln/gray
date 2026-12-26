use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::app::Gray;
use crate::dither::hexagon;
use crate::theme::ink;

const LASTS: Duration = Duration::from_millis(620);
const REACH: f32 = 22.;

#[derive(Clone, Copy)]
pub struct Ripple {
    page: Hsla,
    from: Point<Pixels>,
    begun: Instant,
}

impl Ripple {
    pub fn over(page: Hsla, window: &Window, cx: &App) -> Option<Self> {
        let ink = ink(cx);
        (ink.moves && ink.page != page).then(|| Self {
            page,
            from: window.mouse_position(),
            begun: Instant::now(),
        })
    }
}

impl Gray {
    pub fn spreading(&mut self, window: &Window) -> Option<impl IntoElement + use<>> {
        let ripple = self.ripple?;
        let passed = ripple.begun.elapsed().as_secs_f32() / LASTS.as_secs_f32();
        if passed >= 1. {
            self.ripple = None;
            return None;
        }
        window.request_animation_frame();
        let cover = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let across = REACH * 3f32.sqrt();
                let down = REACH * 1.5;
                let (wide, high) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let (x, y) = (f32::from(ripple.from.x), f32::from(ripple.from.y));
                let far = x.max(wide - x).hypot(y.max(high - y)).max(1.);
                let eased = 1. - (1. - passed).powi(2);
                for row in 0..=(high / down) as usize + 1 {
                    for column in 0..=(wide / across) as usize + 1 {
                        let left = (column as f32 + (row % 2) as f32 * 0.5) * across;
                        let top = row as f32 * down;
                        let away = (left - x).hypot(top - y) / far;
                        let opened = ((eased * 1.45 - away) / 0.45).clamp(0., 1.);
                        if opened == 1. {
                            continue;
                        }
                        let center = bounds.origin + point(px(left), px(top));
                        if let Some(path) = hexagon(center, REACH * 1.18 * (1. - opened)) {
                            window.paint_path(path, ripple.page);
                        }
                    }
                }
            },
        );
        Some(cover.absolute().inset_0())
    }
}

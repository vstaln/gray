use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;

use crate::app::Gray;
use crate::basics;
use crate::dither::BAYER;
use crate::theme::{Ink, px};

const LASTS: Duration = Duration::from_millis(1700);
const CELL: f32 = 3.;
const SPREAD: f32 = 0.42;
const FADE: f32 = 0.8;

#[derive(Clone, Copy, PartialEq)]
pub enum Intro {
    Ready,
    Playing,
    Over,
}

struct Mark {
    wide: usize,
    high: usize,
    lit: Vec<f32>,
}

static MARK: LazyLock<Option<Mark>> = LazyLock::new(|| {
    let bytes = include_bytes!("../assets/icons/intro.png");
    let image = image::load_from_memory(bytes).ok()?.to_luma8();
    Some(Mark {
        wide: image.width() as usize,
        high: image.height() as usize,
        lit: image.pixels().map(|p| f32::from(p.0[0]) / 255.).collect(),
    })
});

impl Intro {
    pub fn load() -> Self {
        match basics::on("intro", true) {
            true => Self::Ready,
            false => Self::Over,
        }
    }
}

fn ease(along: f32) -> f32 {
    1. - (1. - along.clamp(0., 1.)).powi(3)
}

fn mark(at: f32, plain: Hsla, bright: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let Some(mark) = MARK.as_ref() else { return };
            let (wide, high) = (mark.wide as f32, mark.high as f32);
            let corner = bounds.center() - point(px(wide * CELL / 2.), px(high * CELL / 2.));
            for y in 0..mark.high {
                for x in 0..mark.wide {
                    let much = mark.lit[y * mark.wide + x];
                    if much < 0.35 {
                        continue;
                    }
                    let (dx, dy) = (x as f32 / wide - 0.5, y as f32 / high - 0.5);
                    let far = (dx * dx + dy * dy).sqrt() / 0.71;
                    let late = f32::from(BAYER[y % 8][x % 8]) / 64.;
                    let since = at - far * SPREAD - late * 0.16;
                    if since <= 0. {
                        continue;
                    }
                    let grown = ease(since / 0.12);
                    let glow = (1. - (since - 0.1).abs() / 0.14).max(0.);
                    let side = CELL * grown;
                    let inset = (CELL - side) / 2.;
                    let origin =
                        corner + point(px(x as f32 * CELL + inset), px(y as f32 * CELL + inset));
                    let settled = ease((at - 0.5) / 0.2);
                    let color = plain.blend(bright.opacity(glow.max(settled)));
                    let area = Bounds::new(origin, size(px(side), px(side)));
                    window.paint_quad(fill(area, color.opacity(much)));
                }
            }
        },
    )
    .size_full()
}

impl Gray {
    pub fn end_intro(&mut self, cx: &mut Context<Self>) {
        if self.intro != Intro::Over {
            self.intro = Intro::Over;
            cx.notify();
        }
    }

    pub fn intro_view(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.intro == Intro::Over {
            return None;
        }
        if self.intro == Intro::Ready {
            self.intro = Intro::Playing;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LASTS).await;
                let _ = this.update(cx, |this, cx| this.end_intro(cx));
            })
            .detach();
        }
        let (plain, bright) = (ink.mute, ink.text);
        let cover = div()
            .id("intro")
            .absolute()
            .inset_0()
            .occlude()
            .bg(ink.side)
            .on_click(cx.listener(|this, _, _, cx| this.end_intro(cx)))
            .with_animation("intro", Animation::new(LASTS), move |s, at| {
                let gone = ((at - FADE) / (1. - FADE)).clamp(0., 1.);
                s.opacity(1. - gone).child(mark(at, plain, bright))
            });
        Some(cover.into_any_element())
    }
}

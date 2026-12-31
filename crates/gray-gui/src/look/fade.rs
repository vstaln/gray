use gpui_kit::*;

use crate::app::Gray;
use crate::look::hexart;
use crate::look::theme::{ink, px};
use crate::look::wallpaper::Source;

const HEIGHT: f32 = 32.;
const STEPS: usize = 16;

#[derive(Clone, Copy)]
pub struct Behind(pub Bounds<Pixels>);

impl Global for Behind {}

fn layer(area: Bounds<Pixels>, page: Hsla, art: Option<(Source, f32)>, share: f32) -> AnyElement {
    let drawn = art.as_ref().map_or(0., |(_, opacity)| share * opacity);
    let veil = match &art {
        Some((_, opacity)) if drawn < 1. => share * (1. - opacity) / (1. - drawn),
        _ => share,
    };
    div()
        .relative()
        .w(area.size.width)
        .h(area.size.height)
        .child(div().absolute().inset_0().bg(page.opacity(veil)))
        .children(art.map(|(source, _)| {
            let picture = match source {
                Source::Drawing(path) => img(path)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                source => hexart::picture(0, source).into_any_element(),
            };
            div().absolute().inset_0().opacity(drawn).child(picture)
        }))
        .into_any_element()
}

impl Gray {
    pub fn fade_out(&self, cx: &mut Context<Self>) -> Div {
        let page = ink(cx).page;
        let art = self.faint_art(cx);
        let strips = canvas(
            move |bounds, window, cx| {
                let area = cx.try_global::<Behind>().map_or(bounds, |behind| behind.0);
                let each = bounds.size.height / STEPS as f32;
                let scale = window.scale_factor();
                let edge = |step: usize| {
                    let at = f32::from(bounds.origin.y + each * step as f32) * scale;
                    let past = if step == STEPS { 2. } else { 0. };
                    gpui_kit::px((at.round() + past + 0.02) / scale)
                };
                let strip = |step: usize| {
                    let (top, end) = (edge(step), edge(step + 1));
                    ContentMask {
                        bounds: Bounds::new(
                            point(bounds.origin.x, top),
                            size(bounds.size.width, end - top - gpui_kit::px(0.05 / scale)),
                        ),
                    }
                };
                let step = |step: usize| {
                    let along = (step + 1) as f32 / STEPS as f32;
                    let share = along * along * (3. - 2. * along);
                    let mask = strip(step);
                    let mut layer = layer(area, page, art.clone(), share);
                    window.with_content_mask(Some(mask), |window| {
                        layer.layout_as_root(area.size.into(), window, cx);
                        layer.prepaint_at(area.origin, window, cx);
                    });
                    (mask, layer)
                };
                (0..STEPS).map(step).collect::<Vec<_>>()
            },
            |_, strips, window, cx| {
                for (mask, mut layer) in strips {
                    window.with_content_mask(Some(mask), |window| layer.paint(window, cx));
                }
            },
        );
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right(px(12.))
            .h(px(HEIGHT))
            .child(strips.size_full())
    }
}

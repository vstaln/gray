use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::theme::px;

pub const QUICK: Duration = Duration::from_millis(140);
pub const SOFT: Duration = Duration::from_millis(220);

fn arriving(lasts: Duration) -> Animation {
    Animation::new(lasts).with_easing(ease_out_quint())
}

pub fn risen(
    id: impl Into<ElementId>,
    panel: impl IntoElement + Styled + 'static,
    moves: bool,
) -> impl IntoElement {
    panel.with_animation(id, arriving(SOFT), move |s, along| match moves {
        true => s.opacity(along).top(px(8. * (1. - along))),
        false => s,
    })
}

pub fn slid(
    id: impl Into<ElementId>,
    panel: impl IntoElement + Styled + 'static,
    from: f32,
    moves: bool,
) -> impl IntoElement {
    panel.with_animation(id, arriving(SOFT), move |s, along| match moves {
        true => s.opacity(along).left(px(from * (1. - along))),
        false => s,
    })
}

pub fn eased(since: Option<Instant>, lasts: Duration, moves: bool) -> Option<f32> {
    let passed = since.filter(|_| moves)?.elapsed();
    (passed < lasts).then(|| ease_out_quint()(passed.as_secs_f32() / lasts.as_secs_f32()))
}

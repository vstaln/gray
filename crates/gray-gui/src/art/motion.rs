use std::collections::HashSet;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::look::theme::px;

pub const QUICK: Duration = Duration::from_millis(140);
pub const SOFT: Duration = Duration::from_millis(220);
const POP: Duration = Duration::from_millis(340);
const SPRING: f32 = 1.5;
const BEAT: Duration = Duration::from_nanos(1_000_000_000 / 15);
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
static STILL: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Beats(HashSet<EntityId>);

impl Global for Beats {}

pub fn phase(turn: Duration) -> f32 {
    if STILL.load(Ordering::Relaxed) {
        return 0.;
    }
    let along = BEGAN.elapsed().as_nanos() % turn.as_nanos();
    along as f32 / turn.as_nanos() as f32
}

pub fn until_next(gap: Duration) -> Duration {
    let gap = gap.as_nanos().max(1) as u64;
    Duration::from_nanos(gap - BEGAN.elapsed().as_nanos() as u64 % gap)
}

pub fn beating() -> impl IntoElement {
    canvas(|_, window, cx| beat(window, cx), |_, _, _, _| {})
        .absolute()
        .size_0()
}

fn beat(window: &mut Window, cx: &mut App) {
    let still = cx.reduce_motion();
    STILL.store(still, Ordering::Relaxed);
    let view = window.current_view();
    if still || !window.is_window_active() || !cx.default_global::<Beats>().0.insert(view) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(until_next(BEAT)).await;
        cx.update(|cx| {
            cx.default_global::<Beats>().0.remove(&view);
            cx.notify(view);
        });
    })
    .detach();
}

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

pub fn popped(
    id: impl Into<ElementId>,
    panel: impl IntoElement + Styled + 'static,
    from: f32,
    right: bool,
    moves: bool,
) -> impl IntoElement {
    panel.with_animation(id, Animation::new(POP), move |s, along| {
        if !moves {
            return s;
        }
        let back = along - 1.;
        let landed = 1. + (SPRING + 1.) * back.powi(3) + SPRING * back.powi(2);
        let away = px(from * (1. - landed));
        let s = s.opacity((along * 4.).min(1.));
        if right { s.left(away) } else { s.right(away) }
    })
}

pub fn eased(since: Option<Instant>, lasts: Duration, moves: bool) -> Option<f32> {
    let passed = since.filter(|_| moves)?.elapsed();
    (passed < lasts).then(|| ease_out_quint()(passed.as_secs_f32() / lasts.as_secs_f32()))
}

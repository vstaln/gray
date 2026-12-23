mod plate;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;

const SETTLE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, PartialEq)]
struct Want {
    name: &'static str,
    wide: u32,
    high: u32,
}

#[derive(Default)]
struct Shelf {
    want: Option<Want>,
    shown: Option<(Want, Arc<RenderImage>)>,
    work: Option<Task<()>>,
}

#[derive(Default)]
struct Shelves(HashMap<usize, Shelf>);

impl Global for Shelves {}

pub fn picture(slot: usize, name: &'static str) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| paint(slot, name, bounds, window, cx),
    )
    .size_full()
}

fn paint(
    slot: usize,
    name: &'static str,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let scale = window.scale_factor();
    let snap = |v: Pixels| (f32::from(v) * scale).round();
    let (left, top) = (snap(bounds.left()), snap(bounds.top()));
    let (wide, high) = (snap(bounds.right()) - left, snap(bounds.bottom()) - top);
    if wide < 1. || high < 1. {
        return;
    }
    let want = Want {
        name,
        wide: wide as u32,
        high: high as u32,
    };
    ask(slot, want, window, cx);
    let shelves = cx.global::<Shelves>();
    let own = shelves.0.get(&slot).and_then(|shelf| shelf.shown.as_ref());
    let Some((had, image)) = own.or_else(|| {
        let mut shown = shelves.0.values().filter_map(|shelf| shelf.shown.as_ref());
        shown.find(|(had, _)| had.name == name)
    }) else {
        return;
    };
    let place = |left: f32, top: f32, wide: f32, high: f32| {
        Bounds::new(
            point(px(left / scale), px(top / scale)),
            size(px(wide / scale), px(high / scale)),
        )
    };
    let area = place(left, top, wide, high);
    let whole = if (had.wide, had.high) == (want.wide, want.high) {
        area
    } else {
        let grow = (wide / had.wide as f32).max(high / had.high as f32);
        let (w, h) = (had.wide as f32 * grow, had.high as f32 * grow);
        place(left - (w - wide) / 2., top - (h - high) / 2., w, h)
    };
    let image = image.clone();
    let _ = window.paint_image(area, whole, Corners::default(), image, 0, false);
}

fn ask(slot: usize, want: Want, window: &mut Window, cx: &mut App) {
    let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
    if shelf.want == Some(want) {
        return;
    }
    shelf.want = Some(want);
    shelf.work = None;
    let had = shelf.shown.as_ref().map(|(had, _)| *had);
    if had == Some(want) {
        return;
    }
    let resized = had.is_some_and(|had| had.name == want.name);
    let work = window.spawn(cx, async move |cx| {
        if resized {
            cx.background_executor().timer(SETTLE).await;
        }
        let drawn = cx
            .background_spawn(async move { plate::draw(want.name, want.wide, want.high) })
            .await;
        let Some(frame) = drawn else {
            return;
        };
        let image = Arc::new(RenderImage::new(vec![frame]));
        let _ = cx.update(|window, cx| {
            let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
            let old = shelf.shown.replace((want, image));
            if let Some((_, old)) = old {
                cx.drop_image(old, Some(window));
            }
            window.refresh();
        });
    });
    let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
    shelf.work = Some(work);
}

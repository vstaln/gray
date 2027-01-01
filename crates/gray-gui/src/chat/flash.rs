use std::time::Duration;

use gpui_kit::component::input::Copy;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;

use crate::app::Gray;
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::look::theme::{ink, px};

const SHOWN: Duration = Duration::from_millis(1500);
const CHECKS: [u64; 3] = [40, 120, 300];

#[derive(Default)]
struct Flash {
    text: Option<SharedString>,
    gone: Option<Task<()>>,
}

struct Shown(Entity<Flash>);

impl Global for Shown {}

impl Render for Flash {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        div()
            .absolute()
            .top(px(92.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .children(self.text.clone().map(|text| {
                let toast = h_flex()
                    .gap(px(6.))
                    .px(px(10.))
                    .h(ink.size(28.))
                    .rounded(ink.round)
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.frame)
                    .text_size(ink.size(13.))
                    .text_color(ink.text)
                    .child(Icon::new(GIcon::Check).size(px(14.)))
                    .child(text);
                motion::risen("flash-in", toast, ink.moves)
            }))
    }
}

pub fn view(cx: &mut App) -> AnyView {
    if !cx.has_global::<Shown>() {
        let flash = cx.new(|_| Flash::default());
        cx.set_global(Shown(flash));
    }
    cx.global::<Shown>().0.clone().into()
}

pub fn show(text: impl Into<SharedString>, cx: &mut App) {
    let Some(Shown(flash)) = cx.try_global::<Shown>() else {
        return;
    };
    let text = text.into();
    flash.clone().update(cx, |flash, cx| {
        flash.text = Some(text);
        flash.gone = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN).await;
            let _ = this.update(cx, |flash, cx| {
                flash.text = None;
                cx.notify();
            });
        }));
        cx.notify();
    });
}

fn held(cx: &App) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn confirm(arrived: impl Fn(&str) -> bool + 'static, cx: &mut App) {
    cx.spawn(async move |cx| {
        for wait in CHECKS {
            cx.background_executor()
                .timer(Duration::from_millis(wait))
                .await;
            let done = cx.update(|cx| {
                let done = held(cx).is_some_and(|text| arrived(&text));
                if done {
                    show("Copied", cx);
                }
                done
            });
            if done {
                return;
            }
        }
    })
    .detach();
}

pub fn copy(text: String, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    let text = text.replace("\r\n", "\n");
    confirm(move |now| now.replace("\r\n", "\n") == text, cx);
}

impl Gray {
    pub fn copying(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        let marked = self.talks.iter().find_map(|talk| {
            let composer = talk.composer.read(cx);
            let range = composer.selected_range();
            if range.is_empty() || !composer.focus_handle(cx).is_focused(window) {
                return None;
            }
            composer.value().get(range).map(str::to_string)
        });
        let marked = marked.unwrap_or_else(|| base::TextSelection::selected_text(window, cx));
        let marked = marked.trim().replace("\r\n", "\n");
        if marked.is_empty() {
            let before = held(cx);
            confirm(
                move |now| !now.trim().is_empty() && Some(now) != before.as_deref(),
                cx,
            );
        } else {
            confirm(move |now| now.replace("\r\n", "\n").trim() == marked, cx);
        }
    }
}

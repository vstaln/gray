use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::look::theme::px;

use crate::app::{Act, Conv, Gray, folder_name};
use crate::art::icons::GIcon;
use crate::look::theme::{Ink, ink};
use crate::view::markdown;

struct Entry {
    id: String,
    title: String,
    about: String,
    act: Act,
    done: Option<String>,
}

fn heading(name: &'static str, color: Hsla, first: bool, ink: &Ink) -> Div {
    div()
        .pt(ink.gap(if first { 14. } else { 36. }))
        .pb(ink.gap(6.))
        .text_color(color)
        .child(name)
}

impl Gray {
    fn entry(
        &self,
        entry: Entry,
        body: AnyElement,
        roomy: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let act = entry.act;
        let slim = if entry.done.is_some() { 80. } else { 48. };
        let end = match entry.done {
            Some(id) => Button::new("done")
                .ghost()
                .small()
                .child(Icon::new(GIcon::Check).size(px(15.)).text_color(ink.mute))
                .tooltip("Done")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.unread.remove(&id);
                    this.keep(cx);
                    this.sync(cx);
                    this.refocus(window, cx);
                }))
                .into_any_element(),
            None => Icon::new(GIcon::ChevronRight)
                .size(px(17.))
                .mt(px(4.))
                .text_color(ink.mute)
                .into_any_element(),
        };
        div()
            .id(SharedString::from(entry.id))
            .relative()
            .flex()
            .when(!roomy, |s| s.flex_col().gap(ink.gap(10.)).pr(px(slim)))
            .when(roomy, |s| s.gap(px(32.)).pr(px(16.)))
            .mx(px(-16.))
            .pl(px(16.))
            .py(ink.gap(16.))
            .rounded(ink.round)
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus(|s| s.border_color(cx.theme().ring))
            .cursor_pointer()
            .hover(|s| s.bg(ink.code))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .child(
                v_flex()
                    .flex_none()
                    .gap(px(3.))
                    .when(roomy, |s| s.w(px(232.)))
                    .when(!roomy, |s| s.w_full())
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(ink.size(15.))
                            .line_height(ink.size(24.))
                            .child(entry.title),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(entry.about),
                    ),
            )
            .child(
                div()
                    .when(roomy, |s| s.flex_1())
                    .when(!roomy, |s| s.w_full())
                    .min_w_0()
                    .child(body),
            )
            .child(
                div()
                    .when(!roomy, |s| s.absolute().right(px(16.)).top(ink.gap(16.)))
                    .flex_none()
                    .child(end),
            )
    }

    fn live_entry(&self, conv: &Conv) -> Entry {
        Entry {
            id: format!("home-{}", conv.key),
            title: self.title_of(conv),
            about: format!("{}, {}", folder_name(&conv.cwd), self.when(conv)),
            act: Act::Show(conv.key),
            done: None,
        }
    }

    pub fn home_view(&mut self, hidden: bool, room: f32, cx: &mut Context<Self>) -> AnyElement {
        if self.searching() {
            return self.search_view(hidden, cx);
        }
        if let Some(id) = self.pages.open.clone() {
            return self.page_view(&id, hidden, cx);
        }
        let ink = ink(cx);
        if self.boxed {
            return v_flex()
                .id(("side", 0usize))
                .size_full()
                .child(self.welcome(0, cx))
                .into_any_element();
        }
        let roomy = room >= 820.;
        let inbox = self.inbox();
        let mut column = v_flex().w_full().max_w(px(760.)).pb(ink.gap(48.));
        let waiting = inbox.waiting.iter().filter_map(|k| self.known(*k));
        for (i, conv) in waiting.enumerate() {
            if i == 0 {
                column = column.child(heading("Waiting for you", ink.warn, true, &ink));
            }
            let body = self
                .question(conv.key, cx)
                .unwrap_or_else(|| div().into_any_element());
            column = column.child(self.entry(self.live_entry(conv), body, roomy, &ink, cx));
        }
        let mut first = inbox.waiting.is_empty();
        for (i, id) in inbox.finished.iter().enumerate() {
            let Some(session) = self.sessions.iter().find(|s| s.id == *id) else {
                continue;
            };
            if i == 0 {
                column = column.child(heading("Finished", ink.mute, first, &ink));
                first = false;
            }
            let answer = self
                .of_session(id)
                .and_then(|c| c.turns.last())
                .map(|t| t.answer())
                .and_then(|a| Some(a.split("\n\n").next()?.trim().to_string()))
                .filter(|a| !a.is_empty());
            let body = match answer {
                Some(answer) => div()
                    .text_size(ink.size(15.))
                    .line_height(ink.size(24.))
                    .child(markdown(
                        SharedString::from(format!("said-{id}")),
                        &answer,
                        cx,
                    ))
                    .into_any_element(),
                None => div().into_any_element(),
            };
            let entry = Entry {
                id: format!("home-{id}"),
                title: session.title.clone(),
                about: format!(
                    "{}, {}",
                    folder_name(&session.cwd),
                    crate::chat::model::clock(session.at)
                ),
                act: Act::Open(id.clone()),
                done: Some(id.clone()),
            };
            column = column.child(self.entry(entry, body, roomy, &ink, cx));
        }
        let working = inbox.working.iter().filter_map(|k| self.known(*k));
        for (i, conv) in working.enumerate() {
            if i == 0 {
                column = column.child(heading("Working", ink.mute, first, &ink));
            }
            let doing = match conv.turns.last() {
                Some(turn) => match turn.last_step() {
                    Some(tool) => {
                        let (verb, what) = tool.doing();
                        format!("{verb} {what}")
                    }
                    None => turn.headline(),
                },
                None => String::new(),
            };
            let body = div()
                .truncate()
                .text_size(ink.size(15.))
                .line_height(ink.size(24.))
                .text_color(ink.mute)
                .child(doing)
                .into_any_element();
            column = column.child(self.entry(self.live_entry(conv), body, roomy, &ink, cx));
        }
        if inbox.waiting.is_empty() && inbox.finished.is_empty() && inbox.working.is_empty() {
            column = column.child(
                div()
                    .pt(ink.gap(24.))
                    .text_color(ink.mute)
                    .child("Nothing is running or waiting for you"),
            );
        }
        v_flex()
            .size_full()
            .track_focus(&self.home_focus)
            .child(self.topbar(None, hidden, cx))
            .child(
                div()
                    .id("home")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_start()
                    .px(px(36.))
                    .child(column),
            )
            .into_any_element()
    }
}

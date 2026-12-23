use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Conv, Gray, folder_name};
use crate::icons::GIcon;
use crate::model::age;
use crate::theme::{Ink, ink};
use crate::view::{first_line, markdown};

const RECENT: usize = 5;

struct Entry {
    id: String,
    title: String,
    about: String,
    act: Act,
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
        div()
            .id(SharedString::from(entry.id))
            .relative()
            .flex()
            .when(!roomy, |s| s.flex_col().gap(ink.gap(10.)).pr(px(48.)))
            .when(roomy, |s| s.gap(px(32.)).pr(px(16.)))
            .mx(px(-16.))
            .pl(px(16.))
            .py(ink.gap(16.))
            .rounded(ink.round)
            .cursor_pointer()
            .hover(|s| s.bg(ink.code))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .child(
                v_flex()
                    .flex_none()
                    .gap(px(3.))
                    .when(roomy, |s| s.w(px(232.)))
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
            .child(div().when(roomy, |s| s.flex_1()).min_w_0().child(body))
            .child(
                div()
                    .when(!roomy, |s| s.absolute().right(px(16.)).top(ink.gap(16.)))
                    .flex_none()
                    .pt(px(4.))
                    .child(
                        Icon::new(GIcon::ChevronRight)
                            .size(px(17.))
                            .text_color(ink.mute),
                    ),
            )
    }

    fn live_entry(&self, conv: &Conv) -> Entry {
        Entry {
            id: format!("home-{}", conv.key),
            title: self.title_of(conv),
            about: format!("{}, {}", folder_name(&conv.cwd), self.when(conv)),
            act: Act::Show(conv.key),
        }
    }

    pub fn home_view(&mut self, hidden: bool, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        if self.boxed {
            return v_flex()
                .id(("side", 0usize))
                .size_full()
                .child(self.topbar(None, hidden, cx))
                .child(
                    self.welcome(0, cx)
                        .children(self.recent(&ink, cx))
                        .pb(px(if self.sessions.is_empty() { 72. } else { 32. })),
                )
                .into_any_element();
        }
        let roomy = room >= 820.;
        let inbox = self.inbox();
        let mut column = v_flex().w_full().max_w(px(920.)).pb(ink.gap(48.));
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
                    crate::model::clock(session.at)
                ),
                act: Act::Open(id.clone()),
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
                    Some(tool) => format!("{} {}", tool.title(), first_line(&tool.subject())),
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

    fn recent(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        if self.sessions.is_empty() {
            return None;
        }
        let mut out = v_flex()
            .w_full()
            .max_w(px(self.prefs.width().1))
            .gap(ink.gap(1.))
            .child(
                div()
                    .px(px(14.))
                    .pb(ink.gap(6.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child("Recent"),
            );
        for session in self.sessions.iter().take(RECENT) {
            let open = session.id.clone();
            out = out.child(
                h_flex()
                    .id(SharedString::from(format!("recent-{}", session.id)))
                    .h(ink.row(34.))
                    .px(px(14.))
                    .gap(px(12.))
                    .rounded(ink.round)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::Open(open.clone()), window, cx)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(session.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(format!(
                                "{}, {}",
                                folder_name(&session.cwd),
                                age(session.at)
                            )),
                    ),
            );
        }
        Some(out)
    }
}

use std::path::Path;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray, Kinds, SIDEBAR, folder_name};
use crate::icons::GIcon;
use crate::model::{age, file_name};
use crate::theme::{Ink, ink};

const QUIET: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Signal {
    Quiet,
    Running,
    Asking,
    Failed,
    News,
}

#[derive(Clone)]
pub struct IndexEdge;

fn sign(signal: Signal, ink: &Ink) -> Div {
    let bar = |wide: f32, color: Hsla| div().h(px(2.)).w(px(wide)).rounded_full().bg(color);
    let slot = div().w(px(14.)).flex_none().flex().flex_col().gap(px(2.));
    match signal {
        Signal::Quiet => slot,
        Signal::Running => slot.children([5., 12., 8.].map(|wide| bar(wide, ink.accent))),
        Signal::Asking => slot.child(div().size(px(12.)).rounded(px(4.)).bg(ink.accent)),
        Signal::News => slot.child(bar(12., ink.text).h(px(3.))),
        Signal::Failed => slot.child(
            h_flex()
                .gap(px(2.))
                .child(bar(6., ink.del).h(px(3.)))
                .child(bar(4., ink.del).h(px(3.))),
        ),
    }
}

impl Gray {
    fn signal(&self, i: usize) -> (Signal, String) {
        match self.of_session(&self.sessions[i].id) {
            Some(conv) => (conv.signal(), conv.status.clone()),
            None => (Signal::Quiet, String::new()),
        }
    }

    pub fn index(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let mut body = v_flex()
            .id("sessions")
            .flex_1()
            .min_h_0()
            .pt(px(8.))
            .pb(px(12.))
            .overflow_y_scroll();
        for i in self.pinned() {
            body = body.child(self.session_row(i, true, &ink, cx));
        }
        for (cwd, ids) in self.folders() {
            let open = self.expanded.contains(&cwd);
            let folded = self.folded.contains(&cwd);
            let mut room = match (folded, open) {
                (true, _) => 0,
                (_, true) => usize::MAX,
                _ => QUIET,
            };
            let total = ids.len();
            let current = &self.conv().session;
            let shown: Vec<usize> = ids
                .iter()
                .copied()
                .filter(|i| {
                    let loud = self.signal(*i).0 != Signal::Quiet
                        || current.as_ref() == Some(&self.sessions[*i].id);
                    let fits = room > 0;
                    room = room.saturating_sub(1);
                    loud || fits
                })
                .collect();
            let left = total - shown.len();
            body = body.child(self.folder_row(&cwd, folded.then_some(total), &ink, cx));
            for i in shown {
                body = body.child(self.session_row(i, false, &ink, cx));
            }
            if !folded && (left > 0 || open && total > QUIET) {
                body = body.child(
                    h_flex()
                        .id(SharedString::from(format!("more-{}", cwd.display())))
                        .h(ink.size(28.))
                        .flex_none()
                        .pl(px(30.))
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .cursor_pointer()
                        .hover(|s| s.text_color(ink.text))
                        .child(if open {
                            "Show fewer".to_string()
                        } else {
                            format!("{left} more")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded.remove(&cwd) {
                                this.expanded.insert(cwd.clone());
                            }
                            cx.notify();
                        })),
                );
            }
        }
        v_flex()
            .relative()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_none()
            .text_size(ink.size(13.))
            .child(
                h_flex()
                    .h(px(36.))
                    .flex_none()
                    .gap(px(2.))
                    .child(self.icon_button("new", GIcon::Plus, "New session", Act::New, cx))
                    .child(self.icon_button(
                        "search",
                        GIcon::Search,
                        "Search",
                        Act::Pick(Kinds::Everything),
                        cx,
                    ))
                    .child(self.icon_button(
                        "settings",
                        GIcon::Settings,
                        "Settings",
                        Act::Settings,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "hide",
                        GIcon::PanelLeft,
                        "Hide sessions",
                        Act::Sidebar,
                        cx,
                    )),
            )
            .child(body)
            .child(
                div()
                    .id("index-edge")
                    .absolute()
                    .top_0()
                    .left(px(-12.))
                    .w(px(8.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(IndexEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
                    .on_click(cx.listener(|this, click: &ClickEvent, _, cx| {
                        if click.click_count() == 2 {
                            this.sidebar_width = SIDEBAR;
                            this.save_window();
                            cx.notify();
                        }
                    })),
            )
    }

    fn folder_row(
        &self,
        cwd: &Path,
        hidden: Option<usize>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = cwd.display().to_string();
        let (fold, place) = (cwd.to_path_buf(), cwd.to_path_buf());
        h_flex()
            .id(SharedString::from(format!("f-{key}")))
            .group("folder")
            .mt(px(12.))
            .h(ink.size(28.))
            .flex_none()
            .pl(px(30.))
            .pr(px(4.))
            .gap(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.act(Act::Fold(fold.clone()), window, cx)
                }),
            )
            .child(div().flex_1().min_w_0().truncate().child(folder_name(cwd)))
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .invisible()
                            .group_hover("folder", |s| s.visible())
                            .child(
                                Button::new(SharedString::from(format!("new-{key}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(GIcon::Plus)
                                    .tooltip("New session here")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.act(Act::NewIn(place.clone()), window, cx)
                                    })),
                            ),
                    )
                    .children(hidden.map(|n| {
                        h_flex()
                            .absolute()
                            .inset_0()
                            .justify_end()
                            .pr(px(6.))
                            .font_weight(FontWeight::NORMAL)
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .group_hover("folder", |s| s.invisible())
                            .child(n.to_string())
                    })),
            )
    }

    fn session_row(&self, i: usize, pinned: bool, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let session = &self.sessions[i];
        let (open, pin) = (session.id.clone(), session.id.clone());
        let active = self.settings.is_none() && self.conv().session.as_ref() == Some(&session.id);
        let (signal, status) = self.signal(i);
        let loud = signal != Signal::Quiet && !status.is_empty();
        let row =
            h_flex()
                .id(SharedString::from(format!("s-{}", session.id)))
                .group("session")
                .relative()
                .items_start()
                .h(ink.size(if loud { 46. } else { 28. }))
                .flex_none()
                .pl(px(8.))
                .pr(px(10.))
                .gap(px(8.))
                .rounded(px(9.))
                .cursor_pointer()
                .text_color(if active || signal != Signal::Quiet {
                    ink.text
                } else {
                    ink.mute
                })
                .when(active, |s| s.bg(ink.page))
                .when(!active, |s| {
                    s.hover(|s| s.bg(ink.hover).text_color(ink.text))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Open(open.clone()), window, cx)
                }))
                .child(
                    h_flex()
                        .h(ink.size(28.))
                        .flex_none()
                        .child(sign(signal, ink)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .h(ink.size(28.))
                                .line_height(ink.size(28.))
                                .truncate()
                                .child(session.title.clone()),
                        )
                        .when(loud, |s| {
                            s.child(
                                div()
                                    .mt(ink.size(-4.))
                                    .h(ink.size(17.))
                                    .truncate()
                                    .text_size(ink.size(12.))
                                    .line_height(ink.size(17.))
                                    .text_color(ink.mute)
                                    .child(status),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h(ink.size(28.))
                        .pl(px(8.))
                        .pr(px(4.))
                        .gap(px(4.))
                        .rounded_r(px(9.))
                        .bg(if active { ink.page } else { ink.hover })
                        .invisible()
                        .group_hover("session", |s| s.visible())
                        .child(
                            div()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(age(session.at)),
                        )
                        .child(
                            Button::new(SharedString::from(format!("pin-{}", session.id)))
                                .ghost()
                                .xsmall()
                                .icon(GIcon::Pin)
                                .tooltip(if pinned { "Unpin" } else { "Pin" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.act(Act::Pin(pin.clone()), window, cx)
                                })),
                        ),
                );
        v_flex()
            .flex_none()
            .child(row)
            .when(active, |s| s.children(self.changed_files(ink, cx)))
    }

    fn changed_files(&self, ink: &Ink, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const MOST: usize = 8;
        let Some(state) = &self.changes else {
            return Vec::new();
        };
        let files = state.read(cx).files();
        let all = files.len();
        let shown: Vec<(String, usize, usize)> = files
            .iter()
            .take(MOST)
            .map(|f| (f.path().to_string(), f.additions(), f.deletions()))
            .collect();
        let line = || {
            h_flex()
                .h(ink.size(24.))
                .flex_none()
                .pl(px(30.))
                .pr(px(10.))
                .gap(px(8.))
                .rounded(px(9.))
                .font_family(ink.mono.clone())
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover).text_color(ink.text))
        };
        let mut out: Vec<AnyElement> = shown
            .into_iter()
            .enumerate()
            .map(|(i, (path, added, removed))| {
                line()
                    .id(("changed", i))
                    .child(div().flex_1().min_w_0().truncate().child(file_name(&path)))
                    .children(counts(added, removed, ink))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::File(path.clone()), window, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        if all > MOST {
            out.push(
                line()
                    .id("changed-more")
                    .child(format!("{} more", all - MOST))
                    .on_click(cx.listener(|this, _, window, cx| this.act(Act::Changes, window, cx)))
                    .into_any_element(),
            );
        }
        out
    }
}

pub fn counts(added: usize, removed: usize, ink: &Ink) -> Vec<Div> {
    let mut out = Vec::new();
    if added > 0 {
        out.push(div().text_color(ink.add).child(format!("+{added}")));
    }
    if removed > 0 {
        out.push(div().text_color(ink.del).child(format!("−{removed}")));
    }
    out.into_iter().map(|d| d.flex_none()).collect()
}

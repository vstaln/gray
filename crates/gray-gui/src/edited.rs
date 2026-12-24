use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::DiffFile;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray};
use crate::model::Kind;
use crate::remote;
use crate::theme::{Ink, px};

const FEW: usize = 5;

pub fn counted(diff: &str) -> Vec<(String, usize, usize)> {
    DiffFile::parse(diff)
        .unwrap_or_default()
        .iter()
        .map(|f| (f.path().to_string(), f.additions(), f.deletions()))
        .collect()
}

fn counts(added: usize, removed: usize, ink: &Ink) -> Div {
    h_flex()
        .flex_none()
        .gap(px(8.))
        .child(div().text_color(ink.add).child(format!("+{added}")))
        .child(div().text_color(ink.del).child(format!("−{removed}")))
}

impl Gray {
    fn review_reply(&mut self, latest: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.scope(latest, cx);
        if self.pane != Some("changes") {
            self.act(Act::Pane("changes"), window, cx);
        }
    }

    pub fn edited_card(
        &self,
        side: usize,
        t: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let conv = self.conv_at(side);
        let turn = &conv.turns[t];
        let files = &turn.edited.files;
        if files.is_empty() {
            return None;
        }
        let latest = t + 1 == conv.turns.len();
        let asked = turn
            .items
            .iter()
            .position(|item| matches!(&item.kind, Kind::User { text, .. } if self.undoable(text)));
        let undo = asked
            .filter(|_| !conv.running && self.subagent(conv).is_none() && !remote::far(&conv.cwd));
        let (added, removed) = files.iter().fold((0, 0), |(a, d), f| (a + f.1, d + f.2));
        let plural = if files.len() == 1 { "file" } else { "files" };
        let head = h_flex()
            .gap(px(10.))
            .pl(px(12.))
            .pr(px(6.))
            .py(px(6.))
            .child(
                div()
                    .text_color(ink.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("{} {plural} changed", files.len())),
            )
            .child(counts(added, removed, ink))
            .child(div().flex_1())
            .children(undo.map(|i| {
                Button::new(("undo-reply", t))
                    .ghost()
                    .xsmall()
                    .label("Undo")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.undo_reply(side, (t, i), window, cx)
                    }))
            }))
            .when(side == 0, |s| {
                s.child(
                    Button::new(("review-reply", t))
                        .ghost()
                        .xsmall()
                        .label("Review")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.review_reply(latest, window, cx)
                        })),
                )
            });
        let shown = match turn.edited.all {
            true => files.len(),
            false => FEW,
        };
        let rows = files.iter().take(shown).enumerate().map(|(n, file)| {
            h_flex()
                .id(("edited", t * 10_000 + n))
                .gap(px(10.))
                .px(px(12.))
                .py(px(3.))
                .child(div().flex_1().min_w_0().truncate().child(file.0.clone()))
                .child(counts(file.1, file.2, ink))
                .when(side == 0, |s| {
                    s.cursor_pointer()
                        .hover(|s| s.text_color(ink.text).bg(ink.hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.review_reply(latest, window, cx)
                        }))
                })
        });
        let more = files.len().saturating_sub(shown);
        Some(
            v_flex()
                .w_full()
                .pb(px(4.))
                .border(ink.edge)
                .border_color(ink.line)
                .rounded(ink.round)
                .text_size(ink.size(13.))
                .text_color(ink.mute)
                .child(head)
                .children(rows)
                .when(more > 0, |s| {
                    s.child(
                        div()
                            .id(("edited-more", t))
                            .px(px(12.))
                            .py(px(3.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(ink.text))
                            .child(format!("Show {more} more"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let key = this.talks[side].key;
                                if let Some(turn) =
                                    this.by_key(key).and_then(|c| c.turns.get_mut(t))
                                {
                                    turn.edited.all = true;
                                }
                                this.sync(cx);
                            })),
                    )
                }),
        )
    }
}

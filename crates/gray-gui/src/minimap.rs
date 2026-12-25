use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray};
use crate::icons::GIcon;
use crate::model::{Kind, Row, Turn};
use crate::theme::{Ink, px};
use crate::view::first_line;

fn prompt_of(turn: &Turn) -> Option<String> {
    turn.items.iter().find_map(|item| match &item.kind {
        Kind::User { text, files, .. } => {
            let line = first_line(text);
            if !line.is_empty() {
                Some(line)
            } else if !files.is_empty() {
                let n = files.len();
                Some(format!("{n} {}", if n == 1 { "file" } else { "files" }))
            } else {
                None
            }
        }
        _ => None,
    })
}

fn turn_of_row(row: Row) -> usize {
    match row {
        Row::Head(t) | Row::Group(t, _) | Row::Item(t, _) | Row::Foot(t) => t,
    }
}

impl Gray {
    pub fn sticky_prompt(
        &self,
        side: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let talk = &self.talks[side];
        let top = talk.list.logical_scroll_top().item_ix;
        let row = *talk.rows.get(top)?;
        let t = turn_of_row(row);
        let conv = self.conv_at(side);
        let turn = conv.turns.get(t)?;
        let prompt_ix = talk.rows.iter().position(|r| match *r {
            Row::Item(on, i) => on == t && turn.items.get(i).is_some_and(|item| item.asks()),
            _ => false,
        })?;
        if top <= prompt_ix {
            return None;
        }
        let text = prompt_of(turn)?;
        let bookmarked = conv.bookmarks.contains(&turn.started);
        Some(
            h_flex()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .justify_center()
                .px(px(24.))
                .pt(px(8.))
                .child(
                    h_flex()
                        .id(("sticky-prompt", side))
                        .max_w(px(self.prefs.width().1.min(540.)))
                        .h(ink.row(28.))
                        .px(px(12.))
                        .gap(px(7.))
                        .rounded(px(999.))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .bg(ink.frame)
                        .shadow_sm()
                        .cursor_pointer()
                        .text_size(ink.size(12.5))
                        .text_color(ink.mute)
                        .hover(|s| s.text_color(ink.text).bg(ink.pick))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.act(Act::Jump(t), window, cx);
                        }))
                        .child(
                            Icon::new(GIcon::ArrowUp)
                                .size(px(12.))
                                .flex_none()
                                .text_color(ink.mute),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(text))
                        .when(bookmarked, |s| {
                            s.child(
                                Icon::new(GIcon::StarFill)
                                    .size(px(11.))
                                    .flex_none()
                                    .text_color(ink.warn),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    pub fn minimap(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let total = conv.turns.len();
        if total < 2 {
            return None;
        }
        let talk = &self.talks[side];
        let top_ix = talk.list.logical_scroll_top().item_ix;
        let current = talk.rows.get(top_ix).copied().map(turn_of_row);
        let last = total - 1;
        let active_turn =
            match talk.list.is_following_tail() || talk.list.is_scrolled_to_end() == Some(true) {
                true => Some(last),
                false => current,
            };
        let max_ticks = 48usize;
        let step = if total > max_ticks {
            (total as f32 / max_ticks as f32).ceil() as usize
        } else {
            1
        };
        let mut ticks = Vec::new();
        let mut idx = 0usize;
        while idx < total {
            let end = (idx + step).min(total);
            let slice = &conv.turns[idx..end];
            let is_active = active_turn.is_some_and(|cur| cur >= idx && cur < end);
            let starred = slice.iter().any(|t| conv.bookmarks.contains(&t.started));
            let failed = slice.iter().any(|t| t.failed || t.broke());
            let edited_count: usize = slice.iter().map(|t| t.edited.files.len()).sum();
            let added: usize = slice
                .iter()
                .flat_map(|t| &t.edited.files)
                .map(|(_, a, _)| *a)
                .sum();
            let removed: usize = slice
                .iter()
                .flat_map(|t| &t.edited.files)
                .map(|(_, _, d)| *d)
                .sum();
            let target = slice
                .iter()
                .position(|t| conv.bookmarks.contains(&t.started))
                .or_else(|| slice.iter().position(|t| t.failed || t.broke()))
                .map_or(idx, |o| idx + o);
            let label =
                prompt_of(&conv.turns[target]).unwrap_or_else(|| format!("Turn {}", target + 1));
            let mut meta = Vec::new();
            if starred {
                meta.push("Bookmarked".to_string());
            }
            if edited_count > 0 {
                let files = if edited_count == 1 { "file" } else { "files" };
                meta.push(format!("{edited_count} {files} (+{added} −{removed})"));
            }
            if failed {
                meta.push("Failed".to_string());
            }
            let bar_color = if is_active {
                ink.text
            } else if starred {
                ink.warn
            } else if failed {
                ink.del
            } else if edited_count > 0 {
                ink.add
            } else {
                ink.mute.opacity(0.45)
            };
            let bar_w = if is_active {
                px(12.)
            } else if starred || failed || edited_count > 0 {
                px(9.)
            } else {
                px(6.)
            };
            let bar_h = if is_active || starred { px(3.) } else { px(2.) };
            let tip_title = format!("{}. {label}", target + 1);
            let tip_meta = meta.join(" · ");
            ticks.push(
                div()
                    .id(("mm-tick", side * 10_000 + idx))
                    .w(px(16.))
                    .h(px(7.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(2.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.act(Act::Jump(target), window, cx);
                    }))
                    .tooltip(move |window, cx| {
                        let title = tip_title.clone();
                        let meta = tip_meta.clone();
                        Tooltip::element(move |_, cx| {
                            let ink = crate::theme::ink(cx);
                            v_flex()
                                .max_w(px(320.))
                                .gap(px(2.))
                                .child(div().truncate().child(title.clone()))
                                .when(!meta.is_empty(), |s| {
                                    s.child(
                                        div()
                                            .text_size(ink.size(12.))
                                            .text_color(ink.mute)
                                            .child(meta.clone()),
                                    )
                                })
                        })
                        .build(window, cx)
                    })
                    .child(div().w(bar_w).h(bar_h).rounded(px(2.)).bg(bar_color)),
            );
            idx = end;
        }
        Some(
            v_flex()
                .id(("minimap", side))
                .absolute()
                .right(px(16.))
                .top(px(44.))
                .bottom(px(44.))
                .justify_center()
                .items_end()
                .gap(px(1.))
                .children(ticks)
                .into_any_element(),
        )
    }
}

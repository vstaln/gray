use std::path::PathBuf;

use serde_json::{Value, json};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::DiffFile;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray};
use crate::model::{Kind, Turn};
use crate::remote;
use crate::theme::{Ink, px};

const FEW: usize = 5;

const NEAR_MS: u64 = 30_000;

fn kept(session: &str) -> Option<(PathBuf, Vec<Value>)> {
    if session.contains(['/', '\\', '.']) {
        return None;
    }
    let path = crate::data_dir()
        .join("edited")
        .join(format!("{session}.json"));
    let saved = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    Some((path, saved.unwrap_or_default()))
}

fn asked(turn: &Turn) -> Option<&str> {
    turn.items.iter().find_map(|i| match &i.kind {
        Kind::User { text, .. } => Some(text.trim()),
        _ => None,
    })
}

pub fn remember(session: Option<&str>, turn: &Turn) {
    let Some((path, mut saved)) = session.and_then(kept) else {
        return;
    };
    let files = &turn.edited.files;
    if files.is_empty() {
        return;
    }
    saved.retain(|row| row["at"] != turn.started);
    saved.push(json!({"at": turn.started, "asked": asked(turn), "files": files}));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(&saved) {
        let _ = std::fs::write(path, bytes);
    }
}

pub fn restore(session: Option<&str>, turns: &mut [Turn]) {
    let Some((_, saved)) = session.and_then(kept) else {
        return;
    };
    for row in saved {
        let Some(at) = row["at"].as_u64() else {
            continue;
        };
        let Ok(files) = serde_json::from_value::<Vec<(String, usize, usize)>>(row["files"].clone())
        else {
            continue;
        };
        let near = turns
            .iter_mut()
            .filter(|t| t.started.abs_diff(at) < NEAR_MS && asked(t) == row["asked"].as_str())
            .min_by_key(|t| t.started.abs_diff(at));
        if let Some(turn) = near.filter(|t| t.edited.files.is_empty()) {
            turn.changed = Some(files.len());
            turn.edited.files = files;
        }
    }
}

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
        .when(added > 0 || removed == 0, |s| {
            s.child(div().text_color(ink.add).child(format!("+{added}")))
        })
        .when(removed > 0, |s| {
            s.child(div().text_color(ink.del).child(format!("−{removed}")))
        })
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
                .child({
                    let (dir, name) = match file.0.rsplit_once('/') {
                        Some((dir, name)) => (format!("{dir}/"), name.to_string()),
                        None => (String::new(), file.0.clone()),
                    };
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().min_w_0().truncate().child(dir))
                        .child(div().flex_none().max_w_full().truncate().child(name))
                })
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

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Choice, Gray, Prompt, complain};
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::chat::flash;
use crate::chat::model::{Kind, files_of, text_of, unmarked};
use crate::look::theme::{ink, px};
use crate::view::first_line;

struct Touched {
    path: String,
    edited: bool,
    outside: bool,
    picked: bool,
}

struct Card {
    called: Vec<String>,
    last: bool,
}

impl Touched {
    fn locked(&self, card: bool) -> bool {
        card && self.edited
    }
}

pub struct Undo {
    pub retry: bool,
    pub key: usize,
    text: String,
    attached: Vec<PathBuf>,
    later: usize,
    sent: (String, usize),
    files: Vec<Touched>,
    asked: bool,
    card: Option<Card>,
    at: usize,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

impl Undo {
    pub fn asking(&self) -> bool {
        self.asked
    }

    fn picked(&self) -> usize {
        self.files.iter().filter(|f| f.picked).count()
    }

    pub fn state(&self) -> Value {
        let files = self.files.iter();
        let files = files.map(|f| json!([f.path, f.edited, f.picked]));
        json!({"at": self.at, "files": files.collect::<Vec<_>>()})
    }
}

impl Gray {
    pub fn undoable(&self, text: &str) -> bool {
        text.strip_prefix('/').is_none_or(|line| {
            let name = line.split_whitespace().next().unwrap_or_default();
            self.picking.commands.iter().all(|(known, _)| known != name)
        })
    }

    pub fn undo_choices(&self) -> Vec<Choice> {
        let mut out = Vec::new();
        for (t, turn) in self.conv().turns.iter().enumerate() {
            for (i, item) in turn.items.iter().enumerate() {
                let Kind::User { text, files } = &item.kind else {
                    continue;
                };
                if !self.undoable(text) {
                    continue;
                }
                let title = match first_line(text) {
                    line if line.is_empty() => files
                        .first()
                        .and_then(|f| f.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    line => line,
                };
                out.push(Choice {
                    icon: GIcon::Undo,
                    title,
                    detail: String::new(),
                    group: "",
                    act: Act::Undo(t, i),
                });
            }
        }
        out.reverse();
        out
    }

    pub fn undo_to(
        &mut self,
        side: usize,
        (t, i): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let conv = self.conv();
        let key = conv.key;
        if conv.running {
            return complain("Stop the current turn first.".into(), window, cx);
        }
        if self.undo.as_ref().is_some_and(|u| u.key == key) {
            return;
        }
        let asked = conv.turns.iter().enumerate().flat_map(|(t, turn)| {
            let items = turn.items.iter().enumerate();
            items.filter_map(move |(i, item)| match &item.kind {
                Kind::User { text, files } => Some(((t, i), text, files)),
                _ => None,
            })
        });
        let asked: Vec<_> = asked.collect();
        let Some((_, text, attached)) = asked.iter().find(|(at, ..)| *at == (t, i)) else {
            return;
        };
        let same = |(at, other, files): &&((usize, usize), &String, &Vec<PathBuf>)| {
            *at > (t, i) && other.trim() == text.trim() && files.len() == attached.len()
        };
        let undo = Undo {
            retry: false,
            key,
            text: text.to_string(),
            attached: attached.to_vec(),
            later: asked.iter().filter(same).count(),
            sent: (String::new(), 0),
            files: Vec::new(),
            asked: false,
            card: None,
            at: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        self.undo = Some(undo);
        if !self.send(key, "undo-find", json!({"type": "history"}), window, cx) {
            self.undo = None;
        }
        self.sync(cx);
    }

    pub fn undo_reply(
        &mut self,
        side: usize,
        (t, i): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.undo.is_some() {
            return;
        }
        self.undo_to(side, (t, i), window, cx);
        let conv = self.conv();
        let Some(later) = conv.turns.get(t..) else {
            return;
        };
        let card = Card {
            called: later.iter().flat_map(|turn| turn.called()).collect(),
            last: later.len() == 1,
        };
        if let Some(undo) = &mut self.undo {
            undo.card = Some(card);
        }
    }

    pub fn undo_found(
        &mut self,
        key: usize,
        row: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(undo) = self.undo.as_mut().filter(|u| u.key == key) else {
            return;
        };
        if row["ok"] != true {
            self.undo = None;
            return self.sync(cx);
        }
        let items = row["items"].as_array().into_iter().flatten();
        let asked: Vec<(String, usize)> = items
            .filter(|item| item["kind"] == "user")
            .map(|item| (text_of(item, "text"), files_of(&item["attachments"]).len()))
            .collect();
        let found = asked
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, (text, files))| {
                *files == undo.attached.len()
                    && unmarked(text.clone(), *files).trim() == undo.text.trim()
            })
            .nth(undo.later);
        let Some((at, (text, _))) = found else {
            let undo = self.undo.take().expect("undo checked above");
            if undo.retry
                && let Some(conv) = self.by_key(key)
                && !conv.running
            {
                let prompt = Prompt::new(undo.text, undo.attached);
                conv.turns.pop();
                return self.ask_model(key, prompt, window, cx);
            }
            complain("This message is no longer in the chat.".into(), window, cx);
            return self.sync(cx);
        };
        let later = asked[at + 1..].iter();
        let skip = later.filter(|(t, _)| t.trim() == text.trim()).count();
        undo.sent = (text.clone(), skip);
        let files = undo.retry.then(Vec::new);
        self.rewind(files, window, cx);
    }

    fn rewind(&mut self, files: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = &mut self.undo else { return };
        undo.files.clear();
        undo.asked = false;
        let ask = files.is_none() && undo.card.is_some();
        let (key, (text, skip)) = (undo.key, undo.sent.clone());
        let mut row = json!({"type": "rewind", "text": text, "skip": skip});
        if let Some(files) = files {
            row["files"] = json!(files);
        }
        if ask {
            row["ask"] = json!(true);
        }
        if !self.send(key, "undo", row, window, cx) {
            self.undo = None;
        } else if !ask {
            self.bring_back(key, cx);
        }
    }

    pub fn undone(&mut self, key: usize, row: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.as_mut().filter(|u| u.key == key) else {
            return;
        };
        if row["ok"] == true && row["rewound"] == false {
            if self.talks.iter().all(|talk| talk.key != key) {
                self.undo = None;
                return self.sync(cx);
            }
            undo.files = row["files"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|file| {
                    let edited = file["edited"] == true;
                    let path = text_of(file, "path");
                    let outside = undo.card.as_ref().is_some_and(|card| {
                        let name = crate::chat::model::base(&path);
                        !card.called.iter().any(|args| args.contains(&name))
                    });
                    Touched {
                        path,
                        edited,
                        outside,
                        picked: !edited && !outside,
                    }
                })
                .collect();
            undo.asked = true;
            undo.at = 0;
            undo.focus.clone().focus(window, cx);
            self.picking.picker = None;
            return self.sync(cx);
        }
        let Some(undo) = self.undo.take() else { return };
        self.refocus(window, cx);
        if row["ok"] != true {
            return self.sync(cx);
        }
        let prompt = Prompt::new(undo.text, undo.attached);
        if undo.retry
            && let Some(conv) = self.by_key(key)
            && !conv.running
        {
            conv.turns.pop();
            return self.ask_model(key, prompt, window, cx);
        }
        self.put_back(key, vec![prompt], window, cx);
        self.reread_after_undo(key);
        self.refresh_changes(cx);
        let count = row["restored"].as_array().map_or(0, Vec::len);
        let failed = text_of(row, "restore_error");
        if !failed.is_empty() {
            complain(format!("The files were not restored: {failed}"), window, cx);
        } else if count > 0 {
            flash::show(format!("{count} file{} restored", plural(count)), cx);
        } else {
            flash::show("Undone", cx);
        }
        self.sync(cx);
    }

    pub fn undo_answer(&mut self, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.as_ref().filter(|u| u.asking()) else {
            return;
        };
        let files = undo.files.iter().filter(|f| restore && f.picked);
        let files = files.map(|f| f.path.clone()).collect();
        self.rewind(Some(files), window, cx);
        self.refocus(window, cx);
        self.sync(cx);
    }

    pub fn undo_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.undo.take_if(|u| u.asking()).is_none() {
            return false;
        }
        self.refocus(window, cx);
        self.sync(cx);
        true
    }

    fn undo_key(&mut self, pressed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.as_mut().filter(|u| u.focus.is_focused(window)) else {
            return;
        };
        let count = undo.files.len();
        match pressed {
            "up" => undo.at = (undo.at + count.max(1) - 1) % count.max(1),
            "down" => undo.at = (undo.at + 1) % count.max(1),
            "space" => {
                let card = undo.card.is_some();
                if let Some(file) = undo.files.get_mut(undo.at).filter(|f| !f.locked(card)) {
                    file.picked = !file.picked;
                }
            }
            "enter" => {
                let restore = undo.picked() > 0;
                return self.undo_answer(restore, window, cx);
            }
            _ => return,
        }
        undo.scroll.scroll_to_item(undo.at);
        self.sync(cx);
    }

    pub fn undo_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let undo = self.undo.as_ref().filter(|u| u.asking())?;
        let ink = ink(cx);
        let cwd = self
            .known(undo.key)
            .map(|c| c.cwd.clone())
            .unwrap_or_default();
        let mut list = v_flex()
            .id("undo-files")
            .max_h(px(320.))
            .overflow_y_scroll()
            .track_scroll(&undo.scroll)
            .px(px(8.));
        for (i, file) in undo.files.iter().enumerate() {
            let path = std::path::Path::new(&file.path);
            let shown = path.strip_prefix(&cwd).unwrap_or(path);
            list = list.child(
                h_flex()
                    .id(("undo-file", i))
                    .flex_none()
                    .min_h(ink.row(34.))
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(ink.round)
                    .cursor_pointer()
                    .when(i == undo.at, |s| s.bg(ink.pick))
                    .when(i != undo.at, |s| s.hover(|s| s.bg(ink.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(undo) = &mut this.undo
                            && let Some(file) = undo.files.get_mut(i)
                        {
                            file.picked = !file.picked && !file.locked(undo.card.is_some());
                            undo.at = i;
                        }
                        this.sync(cx);
                    }))
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .border_1()
                            .border_color(if file.picked { ink.text } else { ink.mute })
                            .when(file.picked, |s| {
                                s.bg(ink.text).child(
                                    Icon::new(GIcon::Check).size(px(14.)).text_color(ink.page),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(shown.display().to_string()),
                    )
                    .when(file.edited || file.outside, |s| {
                        s.child(
                            div()
                                .flex_none()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(if file.locked(undo.card.is_some()) {
                                    "Changed since, will be kept"
                                } else if file.edited {
                                    "Also changed elsewhere"
                                } else {
                                    "Not named by the reply"
                                }),
                        )
                    }),
            );
        }
        let picked = undo.picked();
        let buttons = h_flex()
            .justify_end()
            .flex_wrap()
            .gap(px(8.))
            .p(px(12.))
            .child(
                Button::new("undo-cancel")
                    .ghost()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.undo_dismiss(window, cx);
                    })),
            )
            .child(
                Button::new("undo-messages")
                    .label("Messages only")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.undo_answer(false, window, cx);
                    })),
            )
            .when(picked > 0, |s| {
                s.child(
                    Button::new("undo-restore")
                        .primary()
                        .label(format!("Restore {picked} file{}", plural(picked)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.undo_answer(true, window, cx);
                        })),
                )
            });
        let title = match &undo.card {
            None => "Restore files too?",
            Some(card) if card.last => "Undo this reply?",
            Some(_) => "Undo this reply and everything after it?",
        };
        let gone = undo.files.is_empty().then(|| {
            div()
                .px(px(18.))
                .text_color(ink.mute)
                .child("Gray has no saved copy of these files. Only the messages can be removed.")
        });
        let shade = if cx.theme().mode.is_dark() { 0.5 } else { 0.24 };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(96.))
                .px(px(24.))
                .bg(black().opacity(shade))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.undo_dismiss(window, cx);
                    }),
                )
                .child(motion::risen(
                    "undo-in",
                    v_flex()
                        .track_focus(&undo.focus)
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            this.undo_key(&ev.keystroke.key, window, cx)
                        }))
                        .w_full()
                        .max_w(px(560.))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(px(18.))
                                .py(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .children(gone)
                        .child(list)
                        .child(buttons),
                    ink.moves,
                ))
                .into_any_element(),
        )
    }
}

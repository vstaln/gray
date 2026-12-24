use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffEvent, DiffFile, DiffHunkSeparator, DiffLinePosition, DiffLineRange,
    DiffSide, DiffState,
};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::Gray;
use crate::git;
use crate::icons::GIcon;
use crate::theme::{ink, px};

pub struct Note {
    path: String,
    lines: String,
    quote: String,
    text: String,
}

impl Note {
    pub fn quoted(&self) -> String {
        let longest = self
            .quote
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        let quote = self.quote.trim_end_matches('\n');
        let (path, lines) = (&self.path, &self.lines);
        format!("{path}, {lines}:\n{fence}\n{quote}\n{fence}\n{}", self.text)
    }
}

pub fn told(text: String, notes: &[Note]) -> String {
    std::iter::once(text)
        .chain(notes.iter().map(Note::quoted))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

struct Draft {
    range: DiffLineRange,
    quote: String,
    input: Entity<TextareaState>,
    _sub: Subscription,
}

#[derive(Default)]
pub struct Review {
    turn: bool,
    draft: Option<Draft>,
    stale: bool,
    seen: Option<u64>,
    none: Option<(usize, bool, PathBuf)>,
    over: Option<DiffLinePosition>,
    from: Option<DiffLinePosition>,
    sub: Option<Subscription>,
}

impl Review {
    pub fn open(&self) -> bool {
        self.draft.is_some()
    }
}

fn lines(range: &DiffLineRange) -> String {
    let old = |side| side == DiffSide::Original;
    let (start, end) = (range.start(), range.end());
    match (old(range.side()), old(range.end_side())) {
        (false, false) if start == end => format!("line {start}"),
        (false, false) => format!("lines {start}-{end}"),
        (true, true) if start == end => format!("removed line {start}"),
        (true, true) => format!("removed lines {start}-{end}"),
        (true, false) => format!("removed line {start} to line {end}"),
        (false, true) => format!("line {start} to removed line {end}"),
    }
}

fn between(from: &DiffLinePosition, to: &DiffLinePosition) -> DiffLineRange {
    DiffLineRange::new(from.path().clone(), from.side(), from.line(), to.line())
        .with_end_side(to.side())
}

impl Gray {
    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.load_tree(cx);
        let conv = self.conv_at(0);
        let (key, cwd, turn) = (conv.key, conv.cwd.clone(), self.review.turn);
        let tree = conv.tree.clone();
        self.branch = git::branch(&cwd);
        let task = cx.background_executor().spawn(async move {
            let text = match (turn, tree) {
                (true, None) => String::new(),
                (true, tree) => git::diff(&cwd, tree.as_deref()),
                (false, _) => git::diff(&cwd, None),
            };
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            let files = DiffFile::parse(&text).unwrap_or_default();
            (hasher.finish(), files)
        });
        cx.spawn(async move |this, cx| {
            let (seen, files) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.talks[0].key != key || this.review.turn != turn {
                    return;
                }
                this.branch = git::branch(&this.conv_at(0).cwd);
                cx.notify();
                if this.review.open() {
                    this.review.stale = true;
                    return;
                }
                let none = files.is_empty();
                this.review.none = none.then(|| (key, turn, this.conv_at(0).cwd.clone()));
                if this.review.seen == Some(seen) && this.changes.is_some() {
                    return;
                }
                this.review.seen = Some(seen);
                this.stats = files
                    .iter()
                    .fold((0, 0), |(a, d), f| (a + f.additions(), d + f.deletions()));
                match (&this.changes, files.is_empty()) {
                    (_, true) => this.changes = None,
                    (Some(state), _) => state.update(cx, |s, cx| s.set_files(files, cx)),
                    (None, _) => {
                        this.review.sub = None;
                        this.changes = Some(cx.new(|cx| DiffState::new(files, cx)));
                    }
                }
                this.snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn no_changes(&self) -> &'static str {
        let conv = self.conv_at(0);
        let answered = self.review.none.as_ref().is_some_and(|(key, turn, cwd)| {
            *key == conv.key && *turn == self.review.turn && *cwd == conv.cwd
        });
        if answered { "No changes" } else { "" }
    }

    fn scope(&mut self, turn: bool, cx: &mut Context<Self>) {
        if self.review.turn != turn {
            self.keep_note(cx);
            self.review.turn = turn;
            self.refresh_changes(cx);
            cx.notify();
        }
    }

    fn open_note(&mut self, range: DiffLineRange, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.changes.clone() else {
            return;
        };
        self.keep_note(cx);
        let found = state.update(cx, |state, cx| {
            state.set_selected_lines(Some(range), cx);
            Some((state.selected_lines()?, state.selected_text(cx)))
        });
        let Some((range, quote)) = found else { return };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Comment")
        });
        let _sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = ev {
                this.keep_note(cx);
                this.close_note(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.review.draft = Some(Draft {
            range,
            quote,
            input,
            _sub,
        });
        self.sync(cx);
    }

    pub fn keep_note(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.review.draft.take() else {
            return;
        };
        if let Some(state) = &self.changes {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        let text = draft.input.read(cx).value().trim().to_string();
        let key = self.talks[0].key;
        let Some(conv) = self.by_key(key).filter(|_| !text.is_empty()) else {
            return;
        };
        let near = draft.range.path().to_string();
        let path = git::top(&conv.cwd)
            .filter(|top| *top != conv.cwd)
            .map(|top| top.join(&near))
            .map(|full| full.strip_prefix(&conv.cwd).unwrap_or(&full).to_path_buf())
            .map_or(near, |p| p.display().to_string());
        conv.notes.push(Note {
            path,
            lines: lines(&draft.range),
            quote: draft.quote,
            text,
        });
    }

    pub fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review.draft = None;
        if let Some(state) = &self.changes {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        if std::mem::take(&mut self.review.stale) {
            self.refresh_changes(cx);
        }
        self.refocus(window, cx);
        self.sync(cx);
    }

    pub fn changes_title(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let tab = |id: &'static str, title: &'static str, turn: bool, cx: &mut Context<Self>| {
            let on = self.review.turn == turn;
            div()
                .id(id)
                .flex_none()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { ink.text } else { ink.mute })
                .hover(|s| s.text_color(ink.text))
                .child(title)
                .on_click(cx.listener(move |this, _, _, cx| this.scope(turn, cx)))
        };
        h_flex()
            .min_w_0()
            .gap(px(14.))
            .child(tab("scope-all", "Uncommitted", false, cx))
            .child(tab("scope-turn", "This turn", true, cx))
            .when(self.changes.is_some(), |s| {
                s.child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(ink.add)
                                .child(format!("+{}", self.stats.0)),
                        )
                        .child(
                            div()
                                .text_color(ink.del)
                                .child(format!("−{}", self.stats.1)),
                        ),
                )
            })
    }

    pub fn changes_body(
        &mut self,
        state: Entity<DiffState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        if self.review.sub.is_none() {
            self.review.sub =
                Some(
                    cx.subscribe_in(&state, window, |this, _, ev: &DiffEvent, window, cx| {
                        if let DiffEvent::SelectionEnded(range) = ev {
                            this.open_note(range.clone(), window, cx);
                        }
                    }),
                );
        }
        let (me, hovering) = (cx.weak_entity(), cx.weak_entity());
        let draft = self.review.draft.as_ref();
        let input = draft.map(|d| d.input.clone());
        let place = draft.map(|d| {
            let range = &d.range;
            let end = DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
            DiffAnnotation::line("note", end)
        });
        let size = ink.size(14.);
        let diff = Diff::new(&state)
            .soft_wrap(true)
            .hunk_separator(DiffHunkSeparator::Simple)
            .border_0()
            .bg(transparent_black())
            .on_line_click(move |at, _, window, cx| {
                let range = between(at, at);
                let _ = me.update(cx, |this, cx| this.open_note(range, window, cx));
            })
            .on_line_hover(move |at, _, cx| {
                if let Some(at) = at {
                    let _ = hovering.update(cx, |this, _| this.review.over = Some(at.clone()));
                }
            })
            .annotations(place)
            .render_annotation(move |_, _, _| {
                div().children(
                    input
                        .as_ref()
                        .map(|i| Textarea::new(i).appearance(false).text_size(size)),
                )
            });
        div()
            .flex_1()
            .min_h_0()
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _, _| {
                let left = ev.button == MouseButton::Left;
                this.review.from = this.review.over.clone().filter(|_| left);
            }))
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| {
                let (Some(from), Some(to)) = (this.review.from.take(), &this.review.over) else {
                    return;
                };
                let gutter = this
                    .changes
                    .as_ref()
                    .is_some_and(|s| s.read(cx).selected_lines().is_some());
                if !gutter && from != *to && from.path() == to.path() {
                    let range = between(&from, to);
                    this.open_note(range, window, cx);
                }
            }))
            .child(diff)
            .into_any_element()
    }

    pub fn notes(&self, side: usize, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let notes = &self.conv_at(side).notes;
        if notes.is_empty() {
            return None;
        }
        let row = h_flex().flex_wrap().gap(px(6.)).px(px(14.)).pt(px(12.));
        Some(row.children(notes.iter().enumerate().map(|(i, note)| {
            let name = Path::new(&note.path).file_name().unwrap_or_default();
            h_flex()
                .h(ink.row(28.))
                .max_w(px(320.))
                .min_w_0()
                .pl(px(10.))
                .pr(px(4.))
                .gap(px(6.))
                .rounded(ink.round)
                .bg(ink.pick)
                .text_size(ink.size(13.))
                .child(div().flex_none().text_color(ink.mute).child(format!(
                    "{}, {}",
                    name.to_string_lossy(),
                    note.lines
                )))
                .child(div().min_w_0().truncate().child(note.text.clone()))
                .child(
                    Button::new(("unnote", i))
                        .ghost()
                        .xsmall()
                        .icon(GIcon::Close)
                        .tooltip("Remove")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.at = side;
                            this.conv_mut().notes.remove(i);
                            this.sync(cx);
                        })),
                )
        })))
    }
}

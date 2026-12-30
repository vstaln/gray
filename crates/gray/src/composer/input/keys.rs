use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::Tui;
use crate::keymap::{Action, Binding};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyOutcome {
    Edited,

    Ignored,

    Submit,

    Clear,

    Exit,

    Interrupt,

    Command(String),

    InlineCommand(String),

    OpenEditor,

    Scroll,
}

pub(crate) fn dispatch(tui: &mut Tui, ev: &KeyEvent) -> KeyOutcome {
    if ev.code == KeyCode::PageUp && ev.modifiers.is_empty() && tui.search.is_none() {
        return KeyOutcome::Scroll;
    }
    let bindings = crate::keymap::resolve_event(ev);
    if tui.search.is_none()
        && let Some(out) = super::plugin_key::dispatch(tui, ev)
    {
        return out;
    }
    dispatch_bindings(tui, ev, &bindings)
}

pub(crate) fn dispatch_bindings(tui: &mut Tui, ev: &KeyEvent, bindings: &[Binding]) -> KeyOutcome {
    tui.action.cancel_auto();
    if tui.search.is_some()
        && let Some(out) = dispatch_in_search(tui, ev, bindings)
    {
        return out;
    }
    if bindings.is_empty() && tui.plugin_action_key(ev) {
        return KeyOutcome::Edited;
    }
    for b in bindings {
        match b {
            Binding::Command(cmd) => return KeyOutcome::Command(cmd.clone()),
            Binding::Action(a) => {
                if let Some(out) = apply(tui, *a) {
                    return out;
                }
            }
        }
    }

    if let KeyCode::Char(c) = ev.code
        && !ev
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        tui.textarea.insert_str(&c.to_string());
        tui.history_idx = None;
        tui.sel = 0;
        return KeyOutcome::Edited;
    }
    KeyOutcome::Ignored
}

pub(super) fn apply(tui: &mut Tui, a: Action) -> Option<KeyOutcome> {
    use KeyOutcome::*;
    let popup = !tui.matches.is_empty();
    let multi = tui.matches.len() > 1;
    let edited = Some(Edited);
    match a {
        Action::SelectUp => {
            if !multi {
                return None;
            }
            tui.sel = tui.sel.saturating_sub(1);
            edited
        }
        Action::SelectDown => {
            if !multi {
                return None;
            }
            tui.sel = (tui.sel + 1).min(tui.matches.len().saturating_sub(1));
            edited
        }
        Action::SelectCancel => {
            if tui.action.cancel() {
                return edited;
            }
            if !popup {
                return None;
            }
            mute_completion(tui);
            edited
        }
        Action::Tab => {
            if super::mention::accept(tui) {
                return edited;
            }
            let (name, _) = tui.matches.get(tui.sel)?.clone();
            let cur = tui.textarea.text();
            if let Some(mut range) = super::inline_slash(cur, tui.textarea.cursor()) {
                let typed = &cur[range.clone()];
                let command = format!("/{name}");
                if !name.contains(' ')
                    && (typed.eq_ignore_ascii_case(&command)
                        || crate::repl::commands::resolve(typed).is_some_and(|d| d.name == name))
                {
                    if cur[range.end..].starts_with(' ') {
                        range.end += 1;
                    } else if range.end == cur.len() && cur[..range.start].ends_with(' ') {
                        range.start -= 1;
                    }
                    tui.textarea.replace_range(range, "");
                    tui.history_idx = None;
                    return Some(InlineCommand(command));
                }
            }
            fill_completion(tui, &name);
            edited
        }
        Action::Clear => Some(Clear),
        Action::Exit => (!super::has_draft(tui)).then_some(Exit),
        Action::Interrupt => {
            if tui.action.cancel() {
                return edited;
            }
            if !tui.is_task_running && !tui.matches.is_empty() {
                mute_completion(tui);
                return edited;
            }
            Some(Interrupt)
        }
        Action::PasteClipboard => {
            super::paste_from_system_clipboard(tui);
            tui.sel = 0;
            edited
        }
        Action::NewLine => {
            tui.textarea.insert_str("\n");
            edited
        }
        Action::Submit => {
            if super::mention::accept(tui) {
                return edited;
            }
            let cur = tui.textarea.text();
            if let Some(range) = super::inline_slash(cur, tui.textarea.cursor()) {
                let before_cursor = &cur[range.start..tui.textarea.cursor()];
                if let Some((_, arg)) = before_cursor.split_once(char::is_whitespace)
                    && (!arg.is_empty() || tui.sel > 0)
                    && let Some((name, _)) = tui.matches.get(tui.sel).cloned()
                {
                    let typed = &cur[range.clone()];
                    let word = typed.split_whitespace().next().unwrap_or(typed);
                    let exact = tui
                        .matches
                        .iter()
                        .any(|(n, _)| n == word.trim_start_matches('/'));
                    if !exact && !typed.eq_ignore_ascii_case(&format!("/{name}")) {
                        fill_completion(tui, &name);
                        return edited;
                    }
                }
                return Some(Submit);
            }
            if let Some((name, _)) = tui.matches.get(tui.sel).cloned() {
                let trimmed = cur.trim_start();
                let word = trimmed.split_whitespace().next().unwrap_or("");
                let typed = word.trim_start_matches('/');
                let alias = crate::repl::commands::REGISTRY
                    .iter()
                    .any(|d| d.name == name && d.aliases.contains(&typed));
                let exact = tui.matches.iter().any(|(n, _)| n == typed);
                if !alias && !exact && word != format!("/{name}") {
                    fill_completion(tui, &name);
                    return edited;
                }
            }
            Some(Submit)
        }
        Action::HistoryPrevious => {
            history_prev(tui);
            edited
        }
        Action::HistoryNext => {
            history_next(tui);
            edited
        }
        Action::HistorySearch => {
            enter_search(tui);
            edited
        }
        Action::CursorUp => {
            if tui.is_task_running && tui.textarea.is_empty() && !tui.queued_inputs.is_empty() {
                unqueue_latest(tui);
            } else if !super::move_row(tui, false) {
                if tui.history.is_empty() {
                    tui.textarea.set_cursor(0);
                } else {
                    history_prev(tui);
                }
            }
            edited
        }
        Action::CursorDown => {
            if !super::move_row(tui, true) {
                if tui.history_idx.is_some() {
                    history_next(tui);
                } else {
                    tui.textarea.move_to_end();
                }
            }
            edited
        }
        Action::CursorLeft => {
            tui.textarea.move_left();
            edited
        }
        Action::CursorRight => {
            tui.textarea.move_right();
            edited
        }
        Action::CursorWordLeft => {
            tui.textarea.move_word_left();
            edited
        }
        Action::CursorWordRight => {
            tui.textarea.move_word_right();
            edited
        }
        Action::CursorLineStart => {
            let p = line_start(tui.textarea.text(), tui.textarea.cursor());
            tui.textarea.set_cursor(p);
            edited
        }
        Action::CursorLineEnd => {
            let p = line_end(tui.textarea.text(), tui.textarea.cursor());
            tui.textarea.set_cursor(p);
            edited
        }
        Action::DeleteCharBackward => edit(tui, |t| t.textarea.delete_backward()),
        Action::DeleteCharForward => edit(tui, |t| t.textarea.delete_forward()),
        Action::DeleteWordBackward => kill(tui, |t| t.textarea.delete_word_backward()),
        Action::DeleteWordForward => kill(tui, |t| t.textarea.delete_word_forward()),
        Action::DeleteToLineStart => kill(tui, |t| {
            let cur = t.textarea.cursor();
            let start = line_start(t.textarea.text(), cur);

            let start = if start == cur && cur > 0 {
                cur - 1
            } else {
                start
            };
            t.textarea.replace_range(start..cur, "");
        }),
        Action::DeleteToLineEnd => kill(tui, |t| {
            let cur = t.textarea.cursor();
            let end = line_end(t.textarea.text(), cur);
            let end = if end == cur && cur < t.textarea.text().len() {
                cur + 1
            } else {
                end
            };
            t.textarea.replace_range(cur..end, "");
        }),
        Action::OpenEditor => (!tui.is_task_running).then_some(OpenEditor),
        Action::Yank => yank_killed(tui),
        Action::Undo => {
            if !tui.textarea.undo() {
                return None;
            }
            tui.history_idx = None;
            tui.sel = 0;
            edited
        }
    }
}

fn kill(tui: &mut Tui, f: impl FnOnce(&mut Tui)) -> Option<KeyOutcome> {
    let before = tui.textarea.text().to_string();
    f(tui);
    let after = tui.textarea.text();
    if after.len() < before.len() {
        let mut prefix = 0;
        let (b, a) = (before.as_bytes(), after.as_bytes());
        while prefix < a.len() && b[prefix] == a[prefix] {
            prefix += 1;
        }
        while prefix > 0 && !before.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let mut suffix = 0;
        while suffix < a.len() - prefix && b[b.len() - 1 - suffix] == a[a.len() - 1 - suffix] {
            suffix += 1;
        }
        let mut end = before.len() - suffix;
        while end < before.len() && !before.is_char_boundary(end) {
            end += 1;
        }
        if prefix < end {
            tui.killed_draft = Some(super::super::KilledDraft {
                text: before[prefix..end].to_string(),
                pending_pastes: Vec::new(),
                attachments: Vec::new(),
            });
        }
    }
    super::attach::sync_attachment_markers(tui);
    tui.sel = 0;
    Some(KeyOutcome::Edited)
}

fn yank_killed(tui: &mut Tui) -> Option<KeyOutcome> {
    let killed = tui.killed_draft.take()?;
    tui.hint = None;
    tui.history_idx = None;
    if tui.textarea.is_empty() {
        restore_draft(tui, killed);
    } else {
        tui.textarea.insert_str(&killed.text);
        tui.pending_pastes.extend(killed.pending_pastes);
        for path in killed.attachments {
            if !tui.attachments.contains(&path) {
                tui.attachments.push(path);
            }
        }
    }
    super::attach::sync_attachment_markers(tui);
    tui.sel = 0;
    Some(KeyOutcome::Edited)
}

fn edit(tui: &mut Tui, f: impl FnOnce(&mut Tui)) -> Option<KeyOutcome> {
    f(tui);
    super::attach::sync_attachment_markers(tui);
    tui.sel = 0;
    Some(KeyOutcome::Edited)
}

fn fill_completion(tui: &mut Tui, name: &str) {
    let fill = crate::repl::completion_fill(name);
    let cur = tui.textarea.text();
    if let Some(range) = super::inline_slash(cur, tui.textarea.cursor()) {
        let replacement =
            if name.contains(' ') && !cur[range.end..].starts_with(char::is_whitespace) {
                fill.as_str()
            } else {
                fill.trim_end()
            };
        tui.textarea.replace_range(range, replacement);
        tui.history_idx = None;
    } else {
        tui.textarea.set_text(&fill);
        tui.textarea.move_to_end();
    }
}

fn snapshot_draft(tui: &Tui) -> super::super::KilledDraft {
    super::super::KilledDraft {
        text: tui.textarea.text().to_string(),
        pending_pastes: tui.pending_pastes.clone(),
        attachments: tui.attachments.clone(),
    }
}

fn restore_draft(tui: &mut Tui, draft: super::super::KilledDraft) {
    tui.textarea.set_text(&draft.text);
    tui.pending_pastes = draft.pending_pastes;
    tui.attachments = draft.attachments;
    super::attach::restore_attachment_chips(tui);
    for (placeholder, _) in &tui.pending_pastes {
        for (start, _) in draft.text.match_indices(placeholder) {
            tui.textarea.mark_element(start..start + placeholder.len());
        }
    }
    tui.textarea.move_to_end();
}

fn restore_history(tui: &mut Tui, idx: usize) {
    let entry = tui.history[idx].clone();
    restore_draft(
        tui,
        super::super::KilledDraft {
            text: entry.text,
            attachments: entry.attachments,
            pending_pastes: Vec::new(),
        },
    );
}

fn unqueue_latest(tui: &mut Tui) {
    let Some((text, attachments)) = tui.queued_inputs.pop_back() else {
        return;
    };
    tui.textarea.set_text(&text);
    tui.textarea.move_to_end();
    tui.attachments.extend(attachments);
    tui.history_idx = None;
    mute_completion(tui);
}

fn mute_completion(tui: &mut Tui) {
    tui.matches.clear();
    tui.sel = 0;
    tui.muted_text = Some(tui.textarea.text().to_string());
}

fn history_prev(tui: &mut Tui) {
    if tui.history.is_empty() {
        return;
    }
    if tui.history_idx.is_none() {
        tui.draft = snapshot_draft(tui);
        tui.history_idx = Some(tui.history.len());
    }
    if let Some(idx) = tui.history_idx
        && idx > 0
    {
        tui.history_idx = Some(idx - 1);
        restore_history(tui, idx - 1);
        super::move_to_first_row_end(tui);
        mute_completion(tui);
    }
}

fn history_next(tui: &mut Tui) {
    let Some(idx) = tui.history_idx else {
        return;
    };
    if idx + 1 >= tui.history.len() {
        let draft = std::mem::take(&mut tui.draft);
        restore_draft(tui, draft);
        tui.history_idx = None;
    } else {
        tui.history_idx = Some(idx + 1);
        restore_history(tui, idx + 1);
        mute_completion(tui);
    }
}

fn enter_search(tui: &mut Tui) {
    if tui.search.is_some() {
        return;
    }
    let saved = snapshot_draft(tui);
    let saved_cursor = tui.textarea.cursor();
    tui.search = Some(super::super::HistSearch {
        query: String::new(),
        saved,
        saved_cursor,
        idx: None,
    });
    tui.matches.clear();
    tui.sel = 0;
    tui.history_idx = None;
    search_newest(tui);
}

fn accept_search(tui: &mut Tui) {
    tui.search = None;
}

fn cancel_search(tui: &mut Tui) {
    let Some(s) = tui.search.take() else {
        return;
    };
    restore_draft(tui, s.saved);
    tui.textarea.set_cursor(s.saved_cursor);
}

fn set_match(tui: &mut Tui, idx: Option<usize>) {
    let Some(s) = &mut tui.search else {
        return;
    };
    s.idx = idx;
    if let Some(i) = idx {
        restore_history(tui, i);
    } else {
        let draft = s.saved.clone();
        restore_draft(tui, draft);
    }
}

fn history_matches(text: &str, query: &str) -> bool {
    if query.chars().any(char::is_uppercase) {
        text.contains(query)
    } else {
        text.to_lowercase().contains(query)
    }
}

fn search_newest(tui: &mut Tui) {
    let Some(s) = &tui.search else {
        return;
    };
    let q = s.query.clone();
    let idx = tui
        .history
        .iter()
        .rposition(|h| history_matches(&h.text, &q));
    set_match(tui, idx);
}

fn search_older(tui: &mut Tui) {
    let Some(s) = &tui.search else {
        return;
    };
    let q = s.query.clone();
    let start = s.idx.unwrap_or(tui.history.len());
    if let Some(i) = tui.history[..start]
        .iter()
        .rposition(|h| history_matches(&h.text, &q))
    {
        set_match(tui, Some(i));
    }
}

fn search_newer(tui: &mut Tui) {
    let Some(s) = &tui.search else {
        return;
    };
    let Some(cur) = s.idx else {
        return;
    };
    let q = s.query.clone();
    let idx = tui.history[cur + 1..]
        .iter()
        .position(|h| history_matches(&h.text, &q))
        .map(|o| cur + 1 + o);
    if let Some(i) = idx {
        set_match(tui, Some(i));
    }
}

fn dispatch_in_search(tui: &mut Tui, ev: &KeyEvent, bindings: &[Binding]) -> Option<KeyOutcome> {
    if let Some(b) = bindings.first() {
        match b {
            Binding::Command(_) => {
                accept_search(tui);
                return None;
            }
            Binding::Action(a) => match a {
                Action::SelectCancel | Action::Interrupt | Action::Clear => {
                    cancel_search(tui);
                    return Some(KeyOutcome::Edited);
                }
                Action::Submit | Action::NewLine => {
                    accept_search(tui);
                    return Some(KeyOutcome::Edited);
                }
                Action::HistorySearch
                | Action::SelectUp
                | Action::HistoryPrevious
                | Action::CursorUp => {
                    search_older(tui);
                    return Some(KeyOutcome::Edited);
                }
                Action::SelectDown | Action::HistoryNext | Action::CursorDown => {
                    search_newer(tui);
                    return Some(KeyOutcome::Edited);
                }
                Action::DeleteCharBackward => {
                    if let Some(s) = &mut tui.search {
                        s.query.pop();
                    }
                    search_newest(tui);
                    return Some(KeyOutcome::Edited);
                }
                Action::DeleteWordBackward => {
                    if let Some(s) = &mut tui.search {
                        let q = &mut s.query;
                        while q.chars().last().is_some_and(|c| c.is_whitespace()) {
                            q.pop();
                        }
                        while q.chars().last().is_some_and(|c| !c.is_whitespace()) {
                            q.pop();
                        }
                    }
                    search_newest(tui);
                    return Some(KeyOutcome::Edited);
                }
                _ => {
                    accept_search(tui);
                    return None;
                }
            },
        }
    }
    if let KeyCode::Char(c) = ev.code
        && !ev
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        && let Some(s) = &mut tui.search
    {
        s.query.push(c);
        search_newest(tui);
        return Some(KeyOutcome::Edited);
    }
    accept_search(tui);
    None
}

pub(crate) fn line_start(text: &str, cur: usize) -> usize {
    let cur = cur.min(text.len());
    text[..cur].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

pub(crate) fn line_end(text: &str, cur: usize) -> usize {
    let cur = cur.min(text.len());
    text[cur..]
        .find('\n')
        .map(|i| i + cur)
        .unwrap_or(text.len())
}

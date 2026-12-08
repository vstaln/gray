use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::Tui;

mod attach;
mod clipboard;
pub(crate) mod keys;
mod plugin_key;

use keys::KeyOutcome;

pub(crate) use attach::{attachments_ready, try_attach_clipboard_image, try_attach_image_paste};
pub(crate) use clipboard::paste_from_system_clipboard;

#[cfg(unix)]
fn fd_dead(fd: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };

    let r = unsafe { libc::poll(&mut pfd, 1, 0) };
    r > 0 && pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
}

#[cfg(unix)]
pub(crate) fn stdin_gone() -> bool {
    fd_dead(libc::STDIN_FILENO)
}

#[cfg(not(unix))]
pub(crate) fn stdin_gone() -> bool {
    false
}

/// A single `poll` sample can flash POLLERR/POLLNVAL transiently (fd churn
/// around terminal handoffs); only treat the tty as dead when the flags
/// persist. ~250ms is still far faster than the EIO spin this prevents.
#[cfg(unix)]
fn fd_dead_confirmed(fd: i32) -> bool {
    for _ in 0..3 {
        if !fd_dead(fd) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    true
}

#[cfg(unix)]
pub(crate) fn stdin_gone_confirmed() -> bool {
    fd_dead_confirmed(libc::STDIN_FILENO)
}

#[cfg(not(unix))]
pub(crate) fn stdin_gone_confirmed() -> bool {
    stdin_gone()
}

pub(crate) fn watch_dead_stdin() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) || !std::io::IsTerminal::is_terminal(&std::io::stdin())
    {
        return;
    }
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if stdin_gone_confirmed() {
                log::warn!("stdin watchdog: tty reads dead persistently — raising SIGHUP");
                #[cfg(unix)]
                unsafe {
                    libc::raise(libc::SIGHUP)
                };
                std::thread::sleep(Duration::from_secs(2));
                log::error!("stdin watchdog: hangup policy did not exit — hard exit 129");
                std::process::exit(129);
            }
        }
    });
}

pub(crate) fn handle_paste(tui: &mut Tui, pasted: String) -> bool {
    let pasted = strip_escape_sequences(&clipboard::normalize_paste(&pasted));

    if pasted.trim().is_empty() {
        return clipboard::paste_from_system_clipboard(tui);
    }
    if try_attach_image_paste(tui, &pasted) {
        return true;
    }
    let n = pasted.chars().count();
    let line_count = pasted.split('\n').count();

    if line_count > 10 || n > 1000 {
        let max_id = tui
            .pending_pastes
            .iter()
            .filter_map(|(ph, _)| {
                ph.strip_prefix("[paste #")
                    .and_then(|s| s.split([' ', ']']).next())
                    .and_then(|num| num.parse::<usize>().ok())
            })
            .max()
            .unwrap_or(0);
        let id = max_id + 1;
        let placeholder = if line_count > 10 {
            format!("[paste #{id} +{line_count} lines]")
        } else {
            format!("[paste #{id} {n} chars]")
        };
        tui.textarea.insert_element(&placeholder);
        tui.pending_pastes.push((placeholder, pasted));
    } else {
        tui.textarea.insert_str(&pasted);
    }
    let _ = tui.draw();
    true
}

/// True when a just-decoded Esc is the head of an escape sequence — a
/// response fragment or a sequence split across reads — rather than a real
/// keypress: more input is already queued behind it. A genuine Esc arrives
/// alone (Alt+key decodes as a single event, pastes arrive as Event::Paste,
/// and nobody types within ~2ms of Esc). Drains the queued tail so the
/// fragment can't reach bindings or the textarea.
pub(crate) fn esc_is_sequence_head() -> bool {
    use crossterm::event::{Event, KeyEventKind};
    // A key's own release is not a tail: Windows console input (and kitty's
    // release reporting) queues it right behind every real Esc press.
    let is_tail = |ev: std::io::Result<Event>| !matches!(ev, Ok(Event::Key(k)) if k.kind == KeyEventKind::Release);
    if !matches!(crossterm::event::poll(Duration::from_millis(2)), Ok(true)) {
        return false;
    }
    let mut tail = false;
    for _ in 0..64 {
        match crossterm::event::poll(Duration::from_millis(0)) {
            Ok(true) => tail |= is_tail(crossterm::event::read()),
            _ => break,
        }
    }
    if !tail {
        return false;
    }
    let _ = crossterm::event::poll(Duration::from_millis(2));
    while matches!(crossterm::event::poll(Duration::from_millis(0)), Ok(true)) {
        let _ = crossterm::event::read();
    }
    true
}

pub(crate) fn has_draft(tui: &Tui) -> bool {
    !tui.textarea.is_empty() || !tui.attachments.is_empty() || !tui.pending_pastes.is_empty()
}

pub(crate) fn clear_draft(tui: &mut Tui) {
    if has_draft(tui) {
        tui.killed_draft = Some(super::KilledDraft {
            text: tui.textarea.text().to_string(),
            pending_pastes: std::mem::take(&mut tui.pending_pastes),
            attachments: std::mem::take(&mut tui.attachments),
        });
        tui.set_hint("draft cleared — ctrl-y to yank back");
    }
    tui.textarea.set_text("");
    tui.attachments.clear();
    tui.pending_pastes.clear();
    tui.history_idx = None;
    tui.sel = 0;
    tui.matches.clear();
    tui.muted_text = None;
    tui.search = None;
}

/// A lone ctrl-c/ctrl-d on an empty composer used to quit outright. Arm
/// instead: show a "<key> again to quit" hint and exit only on a second
/// press of the same key inside this window; a later press re-arms.
const QUIT_ARM_WINDOW: Duration = Duration::from_millis(1500);

type QuitArm = Option<(std::time::Instant, crate::keymap::Chord)>;

/// True when `ev` is a fresh press of the armed quit key inside the
/// window. Held-key Repeat events never count as the second press.
fn quit_armed(arm: QuitArm, ev: &crossterm::event::KeyEvent) -> bool {
    if ev.kind != crossterm::event::KeyEventKind::Press {
        return false;
    }
    match arm {
        Some((at, chord)) if at.elapsed() < QUIT_ARM_WINDOW => {
            crate::keymap::Chord::from_event(ev) == Some(chord)
        }
        _ => false,
    }
}

/// First (or stale-window) press of a quit key on the empty composer:
/// arm it and show the "<key> again to quit" hint for the pressed key.
fn arm_quit(tui: &mut Tui, arm: &mut QuitArm, ev: &crossterm::event::KeyEvent) {
    *arm = match ev.kind {
        crossterm::event::KeyEventKind::Press => {
            crate::keymap::Chord::from_event(ev).map(|c| (std::time::Instant::now(), c))
        }
        _ => None,
    };
    let label = crate::keymap::Chord::from_event(ev)
        .map(|c| c.display().replace('+', "-"))
        .unwrap_or_else(|| "same key".to_string());
    let hint = format!("{label} again to quit");
    if !tail_line_is(tui, &hint) {
        tui.push_dim(hint);
    }
}

/// Newest transcript entry already reads `text`, so stacking another
/// identical hint line would add nothing.
fn tail_line_is(tui: &Tui, text: &str) -> bool {
    match tui.history_entries.last() {
        Some(crate::composer::TranscriptEntry::StyledLines { lines, .. }) => {
            lines.len() == 1
                && lines[0]
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
                    == text
        }
        _ => false,
    }
}

fn is_inline_slash_name(name: &str) -> bool {
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn inline_slash(text: &str, cursor: usize) -> Option<std::ops::Range<usize>> {
    if text.trim_start().starts_with('/') {
        return None;
    }
    let cursor = cursor.min(text.len());
    let (ws_idx, ws_char) = text[..cursor]
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())?;
    let word_start = ws_idx + ws_char.len_utf8();
    let word_end = text[cursor..]
        .find(char::is_whitespace)
        .map_or(text.len(), |i| cursor + i);
    if let Some(name) = text[word_start..word_end].strip_prefix('/') {
        return (word_start < cursor && is_inline_slash_name(name)).then_some(word_start..word_end);
    }
    if !matches!(ws_char, ' ' | '\t') {
        return None;
    }
    let before_ws = &text[..ws_idx];
    let cmd_start = before_ws
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let cmd = before_ws[cmd_start..].strip_prefix('/')?;
    if cmd.is_empty() || !is_inline_slash_name(cmd) {
        return None;
    }
    let end = if word_start == cursor {
        cursor
    } else {
        word_end
    };
    Some(cmd_start..end)
}

/// Recompute the slash-completion popup from the draft. While a history
/// search is live the popup stays closed, and `muted_text` keeps it closed
/// for the exact draft it was dismissed on (esc) until the text changes.
pub(crate) fn sync_completion(tui: &mut Tui, cwd: &Path) {
    let cur_text = tui.textarea.text().to_string();
    if tui.search.is_some() || tui.muted_text.as_deref() == Some(cur_text.as_str()) {
        tui.matches.clear();
        tui.sel = 0;
        return;
    }
    tui.muted_text = None;
    tui.matches = if let Some(range) = inline_slash(&cur_text, tui.textarea.cursor()) {
        let token = &cur_text[range.start..tui.textarea.cursor()];
        let prefix = token[1..].to_ascii_lowercase();
        let mut matches = crate::repl::completion_matches_dyn(token, cwd);
        if !prefix.contains(char::is_whitespace) {
            matches.retain(|(name, _)| {
                name.starts_with(&prefix)
                    || crate::repl::commands::REGISTRY.iter().any(|d| {
                        d.name == name && d.aliases.iter().any(|alias| alias.starts_with(&prefix))
                    })
            });
        }
        matches
    } else {
        crate::repl::completion_matches_dyn(&cur_text, cwd)
    };
    if tui.sel >= tui.matches.len() {
        tui.sel = tui.matches.len().saturating_sub(1);
    }
}

pub(crate) use crate::term_keys::KeyboardEnhancementGuard;

/// The keyboard-enhancement push/pop writes raw escapes to stdout; on this
/// thread they race the composer's draws and a torn `\x1b[>5u` leaks its
/// tail as literal text. Run both under the tui lock.
#[derive(Default)]
struct MouseReport {
    on: bool,
}

impl MouseReport {
    fn set(&mut self, on: bool) {
        use std::io::Write as _;
        if on == self.on {
            return;
        }
        self.on = on;
        let seq: &[u8] = if on {
            b"\x1b[?1000h\x1b[?1006h"
        } else {
            b"\x1b[?1006l\x1b[?1000l"
        };
        let mut out = std::io::stdout();
        let _ = out.write_all(seq);
        let _ = out.flush();
    }
}

impl Drop for MouseReport {
    fn drop(&mut self) {
        self.set(false);
    }
}

pub(crate) struct LockedEnhancement {
    inner: Option<crate::term_keys::KeyboardEnhancementGuard>,
    tui: Option<super::SharedTui>,
}

impl LockedEnhancement {
    pub(crate) fn push(tui: Option<super::SharedTui>) -> Self {
        let inner = {
            let _tui = tui
                .as_ref()
                .map(|s| s.lock().unwrap_or_else(|e| e.into_inner()));
            crate::term_keys::KeyboardEnhancementGuard::push()
        };
        Self {
            inner: Some(inner),
            tui,
        }
    }
}

impl Drop for LockedEnhancement {
    fn drop(&mut self) {
        let _tui = self
            .tui
            .as_ref()
            .map(|s| s.lock().unwrap_or_else(|e| e.into_inner()));
        drop(self.inner.take());
    }
}

pub(crate) fn strip_escape_sequences(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                while let Some(&c) = chars.peek() {
                    chars.next();
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }

            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

pub(crate) fn read_line(
    shared: &super::SharedTui,
) -> anyhow::Result<Option<(String, Vec<PathBuf>)>> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll, read};

    {
        let mut _tui = shared.lock().unwrap_or_else(|e| e.into_inner());
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::EnableBracketedPaste,
            crossterm::event::EnableFocusChange
        );
        crossterm::terminal::enable_raw_mode()?;
        crossterm::execute!(std::io::stdout(), crossterm::cursor::Show)?;
    }
    let _keyboard_enhancement = LockedEnhancement::push(Some(shared.clone()));

    watch_dead_stdin();
    let mut needs_draw = true;
    let mut quit_arm: QuitArm = None;
    let mut mouse = MouseReport::default();
    let mut wheel_off = false;
    loop {
        if stdin_gone_confirmed() {
            return Ok(None);
        }

        let timeout = {
            let mut guard = shared.lock().expect("tui lock");
            let tui: &mut super::Tui = &mut guard;
            if tui.ask_modal.is_some() || tui.modal_open {
                mouse.set(false);
                drop(guard);
                std::thread::sleep(Duration::from_millis(30));
                needs_draw = true;
                continue;
            }
            if let Some((cols, deadline)) = tui.pending_resize
                && std::time::Instant::now() >= deadline
            {
                tui.pending_resize = None;
                let (live_cols, live_rows) =
                    crossterm::terminal::size().unwrap_or((cols, tui.last_height));
                if live_cols != tui.last_width || live_rows != tui.last_height {
                    tui.reflow_on_resize(live_cols);
                    needs_draw = false;
                }
            }

            if needs_draw {
                let cwd = std::path::PathBuf::from(&tui.cwd);
                sync_completion(tui, &cwd);
                tui.draw()?;
                needs_draw = false;
            }
            mouse.set(!wheel_off && (!tui.strip_hits.is_empty() || !tui.popup_hits.is_empty()));

            let base = if tui.action_running() {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(250)
            };
            tui.pending_resize.map_or(base, |(_, deadline)| {
                deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .min(base)
            })
        };

        if !poll(timeout)? {
            let tick = {
                let mut guard = shared.lock().expect("tui lock");
                let tick = guard.action_tick();
                if tick.submit {
                    if let Some(sub) = try_submit(&mut guard) {
                        guard.action.clear_error();
                        return Ok(Some(sub));
                    }
                    needs_draw = true;
                }
                tick
            };
            if tick.running {
                needs_draw = true;
            }
            if crate::host::wake_requested() {
                return Ok(Some((String::new(), Vec::new())));
            }
            continue;
        }
        needs_draw = true;

        let mut guard = shared.lock().expect("tui lock");
        let tui: &mut super::Tui = &mut guard;
        let ev = read()?;
        if matches!(&ev, Event::Mouse(m) if is_wheel(m)) {
            wheel_off = true;
            mouse.set(false);
            needs_draw = false;
            continue;
        }
        if matches!(&ev, Event::Key(k) if k.kind != KeyEventKind::Release) {
            wheel_off = false;
        }
        if let Event::FocusGained | Event::FocusLost = ev {
            crate::presence::focus(matches!(ev, Event::FocusGained), tui.is_task_running);
            continue;
        }
        if match &ev {
            Event::Key(key) => key.kind != KeyEventKind::Release,
            Event::Paste(_) => true,
            _ => false,
        } {
            crate::presence::activity();
        }
        // Typing during the band fade-in lands it at once.
        tui.home_reveal = None;
        if tui.intro_started.is_some() {
            tui.end_intro();
            let swallow = match ev {
                Event::Key(key) => {
                    matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' '))
                        || key.modifiers.contains(KeyModifiers::CONTROL)
                }
                Event::Resize(..) => true,
                _ => false,
            };
            if swallow {
                continue;
            }
        }
        let ev = match ev {
            Event::Mouse(m) if is_left_down(&m) => match popup_hit(tui, &m) {
                Some(i) => {
                    tui.sel = i;
                    Event::Key(crossterm::event::KeyEvent::new(
                        KeyCode::Enter,
                        KeyModifiers::NONE,
                    ))
                }
                None => Event::Mouse(m),
            },
            ev => ev,
        };
        let accept_key = matches!(&ev, Event::Key(k)
            if k.kind != KeyEventKind::Release
                && matches!(k.code, KeyCode::Tab | KeyCode::Enter)
                && !k
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::SHIFT));
        if accept_key && tui.matches.is_empty() && tui.accept_ghost() {
            continue;
        }
        if matches!(&ev, Event::Key(k) if k.kind != KeyEventKind::Release)
            || matches!(ev, Event::Paste(_))
        {
            crate::ghost::discard();
        }
        match ev {
            Event::Resize(cols, rows) => {
                if cols != tui.last_width || rows != tui.last_height {
                    tui.pending_resize = Some((
                        cols,
                        std::time::Instant::now() + std::time::Duration::from_millis(75),
                    ));
                }
                needs_draw = false;
            }
            Event::Paste(data) => {
                tui.search = None;
                handle_paste(tui, data);
            }
            Event::Mouse(m) => {
                needs_draw = false;
                if !is_left_down(&m) {
                    continue;
                }
                let hit = tui
                    .strip_hits
                    .iter()
                    .find(|(y, x0, x1, _)| m.row == *y && m.column >= *x0 && m.column < *x1)
                    .map(|(_, _, _, cmd)| cmd.clone());
                let Some(cmd) = hit else {
                    if let Some(pos) = input_click_pos(tui, &m) {
                        tui.textarea.set_cursor(pos);
                        quit_arm = None;
                        needs_draw = true;
                    }
                    continue;
                };
                quit_arm = None;
                if tui.is_task_running {
                    tui.queued_inputs.push_back((cmd, Vec::new()));
                    let _ = tui.draw();
                    continue;
                }
                echo_submit(tui, &cmd, &[]);
                return Ok(Some((cmd, Vec::new())));
            }
            Event::Key(ev)
                if ev.kind != KeyEventKind::Release
                    && matches!(ev.code, KeyCode::Esc)
                    && esc_is_sequence_head() =>
            {
                continue;
            }
            Event::Key(ev) if ev.kind == KeyEventKind::Release => tui.plugin_action_key_up(&ev),
            Event::Key(ev) => match keys::dispatch(tui, &ev) {
                KeyOutcome::Edited | KeyOutcome::Ignored => {
                    quit_arm = None;
                }
                KeyOutcome::Clear => {
                    if has_draft(tui) {
                        quit_arm = None;
                        clear_draft(tui);
                        continue;
                    }
                    if quit_armed(quit_arm, &ev) {
                        return Ok(None);
                    }
                    arm_quit(tui, &mut quit_arm, &ev);
                }
                KeyOutcome::Exit => {
                    if quit_armed(quit_arm, &ev) {
                        return Ok(None);
                    }
                    arm_quit(tui, &mut quit_arm, &ev);
                }
                KeyOutcome::Interrupt => {
                    quit_arm = None;
                    clear_draft(tui);
                }
                KeyOutcome::Command(cmd) | KeyOutcome::InlineCommand(cmd) => {
                    quit_arm = None;
                    tui.matches.clear();
                    tui.sel = 0;
                    if tui.is_task_running {
                        tui.queued_inputs.push_back((cmd, Vec::new()));
                        let _ = tui.draw();
                        continue;
                    }
                    echo_submit(tui, &cmd, &[]);
                    return Ok(Some((cmd, Vec::new())));
                }
                KeyOutcome::Submit => {
                    quit_arm = None;
                    if tui.action.stop_to_submit() {
                        continue;
                    }
                    if let Some(sub) = try_submit(tui) {
                        return Ok(Some(sub));
                    }
                }
            },
            _ => {}
        }
    }
}

fn is_wheel(m: &crossterm::event::MouseEvent) -> bool {
    use crossterm::event::MouseEventKind::{ScrollDown, ScrollLeft, ScrollRight, ScrollUp};
    matches!(m.kind, ScrollUp | ScrollDown | ScrollLeft | ScrollRight)
}

fn is_left_down(m: &crossterm::event::MouseEvent) -> bool {
    matches!(
        m.kind,
        crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left)
    )
}

fn popup_hit(tui: &Tui, m: &crossterm::event::MouseEvent) -> Option<usize> {
    tui.popup_hits
        .iter()
        .find(|(y, x0, x1, _)| m.row == *y && m.column >= *x0 && m.column < *x1)
        .map(|(_, _, _, i)| *i)
}

fn input_click_pos(tui: &Tui, m: &crossterm::event::MouseEvent) -> Option<usize> {
    let hit = tui.input_hit?;
    let text = tui.textarea.text();
    if tui.search.is_some() || text.is_empty() || m.row < hit.top || m.row >= hit.top + hit.rows {
        return None;
    }
    let chips = super::draw::attachment_cells(&tui.attachments, text);
    let row = (m.row - hit.top).clamp(1, hit.rows.saturating_sub(2).max(1)) as usize;
    let target = (row, m.column.saturating_sub(hit.x) as usize);
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let at = |pos: usize| {
        let b =
            super::draw::widgets::build_input_box(text, pos, hit.width, None, None, &chips, None);
        (b.cur_row, b.cur_col)
    };
    let idx = bounds.partition_point(|&p| at(p) <= target);
    Some(bounds[idx.saturating_sub(1)])
}

/// First Enter on a cold, expensive cache: keep the draft and say what
/// sending costs; Enter again on the same draft sends. Commands, queued
/// input and empty submits never ask.
fn try_submit(tui: &mut Tui) -> Option<(String, Vec<PathBuf>)> {
    let mut text = tui.textarea.text().to_string();
    for (ph, full) in &tui.pending_pastes {
        text = text.replace(ph, full);
    }
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() && tui.attachments.is_empty() && !tui.allow_empty_submit {
        tui.pending_pastes.clear();
        return None;
    }
    if !attachments_ready(tui, &trimmed) || needs_cold_confirm(tui, &trimmed) {
        return None;
    }
    tui.pending_pastes.clear();
    tui.history_idx = None;
    tui.draft = super::KilledDraft::default();
    let attached: Vec<PathBuf> = std::mem::take(&mut tui.attachments);
    crate::prompt_history::record(&mut tui.history, &trimmed, &attached);
    tui.textarea.set_text("");
    if tui.is_task_running {
        if !crate::tui::sanitize_user_text(&trimmed).trim().is_empty() || !attached.is_empty() {
            tui.queued_inputs
                .push_back((trimmed.clone(), attached.clone()));
        }
        tui.matches.clear();
        tui.sel = 0;
        let _ = tui.draw();
        return None;
    }
    tui.matches.clear();
    tui.sel = 0;

    if trimmed.is_empty() && attached.is_empty() {
        return Some((trimmed, attached));
    }

    echo_submit(tui, &trimmed, &attached);
    Some((trimmed, attached))
}

fn needs_cold_confirm(tui: &mut Tui, text: &str) -> bool {
    if tui.is_task_running || text.is_empty() || text.starts_with('/') {
        tui.cold_confirm_armed = None;
        return false;
    }
    let Some(resend) = tui.cold_resend_to_confirm() else {
        tui.cold_confirm_armed = None;
        return false;
    };
    if tui.cold_confirm_armed.as_deref() == Some(text) {
        tui.cold_confirm_armed = None;
        return false;
    }
    tui.cold_confirm_armed = Some(text.to_string());
    let line = format!("{} · /continue for a fresh chat", resend.confirm_line());
    if !tail_line_is(tui, &line) {
        tui.push_dim(line);
    }
    let _ = tui.draw();
    true
}

fn echo_submit(tui: &mut Tui, text: &str, attached: &[PathBuf]) {
    if !crate::repl::parse_command(text).runs_local() {
        tui.push_user_prompt(text, attached, !text.starts_with('/'));
    }
}

#[cfg(test)]
mod tests {
    use super::inline_slash;

    #[test]
    fn inline_slash_handles_single_and_two_token_skills() {
        assert_eq!(inline_slash("/skills grill", 13), None);
        assert_eq!(inline_slash("help me /sk", 11), Some(8..11));
        assert_eq!(inline_slash("help me /skills ", 16), Some(8..16));
        assert_eq!(inline_slash("help me /skills gr", 18), Some(8..18));
        assert_eq!(
            inline_slash("help me /skills gr| more".replace('|', "").as_str(), 18),
            Some(8..18)
        );
        assert_eq!(inline_slash("help me /skills about", 16), Some(8..16));
        assert_eq!(inline_slash("help me /skills grill-me next", 29), None);
        assert_eq!(inline_slash("help me /skills\ngr", 18), None);
        assert_eq!(inline_slash("line 1\n/skills gr", 17), Some(7..17));
        assert_eq!(inline_slash("check /etc/hosts", 16), None);
        assert_eq!(inline_slash("mention `/skills`", 17), None);
    }
}

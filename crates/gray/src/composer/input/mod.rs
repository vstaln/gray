use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::Tui;

mod attach;
mod clipboard;
pub(crate) mod keys;
pub(crate) mod mention;
mod plugin_key;

use keys::KeyOutcome;

use attach::{attach_image, is_attachable_path};
pub(crate) use attach::{attachments_ready, try_attach_clipboard_image, try_attach_image_paste};
pub(crate) use clipboard::{copy_text, paste_from_system_clipboard};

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
                std::thread::sleep(crate::repl::TURN_DRAIN_TIMEOUT + Duration::from_secs(3));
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
    let line_count = pasted.lines().count();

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

#[derive(Default)]
pub(crate) struct PasteBurst {
    pending: std::collections::VecDeque<crossterm::event::Event>,
    last_burst: Option<std::time::Instant>,
}

impl PasteBurst {
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn next(&mut self) -> std::io::Result<crossterm::event::Event> {
        if let Some(ev) = self.pending.pop_front() {
            return Ok(ev);
        }
        let ev = crossterm::event::read()?;
        match ev {
            crossterm::event::Event::Key(first)
                if first.kind != crossterm::event::KeyEventKind::Release
                    && paste_char(&first).is_some() =>
            {
                self.coalesce(first)
            }
            other => Ok(other),
        }
    }

    fn coalesce(
        &mut self,
        first: crossterm::event::KeyEvent,
    ) -> std::io::Result<crossterm::event::Event> {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, poll, read};
        let first_ch = paste_char(&first).unwrap_or(' ');
        let recent = self
            .last_burst
            .is_some_and(|t| t.elapsed() < Duration::from_millis(50));
        let first_wait = if first_ch == '\n' {
            Duration::from_millis(5)
        } else {
            Duration::ZERO
        };
        if !matches!(poll(first_wait), Ok(true)) {
            if first_ch == '\n' && recent {
                self.last_burst = Some(std::time::Instant::now());
                return Ok(Event::Key(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::SHIFT,
                )));
            }
            return Ok(Event::Key(first));
        }

        let mut buf = String::new();
        buf.push(first_ch);
        let mut raw = Vec::new();
        let mut definite = false;
        let mut saw_nl = first_ch == '\n';
        let mut interior_nl = false;
        let mut trailing = None;

        while matches!(poll(Duration::from_millis(10)), Ok(true)) {
            match read()? {
                Event::Key(k) if k.kind == KeyEventKind::Release => continue,
                Event::Key(k) => {
                    if let Some(ch) = paste_char(&k) {
                        if saw_nl && ch != '\n' {
                            interior_nl = true;
                        }
                        if ch == '\n' {
                            saw_nl = true;
                        }
                        buf.push(ch);
                        raw.push(Event::Key(k));
                    } else {
                        trailing = Some(Event::Key(k));
                        break;
                    }
                }
                Event::Paste(data) => {
                    if saw_nl && !data.is_empty() {
                        interior_nl = true;
                    }
                    if data.contains('\n') || data.contains('\r') {
                        saw_nl = true;
                    }
                    buf.push_str(&data);
                    definite = true;
                }
                other => {
                    trailing = Some(other);
                    break;
                }
            }
            if buf.len() >= 65_536 || raw.len() >= 4096 {
                break;
            }
        }

        if let Some(ev) = trailing {
            self.pending.push_back(ev);
        }
        let is_paste = definite || interior_nl || buf.len() >= 20 || (recent && saw_nl);
        if is_paste {
            self.last_burst = Some(std::time::Instant::now());
            if !buf.trim().is_empty() {
                return Ok(Event::Paste(buf));
            }
            return Ok(Event::Key(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::SHIFT,
            )));
        }
        for ev in raw.into_iter().rev() {
            self.pending.push_front(ev);
        }
        Ok(Event::Key(first))
    }
}

fn paste_char(ev: &crossterm::event::KeyEvent) -> Option<char> {
    use crossterm::event::{KeyCode, KeyModifiers};
    if ev
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return None;
    }
    match ev.code {
        KeyCode::Char(c) => Some(c),
        KeyCode::Tab => Some('\t'),
        KeyCode::Enter => Some('\n'),
        _ => None,
    }
}

pub(crate) fn esc_is_sequence_head() -> bool {
    use crossterm::event::{Event, KeyEventKind};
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
        tui.set_hint("draft cleared — ctrl+y to yank back");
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

const QUIT_ARM_WINDOW: Duration = Duration::from_millis(1500);

type QuitArm = Option<(std::time::Instant, crate::keymap::Chord)>;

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

fn arm_quit(tui: &mut Tui, arm: &mut QuitArm, ev: &crossterm::event::KeyEvent) {
    *arm = match ev.kind {
        crossterm::event::KeyEventKind::Press => {
            crate::keymap::Chord::from_event(ev).map(|c| (std::time::Instant::now(), c))
        }
        _ => None,
    };
    let label = crate::keymap::Chord::from_event(ev)
        .map(|c| c.display())
        .unwrap_or_else(|| "same key".to_string());
    let hint = format!("{label} again to quit");
    tui.set_hint_for(&hint, QUIT_ARM_WINDOW);
}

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

pub(crate) fn sync_completion(tui: &mut Tui, cwd: &Path) {
    let cur_text = tui.textarea.text().to_string();
    if tui.search.is_some() || tui.muted_text.as_deref() == Some(cur_text.as_str()) {
        tui.matches.clear();
        tui.sel = 0;
        return;
    }
    tui.muted_text = None;
    let mention = mention::token(&cur_text, tui.textarea.cursor());
    if mention.is_none() {
        mention::close();
    }
    tui.matches = if let Some(range) = mention {
        mention::matches(&cur_text[range], cwd)
    } else if let Some(range) = inline_slash(&cur_text, tui.textarea.cursor()) {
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
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll};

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
    let mut keyboard_enhancement = Some(LockedEnhancement::push(Some(shared.clone())));

    watch_dead_stdin();
    let mut needs_draw = true;
    let mut quit_arm: QuitArm = None;
    let mut mouse = MouseReport::default();
    let mut wheel_off = false;
    let mut paste_burst = PasteBurst::default();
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
            if tui.settle_resize() {
                needs_draw = false;
            }

            if needs_draw {
                let cwd = std::path::PathBuf::from(&tui.cwd);
                sync_completion(tui, &cwd);
                tui.draw()?;
                needs_draw = false;
            }
            mouse.set(!wheel_off && (!tui.strip_hits.is_empty() || !tui.popup_hits.is_empty()));

            let base = if mention::pending() {
                Duration::from_millis(15)
            } else if tui.action_running() {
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

        if !paste_burst.has_pending() && !poll(timeout)? {
            let mut queued = None;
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
                if !guard.is_task_running
                    && guard.attachments.is_empty()
                    && guard.ask_modal.is_none()
                    && !guard.modal_open
                {
                    queued = guard.queued_inputs.pop_front();
                }
                tick
            };
            if let Some(pair) = queued {
                return Ok(Some(pair));
            }
            if tick.running || mention::take_fresh() {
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
        let ev = paste_burst.next()?;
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
            crate::host::note_user_input();
        }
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
                KeyOutcome::OpenEditor => {
                    quit_arm = None;
                    drop(guard);
                    mouse.set(false);
                    keyboard_enhancement.take();
                    edit_draft_externally(shared);
                    keyboard_enhancement.replace(LockedEnhancement::push(Some(shared.clone())));
                }
                KeyOutcome::Scroll => {
                    quit_arm = None;
                    drop(guard);
                    mouse.set(false);
                    if let Err(e) = crate::repl::with_modal_sync(Some(shared), || {
                        super::scroll_view::run(shared)
                    }) {
                        log::warn!(target: "gray_repl", "transcript scroll: {e}");
                    }
                    needs_draw = true;
                    continue;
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

fn edit_draft_externally(shared: &super::SharedTui) {
    let draft = {
        let tui = shared.lock().expect("tui lock");
        let mut text = tui.textarea.text().to_string();
        for (placeholder, full) in &tui.pending_pastes {
            text = text.replace(placeholder, full);
        }
        text
    };
    let file = tempfile::Builder::new()
        .prefix("gray-draft-")
        .suffix(".md")
        .tempfile()
        .and_then(|file| {
            std::fs::write(file.path(), &draft)?;
            Ok(file.into_temp_path())
        });
    let path = match file {
        Ok(path) => path,
        Err(e) => {
            crate::repl::say_err(Some(shared), &format!("editor error: {e}"));
            return;
        }
    };
    shared.lock().expect("tui lock").set_modal_open(true);
    let edited = crate::repl::maintenance::with_terminal(Some(shared), || {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::DisableBracketedPaste,
            crossterm::event::DisableFocusChange
        );
        let edited = crate::sys_editor::run_external_editor(&path, &draft);
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::EnableBracketedPaste,
            crossterm::event::EnableFocusChange
        );
        edited
    });
    shared.lock().expect("tui lock").set_modal_open(false);
    match edited {
        Ok(Some(text)) => {
            let text = clipboard::normalize_paste(&text);
            let text = text.trim_end_matches('\n');
            let mut tui = shared.lock().expect("tui lock");
            tui.textarea.set_text(text);
            tui.textarea.move_to_end();
            tui.pending_pastes.clear();
            tui.history_idx = None;
            tui.sel = 0;
        }
        Ok(None) => {}
        Err(e) => crate::repl::say_err(Some(shared), &format!("editor error: {e}")),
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
    let row = (m.row - hit.top).clamp(1, hit.rows.saturating_sub(2).max(1)) as usize;
    Some(draft_pos_at(
        tui,
        (row, m.column.saturating_sub(hit.x) as usize),
    ))
}

fn draft_cell(tui: &Tui, pos: usize) -> (usize, usize) {
    let text = tui.textarea.text();
    let width = tui
        .input_hit
        .as_ref()
        .map_or(tui.last_width as usize, |hit| hit.width);
    let chips = super::draw::attachment_cells(&tui.attachments, text);
    let b = super::draw::widgets::build_input_box(text, pos, width, None, None, &chips, None);
    (b.cur_row, b.cur_col)
}

fn draft_pos_at(tui: &Tui, target: (usize, usize)) -> usize {
    let text = tui.textarea.text();
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let idx = bounds.partition_point(|&p| draft_cell(tui, p) <= target);
    bounds[idx.saturating_sub(1)]
}

fn move_row(tui: &mut Tui, down: bool) -> bool {
    let (row, col) = draft_cell(tui, tui.textarea.cursor());
    let edge = if down { tui.textarea.text().len() } else { 0 };
    if row == draft_cell(tui, edge).0 {
        return false;
    }
    let col = tui.textarea.preferred_col().unwrap_or(col);
    let row = if down { row + 1 } else { row - 1 };
    let pos = draft_pos_at(tui, (row, col));
    tui.textarea.move_to_row_pos(pos, col, down);
    true
}

fn move_to_first_row_end(tui: &mut Tui) {
    let (row, _) = draft_cell(tui, 0);
    let pos = draft_pos_at(tui, (row, usize::MAX));
    tui.textarea.set_cursor(pos);
}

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
    let line = format!("{}, or /continue for a fresh chat", resend.confirm_line());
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

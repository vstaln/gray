use super::Tui;

pub(crate) fn normalize_paste(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

pub(crate) fn text_clipboard_candidates() -> Vec<(String, Vec<String>)> {
    #[cfg(target_os = "macos")]
    {
        vec![("pbpaste".to_string(), vec![])]
    }
    #[cfg(target_os = "windows")]
    {
        vec![(
            "powershell.exe".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                "Get-Clipboard".to_string(),
            ],
        )]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut out = vec![
            (
                "wl-paste".to_string(),
                vec![
                    "--no-newline".to_string(),
                    "-t".to_string(),
                    "text/plain".to_string(),
                ],
            ),
            (
                "xclip".to_string(),
                vec![
                    "-selection".to_string(),
                    "clipboard".to_string(),
                    "-o".to_string(),
                ],
            ),
            (
                "xsel".to_string(),
                vec!["--clipboard".to_string(), "--output".to_string()],
            ),
            ("termux-clipboard-get".to_string(), vec![]),
        ];

        if std::env::var_os("WAYLAND_DISPLAY").is_none()
            && let Some(pos) = out.iter().position(|(c, _)| c == "wl-paste")
        {
            let wl = out.remove(pos);
            out.push(wl);
        }
        out
    }
}

pub(crate) fn resolve_in(cmd: &str, paths: &str) -> Option<std::path::PathBuf> {
    if cmd.contains('/') || cmd.contains('\\') {
        let p = std::path::Path::new(cmd);
        return p.is_file().then(|| p.to_path_buf());
    }
    let sep = if cfg!(target_os = "windows") {
        ';'
    } else {
        ':'
    };
    paths.split(sep).find_map(|dir| {
        if dir.is_empty() {
            return None;
        }
        let p = std::path::Path::new(dir).join(cmd);
        p.is_file().then_some(p)
    })
}

pub(crate) fn read_system_clipboard_text() -> Option<String> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    read_system_clipboard_text_with_paths(&paths.to_string_lossy())
}

const CLIPBOARD_CMD_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(4000);

pub(crate) fn output_with_timeout(
    full: &std::path::Path,
    args: &[String],
) -> Option<std::process::Output> {
    let (tx, rx) = std::sync::mpsc::channel();
    let full = full.to_path_buf();
    let args = args.to_owned();
    std::thread::spawn(move || {
        let out = std::process::Command::new(&full).args(&args).output();
        let _ = tx.send(out);
    });
    rx.recv_timeout(CLIPBOARD_CMD_TIMEOUT).ok()?.ok()
}

pub(crate) fn read_system_clipboard_text_with_paths(paths: &str) -> Option<String> {
    for (cmd, args) in text_clipboard_candidates() {
        let Some(full) = resolve_in(&cmd, paths) else {
            continue;
        };

        let Some(out) = output_with_timeout(&full, &args) else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if text.trim().is_empty() {
            continue;
        }
        return Some(text);
    }
    None
}

fn clipboard_write_candidates() -> Vec<(&'static str, &'static [&'static str])> {
    #[cfg(target_os = "macos")]
    {
        vec![("pbcopy", &[])]
    }
    #[cfg(target_os = "windows")]
    {
        vec![("clip.exe", &[])]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut out: Vec<(&'static str, &'static [&'static str])> = vec![
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard", "-i"]),
            ("xsel", &["--clipboard", "--input"]),
            ("pbcopy", &[]),
            ("clip.exe", &[]),
        ];
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            let wl = out.remove(0);
            out.insert(2, wl);
        }
        out
    }
}

fn pipe_with_timeout(full: &std::path::Path, args: &[&str], input: Vec<u8>) -> bool {
    use std::io::Write as _;
    use std::process::Stdio;

    let Ok(mut child) = std::process::Command::new(full)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let stdin = child.stdin.take();
    let writer = std::thread::spawn(move || stdin.is_some_and(|mut s| s.write_all(&input).is_ok()));
    let deadline = std::time::Instant::now() + CLIPBOARD_CMD_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && writer.join().unwrap_or(false),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

const TERMINAL_COPY_MAX_BYTES: usize = 75_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyHow {
    Tool,
    Osc52,
}

impl CopyHow {
    pub(crate) fn note(self) -> &'static str {
        match self {
            CopyHow::Tool => "",
            CopyHow::Osc52 => {
                " via OSC 52 — if nothing arrived, this terminal ignores OSC 52 (kitty, foot, WezTerm, iTerm2 and tmux with set-clipboard accept it; otherwise install wl-clipboard, xclip or xsel)"
            }
        }
    }
}

pub(crate) fn copy_text(text: &str) -> Result<CopyHow, String> {
    use std::io::IsTerminal as _;
    if write_system_clipboard_text(text) {
        return Ok(CopyHow::Tool);
    }
    if crate::stdio::is_active() || !std::io::stdout().is_terminal() {
        return Err("no clipboard tool worked (install wl-clipboard, xclip or xsel)".to_string());
    }
    if text.len() > TERMINAL_COPY_MAX_BYTES {
        return Err(format!(
            "no clipboard tool worked, and {} KB is too much to send through the terminal (use /export)",
            text.len() / 1000
        ));
    }
    crate::term_signals::copy(text);
    Ok(CopyHow::Osc52)
}

fn write_system_clipboard_text(text: &str) -> bool {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths = paths.to_string_lossy();
    clipboard_write_candidates().into_iter().any(|(cmd, args)| {
        let Some(full) = resolve_in(cmd, &paths) else {
            return false;
        };
        let input = if cmd == "clip.exe" {
            std::iter::once(0xfeff)
                .chain(text.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect()
        } else {
            text.as_bytes().to_vec()
        };
        pipe_with_timeout(&full, args, input)
    })
}

pub(crate) fn paste_from_system_clipboard(tui: &mut Tui) -> bool {
    if super::try_attach_clipboard_image(tui) {
        return true;
    }
    if let Some(text) = read_system_clipboard_text()
        && !text.trim().is_empty()
    {
        return super::handle_paste(tui, text);
    }
    false
}

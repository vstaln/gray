use super::TuiOpt;

const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);

pub(crate) async fn handle_update(tui: &TuiOpt, arg: Option<String>) {
    let shared = tui.as_ref().map(|(s, _)| s);
    if let Some(rest) = arg.as_deref().map(str::trim)
        && let Some(sub) = rest.strip_prefix("auto")
    {
        let word = sub.trim();
        match word {
            "on" | "off" => {
                let on = word == "on";
                let text = match crate::update::auto::set_enabled(on) {
                    Ok(()) if on => "auto-update on".to_string(),
                    Ok(()) => "auto-update off — `gray update` still installs manually".to_string(),
                    Err(e) => format!("auto-update toggle failed: {e:#}"),
                };
                super::say(shared, &text);
            }
            "status" | "" => super::say(shared, &crate::update::auto::status_text()),
            other => super::say(
                shared,
                &format!("unknown `/update auto {other}` (on|off|status)"),
            ),
        }
        return;
    }
    let current = env!("CARGO_PKG_VERSION");
    super::say(
        shared,
        &format!("checking for a new Gray ({})...", crate::update::CHANNEL),
    );

    let check = tokio::time::timeout(CHECK_TIMEOUT, crate::update::latest_version()).await;
    let latest = match check {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            super::say_err(shared, &format!("update check failed: {e}"));
            return;
        }
        Err(_) => {
            super::say(
                shared,
                "update check timed out — try `gray update` in a shell",
            );
            return;
        }
    };

    if !crate::update::update_available(
        crate::update::CHANNEL,
        &latest,
        current,
        env!("GRAY_BUILD_ID"),
    ) {
        super::say(shared, &format!("Gray {current} is current"));
        return;
    }

    super::say(
        shared,
        &format!("Gray {latest} available (you have {current}). Install it? [y/N]"),
    );
    if !confirm_yn().await {
        super::say(shared, "not updated");
        return;
    }

    let result = with_terminal(shared, crate::update::install);
    match result {
        Ok(()) => {
            crate::update::warn_on_shadow();
            super::say(
                shared,
                &format!("updated to {latest} — `/restart` to run it (the gateway too)"),
            );
        }
        Err(e) => super::say_err(shared, &format!("update failed: {e}")),
    }
}

pub(crate) async fn handle_restart(tui: &TuiOpt) {
    restart_with(tui, true, None).await;
}

pub(crate) async fn restart_with(tui: &TuiOpt, resume: bool, cwd: Option<&std::path::Path>) {
    let shared = tui.as_ref().map(|(s, _)| s);

    if cwd.is_none() {
        match restart_gateway().await {
            GatewayRestart::Restarted(line) => super::say(shared, &line),
            GatewayRestart::NotRunning => {
                super::say(shared, "gateway is not running — nothing to restart there")
            }
            GatewayRestart::Skipped => super::say(shared, "gateway: skipped (scratch GRAY_HOME)"),
            GatewayRestart::Failed(e) => {
                super::say_err(shared, &format!("gateway restart failed: {e}"))
            }
        }
    }

    super::drain_in_flight_turn(super::TURN_DRAIN_TIMEOUT).await;

    let exe = match crate::update::exe_watch::on_disk_exe() {
        Ok(p) => p,
        Err(e) => {
            super::say(
                shared,
                &format!("cannot find the running binary ({e}) — restart Gray yourself"),
            );
            return;
        }
    };
    let original: Vec<String> = std::env::args().skip(1).collect();
    let args = if !resume {
        strip_resume_args(&original)
    } else {
        restart_argv(original, crate::host::live_session().as_deref())
    };
    let resumed = args.first().map(|a| a == "resume").unwrap_or(false);

    if resume
        && let Some(cwd) = cwd
        && let Some(id) = crate::host::live_session()
        && let Some(root) = crate::session_store::default_root()
    {
        let store = crate::session_store::JsonlSessionStore::new(root);
        let id = crate::session_store::SessionId::new(id);
        if let Err(e) = store.relocate(&id, cwd).await {
            return super::say_err(shared, &format!("could not move this chat: {e}"));
        }
    }

    let _ = crossterm::terminal::disable_raw_mode();
    super::restore_viewport(shared);
    let line = match (cwd, resumed) {
        (Some(cwd), _) => format!("\r\nmoving to {}…\r\n", cwd.display()),
        (None, true) => "\r\nrestarting Gray (new build, same conversation)…\r\n".into(),
        (None, false) => "\r\nrestarting Gray (new build)…\r\n".into(),
    };
    print!("{line}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();

    #[cfg(unix)]
    let spawned: std::io::Result<()> = {
        use std::os::unix::process::CommandExt as _;
        let mut cmd = std::process::Command::new(&exe);
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd).env("PWD", cwd);
        }
        Err(cmd.args(&args).exec())
    };
    #[cfg(not(unix))]
    let spawned: std::io::Result<()> = {
        let mut cmd = std::process::Command::new(&exe);
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        cmd.args(&args).env(
            crate::session_store::RESTART_PARENT_ENV,
            std::process::id().to_string(),
        );
        match cmd.spawn() {
            Ok(mut child) => {
                crate::session_store::release_open_locks();
                let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(0);
                std::process::exit(code)
            }
            Err(e) => Err(e),
        }
    };
    if let Err(e) = spawned {
        let _ = crossterm::terminal::enable_raw_mode();
        super::say(
            shared,
            &format!(
                "restart failed to spawn ({}) — still on the old build",
                gray_plugin::friendly_spawn_error(&e)
            ),
        );
    }
}

enum GatewayRestart {
    Restarted(String),
    NotRunning,

    Skipped,
    Failed(String),
}

fn scratch_gray_home() -> bool {
    let Some(set) =
        std::env::var_os("GRAY_HOME").filter(|v| !v.to_string_lossy().trim().is_empty())
    else {
        return false;
    };
    let default = std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".gray"));
    default.as_deref() != Some(std::path::Path::new(&set))
}

fn gateway_cmd(args: &[&str]) -> std::io::Result<std::process::Output> {
    let exe = crate::update::exe_watch::on_disk_exe()?;
    std::process::Command::new(exe)
        .arg("gateway")
        .args(args)
        .output()
}

async fn restart_gateway() -> GatewayRestart {
    if scratch_gray_home() {
        return GatewayRestart::Skipped;
    }

    let out = match gateway_cmd(&["restart"]) {
        Ok(out) => out,
        Err(e) => return GatewayRestart::Failed(gray_plugin::friendly_spawn_error(&e)),
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        return GatewayRestart::Restarted(text.trim().to_string());
    }
    if text.contains("no service installed")
        || text.contains("not running")
        || text.contains("no supervisor detected")
        || text.contains("is provided by the gateway plugin")
    {
        return GatewayRestart::NotRunning;
    }
    GatewayRestart::Failed(text.trim().to_string())
}

pub(crate) fn restart_argv(original: Vec<String>, current: Option<&str>) -> Vec<String> {
    let Some(sid) = current else {
        return if original.is_empty() {
            vec!["resume".into(), "--last".into()]
        } else {
            original
        };
    };
    if has_session_selector(&original) {
        return original;
    }
    vec!["resume".into(), sid.to_string()]
}

fn has_session_selector(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "resume" | "-c" | "--continue" | "-r" | "--resume" | "--session"
        ) || a.starts_with("--session=")
            || a.starts_with("--resume=")
            || (a.starts_with("-r") && a.len() > 2)
    })
}

fn strip_resume_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.iter().peekable();
    if it.peek().map(|a| a.as_str()) == Some("resume") {
        it.next();
        while let Some(a) = it.peek() {
            match a.as_str() {
                "--last" | "--all" => {
                    it.next();
                }
                s if !s.starts_with('-') => {
                    it.next();
                    break;
                }
                _ => break,
            }
        }
    }
    while let Some(a) = it.next() {
        match a.as_str() {
            "-c" | "--continue" | "--session" | "-r" | "--resume" => {
                if matches!(a.as_str(), "--session" | "-r" | "--resume")
                    && let Some(v) = it.peek()
                    && !v.starts_with('-')
                {
                    it.next();
                }
            }
            s if s.starts_with("--session=")
                || s.starts_with("--resume=")
                || s.starts_with("-r") && s.len() > 2 => {}
            _ => out.push(a.clone()),
        }
    }
    out
}

async fn confirm_yn() -> bool {
    use crossterm::event::{self, Event, KeyCode, KeyEvent};

    if crate::composer::input::stdin_gone() {
        return false;
    }

    let got = tokio::task::block_in_place(event::read);
    matches!(
        got,
        Ok(Event::Key(KeyEvent {
            code: KeyCode::Char('y' | 'Y'),
            ..
        }))
    )
}

pub(crate) fn run_modal_child(
    prog: &str,
    rest: &[String],
    bg: Option<&crate::setup::BackgroundSnapshot>,
) -> std::io::Result<std::process::ExitStatus> {
    let bg = bg
        .cloned()
        .unwrap_or_else(crate::setup::BackgroundSnapshot::default_initial);
    let (_session, mut terminal) = crate::setup::open_modal()?;
    terminal.draw(|f| crate::setup::render_dimmed_background(f, &bg))?;
    let mut child = std::process::Command::new(prog);
    child.args(rest).env("GRAY_MODAL_THEME", modal_theme_env());
    if let Ok(exe) = crate::update::exe_watch::on_disk_exe() {
        child.env("GRAY_EXE", exe);
    }
    child.status()
}

pub(crate) fn modal_theme_env() -> String {
    let th = crate::theme::theme();
    let roles = [
        ("surface_bg", th.surface_bg),
        ("raised_bg", th.raised_bg),
        ("input_bg", th.input_bg),
        ("text_faint", th.text_faint),
        ("text_dim", th.text_dim),
        ("text_muted", th.text_muted),
        ("text_body", th.text_body),
        ("text_bright", th.text_bright),
        ("accent", th.accent),
        ("accent_soft", th.accent_soft),
        ("on_selection", th.on_selection),
        ("success", th.success),
        ("error", th.error),
        ("rose", th.rose),
        ("tool_accent", th.tool_accent),
        ("tool_command", th.tool_command),
        ("tool_dim", th.tool_dim),
    ];
    roles
        .iter()
        .filter_map(|(k, c)| match c {
            ratatui::style::Color::Rgb(r, g, b) => Some(format!("{k}=#{r:02x}{g:02x}{b:02x}")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn with_terminal<T>(
    shared: Option<&crate::composer::SharedTui>,
    f: impl FnOnce() -> T,
) -> T {
    let was_raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    let _ = crossterm::terminal::disable_raw_mode();
    if let Some(shared) = shared {
        shared.lock().expect("tui lock").release_for_child();
    }
    let out = f();
    if was_raw {
        let _ = crossterm::terminal::enable_raw_mode();
    }
    super::restore_viewport(shared);
    out
}

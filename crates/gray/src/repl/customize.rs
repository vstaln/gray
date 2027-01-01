use std::path::Path;

use super::say;
use crate::theme::{self, UiTheme};

#[derive(Debug)]
pub(crate) struct ThemeOutcome {
    pub(crate) message: String,
    pub(crate) apply: Option<(UiTheme, Option<String>)>,
}

impl ThemeOutcome {
    fn say(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            apply: None,
        }
    }
}

fn persist(config_path: &Path, name: Option<&str>) -> Result<(), String> {
    let _lock = crate::setup::lock_saved_config_at(config_path).map_err(|e| format!("{e:#}"))?;
    let mut saved = crate::setup::load_saved_config_at(config_path);
    saved.theme = name.map(str::to_string);
    crate::setup::save_saved_config_at(config_path, &saved).map_err(|e| format!("{e:#}"))
}

fn with_warnings(mut msg: String, warnings: &[String]) -> String {
    for w in warnings {
        msg.push_str(&format!("\n  warning: {w}"));
    }
    msg
}

pub(crate) fn theme_command(
    arg: Option<&str>,
    active: Option<&str>,
    themes_dir: &Path,
    config_path: &Path,
) -> ThemeOutcome {
    let arg = arg.map(str::trim).unwrap_or("");
    let (verb, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
    let rest = rest.trim();
    match verb {
        "" | "list" => {
            let mut out = String::from("themes:");
            let mark = |on: bool| if on { "●" } else { " " };
            out.push_str(&format!(
                "\n  {} {} (built-in)",
                mark(active.is_none()),
                theme::BUILTIN_THEME_NAME
            ));
            let names = theme::list_themes_in(themes_dir);
            for n in names.iter().filter(|n| !theme::is_builtin_name(n)) {
                out.push_str(&format!("\n  {} {n}", mark(active == Some(n.as_str()))));
            }
            out.push_str(&format!(
                "\n/theme <name> to switch · /theme new <name> to start one in {}",
                themes_dir.display()
            ));
            ThemeOutcome::say(out)
        }
        "new" => {
            if rest.is_empty() {
                return ThemeOutcome::say("usage: /theme new <name>");
            }
            if !theme::valid_theme_name(rest) || theme::is_builtin_name(rest) {
                return ThemeOutcome::say(format!("`{rest}` can't be a theme name"));
            }
            let path = themes_dir.join(format!("{rest}.json"));
            if path.exists() {
                return ThemeOutcome::say(format!("{} already exists", path.display()));
            }
            let write = std::fs::create_dir_all(themes_dir)
                .and_then(|()| std::fs::write(&path, theme::theme_to_json(&theme::theme())));
            match write {
                Ok(()) => ThemeOutcome::say(format!(
                    "wrote {} (a copy of the current palette)\nedit it, then /theme {rest}",
                    path.display()
                )),
                Err(e) => ThemeOutcome::say(format!("could not write {}: {e}", path.display())),
            }
        }
        "reload" => match active {
            None => ThemeOutcome::say("the built-in palette has no file to reload"),
            Some(name) => match theme::load_theme_in(themes_dir, name) {
                Ok((t, warnings)) => ThemeOutcome {
                    message: with_warnings(format!("✓ reloaded theme {name}"), &warnings),
                    apply: Some((t, Some(name.to_string()))),
                },
                Err(e) => ThemeOutcome::say(format!("theme not reloaded: {e}")),
            },
        },
        name if !rest.is_empty() => ThemeOutcome::say(format!(
            "usage: /theme [<name> | new <name> | reload] (got `{name} {rest}`)"
        )),
        name if theme::is_builtin_name(name) => {
            let note = persist(config_path, None).err();
            ThemeOutcome {
                message: match &note {
                    None => "✓ theme gray (built-in)".to_string(),
                    Some(e) => format!("✓ theme gray (built-in) — not saved: {e}"),
                },
                apply: Some((theme::GRAY_UI_THEME, None)),
            }
        }
        name => match theme::load_theme_in(themes_dir, name) {
            Ok((t, warnings)) => {
                let saved = persist(config_path, Some(name)).err();
                let mut msg = format!("✓ theme {name}");
                if let Some(e) = &saved {
                    msg.push_str(&format!(" — not saved: {e}"));
                }
                ThemeOutcome {
                    message: with_warnings(msg, &warnings),
                    apply: Some((t, Some(name.to_string()))),
                }
            }
            Err(e) => ThemeOutcome::say(format!("theme not applied: {e}")),
        },
    }
}

pub(crate) fn keys_command(gray_home: &Path) -> (String, Option<crate::keymap::Keymap>) {
    let km = crate::keymap::load_in(gray_home);
    let msg = with_warnings(
        format!(
            "✓ reloaded keybindings ({} override{})",
            km.overridden.len(),
            if km.overridden.len() == 1 { "" } else { "s" }
        ),
        &km.warnings,
    );
    (msg, Some(km))
}

pub(crate) fn handle_reload(tui: Option<&crate::composer::SharedTui>) {
    let mut lines = Vec::new();
    match theme::active_theme_name() {
        Some(_) => handle_theme_quiet(Some("reload"), &mut lines),
        None => lines.push("theme: built-in gray".to_string()),
    }
    if let Some(shared) = tui {
        shared.lock().expect("tui lock").repaint_for_palette();
    }
    match crate::setup::gray_home() {
        Ok(home) => {
            let (msg, km) = keys_command(&home);
            if let Some(km) = km {
                crate::keymap::set_active(km);
            }
            lines.push(msg);
        }
        Err(e) => lines.push(format!("keybindings not reloaded: {e}")),
    }
    lines.push(if crate::statusline::init_from_saved_config() {
        "✓ status line reloaded from config.json".to_string()
    } else {
        "status line: stock footer".to_string()
    });
    let prompts = crate::prompts::reload();
    lines.push(match prompts {
        0 => "prompt templates: none found".to_string(),
        1 => "✓ 1 prompt template".to_string(),
        n => format!("✓ {n} prompt templates"),
    });
    say(tui, &lines.join("\n"));
    if let Some(shared) = tui {
        let _ = shared.lock().expect("tui lock").draw();
    }
}

pub(crate) async fn reload_plugins(
    agent: &mut gray_core::agent::Agent,
    tui: Option<&crate::composer::SharedTui>,
) {
    let Some(changes) = agent.reload_plugins(true).await else {
        return;
    };
    if changes.is_empty() {
        say(tui, "plugins: nothing changed");
    }
    for change in changes {
        say(tui, &format!("Plugin {change}"));
    }
}

fn handle_theme_quiet(arg: Option<&str>, lines: &mut Vec<String>) {
    let (dir, config_path) = match (theme::themes_dir(), crate::setup::saved_config_path()) {
        (Ok(d), Ok(c)) => (d, c),
        (Err(e), _) | (_, Err(e)) => {
            lines.push(format!("theme not reloaded: {e}"));
            return;
        }
    };
    let active = theme::active_theme_name();
    let outcome = theme_command(arg, active.as_deref(), &dir, &config_path);
    if let Some((t, name)) = outcome.apply {
        theme::set_theme(t, name.as_deref());
    }
    lines.push(outcome.message);
}

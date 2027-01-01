use crate::app::{Act, Gray, Kinds, Tab};
use crate::chat::model::{Kind, Level, Turn};

pub enum Route {
    Window(Act),
    Engine,
    Terminal,
}

pub fn input(value: &str, cursor: usize) -> Option<(Option<String>, String)> {
    let rest = value.strip_prefix('/')?;
    if rest.contains('\n') {
        return None;
    }
    match rest.find([' ', '\t']) {
        None => Some((None, rest.to_string())),
        Some(i) => {
            let cmd = &rest[..i];
            if cmd.is_empty() || cursor <= 1 + i {
                return None;
            }
            let arg = rest[i..].trim_start_matches([' ', '\t']);
            Some((Some(cmd.to_lowercase()), arg.to_string()))
        }
    }
}

impl Gray {
    pub fn route(&self, line: &str) -> Option<Route> {
        let mut words = line.split_whitespace();
        let bare_sign_in = words
            .next()
            .is_some_and(|name| self.sign_in.sign_ins.iter().any(|s| s == name));
        match bare_sign_in && words.next().is_none() {
            true => Some(Route::Window(Act::Tab(Tab::Accounts))),
            false => route(line, &self.picking.commands, &self.prefs),
        }
    }
}

fn route(
    line: &str,
    known: &[(String, String)],
    prefs: &crate::config::prefs::Prefs,
) -> Option<Route> {
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let bare = words.next().is_none();
    if bare && let Some(page) = crate::extend::pages::commanded(&format!("/{name}")) {
        return Some(Route::Window(Act::Page(page)));
    }
    Some(match name {
        "models" | "model" | "provider" if bare => Route::Window(Act::Pick(Kinds::Models)),
        "effort" if bare => Route::Window(Act::Run("effort")),
        "theme" if bare => Route::Window(Act::Run("theme")),
        "cd" if bare => Route::Window(Act::Pick(Kinds::Move)),
        "cd" => Route::Window(Act::Move(line.trim_start()[name.len()..].trim().into())),
        "fork" if bare => Route::Window(Act::Run("fork-chat")),
        "copy" if bare => Route::Window(Act::Run("copy-chat")),
        "export" if bare => Route::Window(Act::Run("export-chat")),
        "undo" if bare => Route::Window(Act::Run("undo")),
        "find" if bare => Route::Window(Act::Run("find")),
        "new" | "clear" | "reset" => Route::Window(Act::New),
        "resume" | "sessions" => Route::Window(Act::Pick(Kinds::Everything)),
        "machines" | "machine" | "remote" if prefs.shows("machines") => {
            Route::Window(Act::Pick(Kinds::Machines))
        }
        "machines" | "machine" | "remote" => return None,
        "settings" => Route::Window(Act::Tab(Tab::General)),
        "accounts" | "account" if bare => Route::Window(Act::Tab(Tab::Accounts)),
        "spend" | "cost"
            if bare && crate::extend::plugins::owned(crate::extend::plugins::Owner::Spend) =>
        {
            Route::Window(Act::Tab(Tab::Spend))
        }
        "spend" | "cost" => return None,
        "usage" | "limits" | "usage-limits" if bare && prefs.limits_shown() => {
            Route::Window(Act::Run("limits"))
        }
        "usage" | "limits" | "usage-limits" => return None,
        "plugins" if bare => Route::Window(Act::Tab(Tab::Plugins)),
        "quit" | "exit" => Route::Window(Act::Run("quit")),
        "update" | "upgrade" => Route::Window(Act::Run("update")),
        "restart" | "reboot" => Route::Window(Act::Run("restart")),
        "agentsmd" | "sys" if bare => Route::Window(Act::Run("system-prompt")),
        "agentsmd" | "sys" | "hehe" => Route::Terminal,
        "models" | "model" | "provider" | "plugins" | "compress" | "help" | "reload" => {
            Route::Engine
        }
        _ if known.iter().any(|(k, _)| k == name) => Route::Engine,
        _ => return None,
    })
}

pub fn needs_terminal(line: &str) -> String {
    let name = line.split_whitespace().next().unwrap_or_default();
    format!("/{name} needs the terminal.")
}

pub fn close(turn: &mut Turn, spoke: bool) {
    let [item] = turn.items.as_slice() else {
        return;
    };
    let Kind::User { text, .. } = &item.kind else {
        return;
    };
    let Some(line) = text.strip_prefix('/') else {
        return;
    };
    let name = line.split_whitespace().next().unwrap_or_default();
    let text = if spoke {
        format!("/{name} has nothing to show.")
    } else {
        needs_terminal(line)
    };
    turn.push(Kind::Notice {
        level: Level::Info,
        text,
    });
}

pub fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    chars.by_ref().find(|c| ('@'..='~').contains(c));
                }
                Some(']' | 'P' | '^' | '_' | 'X') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || c == '\u{9c}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                Some(' '..='/') => {
                    chars.by_ref().find(|c| ('0'..='~').contains(c));
                }
                _ => {}
            },
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

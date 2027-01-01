pub(crate) struct CmdDef {
    pub(crate) name: &'static str,
    pub(crate) desc: &'static str,
    pub(crate) aliases: &'static [&'static str],

    pub(crate) scope: CmdScope,

    pub(crate) surface: CmdSurface,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CmdScope {
    Conversation,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CmdSurface {
    Interactive,
    Text,
    Local,
}

pub(crate) const REGISTRY: &[CmdDef] = &[
    CmdDef {
        name: "models",
        desc: "switch provider, model & effort",
        aliases: &["model", "provider", "connect"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Interactive,
    },
    CmdDef {
        name: "context",
        desc: "set context window",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "sessions",
        desc: "browse, resume & manage past sessions",
        aliases: &["resume"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "machines",
        desc: "open the sessions on another computer",
        aliases: &["machine", "remote"],
        scope: CmdScope::Global,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "new",
        desc: "new conversation",
        aliases: &["clear", "reset"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "fork",
        desc: "continue this conversation in a new session",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "copy",
        desc: "copy the last reply (or `code` block)",
        aliases: &["cp"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "export",
        desc: "save the conversation as Markdown",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "last",
        desc: "page through the last turn's tool output and reply",
        aliases: &["view"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "cd",
        desc: "change the working folder (no argument shows it)",
        aliases: &["pwd"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "find",
        desc: "search the conversation",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "compact",
        desc: "summarize context",
        aliases: &["compress"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "undo",
        desc: "drop the last turn and restore the files it changed (Ctrl+Z)",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "rewind",
        desc: "pick an earlier message and go back to it (/undo pick)",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "redo",
        desc: "bring back the turn /undo dropped",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "retry",
        desc: "drop the last turn and ask again",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "update",
        desc: "install a new Gray build",
        aliases: &["upgrade"],
        scope: CmdScope::Global,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "restart",
        desc: "restart the gateway & this session on the new build",
        aliases: &["reboot"],
        scope: CmdScope::Global,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "jobs",
        desc: "background jobs (u stops)",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "effort",
        desc: "set thinking effort",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "theme",
        desc: "pick or apply a color theme",
        aliases: &[],
        scope: CmdScope::Global,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "reload",
        desc: "re-read theme, keybindings, prompts and plugins",
        aliases: &[],
        scope: CmdScope::Global,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "agentsmd",
        desc: "edit system prompt",
        aliases: &["sys"],
        scope: CmdScope::Global,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "settings",
        desc: "settings and plugin options",
        aliases: &[],
        scope: CmdScope::Global,
        surface: CmdSurface::Interactive,
    },
    CmdDef {
        name: "plugins",
        desc: "plugin manager (list, enable, update)",
        aliases: &[],
        scope: CmdScope::Global,
        surface: CmdSurface::Interactive,
    },
    CmdDef {
        name: "hehe",
        desc: "something funny",
        aliases: &[],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
    CmdDef {
        name: "help",
        desc: "show commands",
        aliases: &[],
        scope: CmdScope::Global,
        surface: CmdSurface::Text,
    },
    CmdDef {
        name: "quit",
        desc: "exit",
        aliases: &["exit"],
        scope: CmdScope::Conversation,
        surface: CmdSurface::Local,
    },
];

pub(crate) fn format_help_line(d: &CmdDef) -> String {
    if d.aliases.is_empty() {
        format!("  /{:<10} {}", d.name, d.desc)
    } else if d.aliases.len() == 1 {
        format!("  /{} (alias: /{}) {}", d.name, d.aliases[0], d.desc)
    } else {
        let list = d
            .aliases
            .iter()
            .map(|a| format!("/{a}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("  /{} (aliases: {}) {}", d.name, list, d.desc)
    }
}

const HIDDEN_ALIASES: &[(&str, &str)] = &[("plugin", "plugins")];

pub(crate) fn resolve(name: &str) -> Option<&'static CmdDef> {
    let n = name.strip_prefix('/').unwrap_or(name).to_lowercase();
    if let Some(d) = REGISTRY.iter().find(|d| d.name == n) {
        return Some(d);
    }
    if let Some(&(_, target)) = HIDDEN_ALIASES.iter().find(|(a, _)| *a == n) {
        return REGISTRY.iter().find(|d| d.name == target);
    }
    REGISTRY.iter().find(|d| d.aliases.iter().any(|a| *a == n))
}

pub(crate) fn is_builtin_command(name: &str) -> bool {
    resolve(name).is_some()
}

pub(crate) fn provider_shortcuts() -> Vec<(String, String, String)> {
    if crate::plugin_cli::slash_commands_off() {
        return Vec::new();
    }
    let Ok(home) = crate::setup::gray_home() else {
        return Vec::new();
    };
    let mut out: Vec<(String, String, String)> = Vec::new();
    for p in crate::providers::ProviderRegistry::load_cached(&home).installed() {
        for cmd in crate::plugin_cli::declared_commands(&home, &p.plugin) {
            let short = cmd.trim_start_matches('/');
            if short.is_empty()
                || resolve(short).is_some()
                || out.iter().any(|(s, _, _)| s == short)
            {
                continue;
            }
            out.push((short.to_string(), p.provider_id(), p.provider.name.clone()));
        }
    }
    out
}

pub(crate) fn completion_matches(filter: &str) -> Vec<(&'static str, &'static str)> {
    let f = filter.to_lowercase();
    let mut matches: Vec<(u8, &'static str, &'static str)> = Vec::new();
    for d in REGISTRY.iter() {
        let is_match = f.is_empty()
            || d.name.to_lowercase().contains(&f)
            || d.desc.to_lowercase().contains(&f)
            || d.aliases.iter().any(|a| a.contains(f.as_str()));
        if !is_match {
            continue;
        }
        let nl = d.name.to_lowercase();
        let rank = if nl == f {
            0
        } else if nl.starts_with(&f) {
            1
        } else if d.aliases.contains(&f.as_str()) {
            2
        } else if d.aliases.iter().any(|a| a.starts_with(f.as_str())) {
            3
        } else {
            4
        };
        matches.push((rank, d.name, d.desc));
    }
    matches.sort_by_key(|(rank, _, _)| *rank);
    matches
        .into_iter()
        .map(|(_, name, desc)| (name, desc))
        .collect()
}

pub(crate) fn completion_matches_dyn(
    cur_text: &str,
    cwd: &std::path::Path,
) -> Vec<(String, String)> {
    let cur_text = cur_text.trim_start();
    if let Some(inner) = cur_text.strip_prefix('/') {
        if let Some(idx) = inner.find(char::is_whitespace) {
            let (cmd, _) = inner.split_at(idx);
            if cmd.is_empty() || cmd.contains(':') || cmd == "btw" {
                return Vec::new();
            }

            let after = inner[cmd.len()..].trim_start_matches(char::is_whitespace);

            let trailing = cur_text.ends_with(char::is_whitespace);
            let full_after = if trailing && !after.ends_with(char::is_whitespace) {
                format!("{after} ")
            } else {
                after.to_string()
            };
            let mut matches = complete_command_args(&cmd.to_lowercase(), &full_after, cwd);
            if !resolve(cmd).is_some_and(|d| d.name == "export") {
                matches.extend(crate::plugin_cli::completions(inner));
            }
            return matches;
        }
        let mut matches: Vec<_> = completion_matches(inner)
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let f = inner.to_lowercase();
        let shortcuts = provider_shortcuts();
        matches.extend(
            shortcuts
                .iter()
                .filter(|(short, _, _)| short.starts_with(&f))
                .map(|(short, _, name)| (short.clone(), format!("log in to {name}"))),
        );

        matches.extend(
            crate::prompts::names()
                .into_iter()
                .filter(|n| {
                    n.starts_with(&f)
                        && resolve(n).is_none()
                        && !shortcuts.iter().any(|(s, _, _)| s == n)
                })
                .map(|n| (n, "prompt template".to_string())),
        );
        matches.extend(
            crate::plugin_cli::completions(inner)
                .into_iter()
                .filter(|(n, _)| resolve(n).is_none() && !shortcuts.iter().any(|(s, _, _)| s == n)),
        );
        rank_by_name(&mut matches, &f);
        return matches;
    }
    Vec::new()
}

fn rank_by_name(matches: &mut [(String, String)], filter: &str) {
    matches.sort_by_key(|(name, _)| {
        let n = name.trim_start_matches('/').to_lowercase();
        if n == filter {
            0u8
        } else if n.starts_with(filter) {
            1
        } else {
            2
        }
    });
}

pub(crate) fn completion_fill(name: &str) -> String {
    format!("/{name} ")
}

pub(crate) fn complete_command_args(
    cmd: &str,
    arg_text: &str,
    cwd: &std::path::Path,
) -> Vec<(String, String)> {
    let mut out = match cmd {
        "context" => complete_context_args(arg_text),
        "plugin" | "plugins" => complete_plugin_args(cmd, arg_text, cwd),
        "sessions" | "resume" => complete_resume_args(cmd, arg_text),
        "machines" | "machine" | "remote" => {
            let known = crate::machines::known().into_iter();
            known
                .filter(|(name, _)| name.contains(arg_text.trim()))
                .map(|(name, _)| (format!("{cmd} {name}"), "open its sessions".to_string()))
                .collect()
        }
        "agentsmd" | "sys" => complete_agentsmd_args(cmd, arg_text),
        "models" => complete_model_args(cmd, arg_text),
        "effort" => complete_effort_args(cmd, arg_text),
        _ => Vec::new(),
    };
    if arg_text.trim().is_empty()
        && let Some(d) = resolve(cmd)
    {
        out.insert(0, (cmd.to_string(), d.desc.to_string()));
    }
    out
}

fn complete_from_table(cmd: &str, arg_text: &str, table: &[(&str, &str)]) -> Vec<(String, String)> {
    let f = arg_text.to_lowercase();
    table
        .iter()
        .filter(|(s, _)| f.is_empty() || s.contains(f.as_str()))
        .map(|(s, d)| (format!("{cmd} {s}"), d.to_string()))
        .collect()
}

fn complete_resume_args(cmd: &str, arg_text: &str) -> Vec<(String, String)> {
    const FLAGS: &[(&str, &str)] = &[
        ("--last", "resume most recent session"),
        ("--all", "include other directories"),
        ("all", "every directory"),
        ("1d", "sessions from the last day (any Nh, Nd or Nw)"),
        ("7d", "sessions from the last week"),
        ("30d", "sessions from the last 30 days"),
        ("full", "every session ever"),
    ];
    complete_from_table(cmd, arg_text, FLAGS)
}

fn complete_agentsmd_args(cmd: &str, arg_text: &str) -> Vec<(String, String)> {
    const SUBS: &[(&str, &str)] = &[("show", "print prompt file"), ("reset", "restore default")];
    complete_from_table(cmd, arg_text, SUBS)
}

fn complete_effort_args(cmd: &str, arg_text: &str) -> Vec<(String, String)> {
    let accepted = crate::setup::row_levels(
        &crate::setup::context::active_models_scope(),
        &crate::setup::context::active_model(),
        false,
        &Default::default(),
    );
    let levels: Vec<(&str, &str)> = crate::setup::THINKING_LEVELS
        .iter()
        .filter(|(level, _)| accepted.contains(level))
        .copied()
        .collect();
    complete_from_table(cmd, arg_text, &levels)
}

fn complete_model_args(cmd: &str, arg_text: &str) -> Vec<(String, String)> {
    let f = arg_text.to_lowercase();
    crate::setup::cached_model_ids()
        .into_iter()
        .filter(|id| f.is_empty() || id.to_lowercase().contains(&f))
        .map(|id| (format!("{cmd} {id}"), "cached model".to_string()))
        .collect()
}

fn complete_plugin_args(
    cmd: &str,
    arg_text: &str,
    _cwd: &std::path::Path,
) -> Vec<(String, String)> {
    const SUBS: &[(&str, &str)] = &[
        ("list", "list installed plugins"),
        ("install", "install a plugin"),
        ("remove", "remove a plugin"),
        ("update", "update plugins"),
        ("enable", "enable a plugin or bundle/part"),
        ("disable", "disable a plugin or bundle/part"),
        ("parts", "list a bundle's parts"),
        ("check", "run conformance checks on a plugin dir"),
    ];
    complete_from_table(cmd, arg_text, SUBS)
}

fn complete_context_args(arg_text: &str) -> Vec<(String, String)> {
    const L1: &[(&str, &str)] = &[
        ("200k", "set window, or type any size"),
        ("auto", "clear override → auto"),
        ("status", "show breakdown"),
        ("reserve", "set reserve…"),
        ("keep", "set keep tail…"),
    ];
    const RESERVE_VALS: &[(&str, &str)] =
        &[("16k", "reserve 16k"), ("auto", "clear reserve → default")];
    const KEEP_VALS: &[(&str, &str)] = &[
        ("20k", "keep 20k tail"),
        ("auto", "clear keep → default"),
        ("off", "summary only"),
    ];
    let trailing = arg_text.ends_with(char::is_whitespace);
    let parts: Vec<&str> = arg_text.split_whitespace().collect();

    if parts.is_empty() {
        return L1
            .iter()
            .map(|(s, d)| (format!("context {s}"), d.to_string()))
            .collect();
    }
    let head = parts[0].to_lowercase();
    if head == "reserve" || head == "keep" {
        if parts.len() == 1 && !trailing {
            let f = parts[0].to_lowercase();
            return L1
                .iter()
                .filter(|(s, _)| s.to_lowercase().contains(&f))
                .map(|(s, d)| (format!("context {s}"), d.to_string()))
                .collect();
        }
        let vals = if head == "reserve" {
            RESERVE_VALS
        } else {
            KEEP_VALS
        };
        let f = if parts.len() >= 2 {
            parts[1].to_lowercase()
        } else {
            String::new()
        };
        return vals
            .iter()
            .filter(|(s, _)| f.is_empty() || s.to_lowercase().contains(&f))
            .map(|(s, d)| (format!("context {head} {s}"), d.to_string()))
            .collect();
    }

    if parts.len() > 1 || trailing {
        return Vec::new();
    }
    let f = parts[0].to_lowercase();
    L1.iter()
        .filter(|(s, _)| s.to_lowercase().contains(&f))
        .map(|(s, d)| (format!("context {s}"), d.to_string()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlStep {
    Stay,
    Compact,
    StartOver,
    Back,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub step: ControlStep,
    pub then: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplCommand {
    Quit,

    Sys(SysAction),

    ProviderLogin(String),

    ProviderCommand {
        cmd: String,
        argv: Vec<String>,
        raw: String,
        provider_id: String,
    },

    New(Option<String>),

    Resume(ResumeArgs),

    Machines(Option<String>),

    Carry(String),

    Control(Control),

    Compact(Option<String>),

    Undo,

    UndoPick,

    Copy(Option<String>),

    Cd(Option<String>),

    Find(Option<String>),

    Export(Option<std::path::PathBuf>),

    Last,

    Effort(Option<String>),

    Theme(Option<String>),

    Fork,

    Redo,

    Retry,

    Help,

    Model(String),

    ModelPanes(Option<String>),

    ContextWindow(Option<String>),

    Update(Option<String>),

    Restart,

    Settings,
    Jobs,

    Hehe,

    Reload,

    Unknown(String),

    Plugin(String),

    Plugins,

    Prompt(String),

    Empty,
}

impl ReplCommand {
    pub fn runs_local(&self) -> bool {
        !matches!(
            self,
            ReplCommand::Prompt(_)
                | ReplCommand::Empty
                | ReplCommand::Compact(_)
                | ReplCommand::Carry(_)
                | ReplCommand::Control(_)
                | ReplCommand::Retry
                | ReplCommand::Unknown(_)
                | ReplCommand::ProviderCommand { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeArgs {
    pub target: Option<String>,
    pub last: bool,
    pub all: bool,
    pub window: Option<crate::resume::SessionWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysAction {
    Edit,

    Show,

    Reset,
}

pub(crate) fn parse_resume_args(rest: &str) -> ResumeArgs {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let mut target: Option<String> = None;
    let mut last = false;
    let mut all = false;
    let mut window = None;
    for tok in tokens {
        match tok {
            "all" | "--all" => all = true,
            "--last" => last = true,
            s if s.starts_with("--") => {}
            s if window.is_none() && crate::resume::SessionWindow::parse(s).is_some() => {
                window = crate::resume::SessionWindow::parse(s);
            }
            s => {
                if target.is_none() {
                    target = Some(s.to_string());
                }
            }
        }
    }
    ResumeArgs {
        target,
        last,
        all,
        window,
    }
}

pub fn parse_command(line: &str) -> ReplCommand {
    let t = line.trim();
    if t.is_empty() {
        return ReplCommand::Empty;
    }
    if !t.starts_with('/') || crate::composer::transcript::is_command_prompt(t) {
        return ReplCommand::Prompt(t.to_string());
    }
    let (cmd, rest) = match t.split_once(' ') {
        Some((c, r)) => (c, r.trim()),
        None => (t, ""),
    };
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let canon = resolve(cmd).map(|d| d.name);
    match canon {
        Some("quit") => ReplCommand::Quit,
        Some("sessions") => ReplCommand::Resume(if rest.is_empty() {
            ResumeArgs {
                target: None,
                last: false,
                all: false,
                window: None,
            }
        } else {
            parse_resume_args(rest)
        }),
        Some("agentsmd") => match rest {
            "" => ReplCommand::Sys(SysAction::Edit),
            "show" => ReplCommand::Sys(SysAction::Show),
            "reset" => ReplCommand::Sys(SysAction::Reset),
            _ => ReplCommand::Unknown(t.to_string()),
        },
        Some("machines") => ReplCommand::Machines(opt(rest)),
        Some("new") => match rest.strip_prefix("--here ") {
            Some(note) => ReplCommand::Carry(note.trim().to_string()),
            None => ReplCommand::New(opt(rest)),
        },
        Some("compact") => ReplCommand::Compact(opt(rest)),
        Some("undo") if rest == "pick" => ReplCommand::UndoPick,
        Some("undo") => ReplCommand::Undo,
        Some("rewind") => ReplCommand::UndoPick,
        Some("copy") => ReplCommand::Copy(opt(rest)),
        Some("cd") => ReplCommand::Cd(opt(rest)),
        Some("find") => ReplCommand::Find(opt(rest)),
        Some("export") => ReplCommand::Export(opt(rest).map(std::path::PathBuf::from)),
        Some("last") => ReplCommand::Last,
        Some("effort") => ReplCommand::Effort(opt(rest)),
        Some("theme") => ReplCommand::Theme(opt(rest)),
        Some("fork") => ReplCommand::Fork,
        Some("redo") => ReplCommand::Redo,
        Some("retry") => ReplCommand::Retry,
        Some("context") => ReplCommand::ContextWindow(opt(rest)),
        Some("update") => ReplCommand::Update(opt(rest)),
        Some("restart") => ReplCommand::Restart,

        Some("jobs") => ReplCommand::Jobs,
        Some("settings") => ReplCommand::Settings,

        Some("help") => ReplCommand::Help,
        Some("hehe") => ReplCommand::Hehe,

        Some("reload") => ReplCommand::Reload,
        Some("models") => match opt(rest) {
            Some(id) => ReplCommand::Model(id),
            None => ReplCommand::ModelPanes(None),
        },

        Some("plugins") => match opt(rest) {
            None => ReplCommand::Plugins,
            Some(_) => ReplCommand::Plugin(t.to_string()),
        },
        _ => {
            let name = t[1..].split_whitespace().next().unwrap_or("");
            if name.is_empty() || name.contains('/') {
                ReplCommand::Prompt(t.to_string())
            } else if let Some(body) = crate::prompts::lookup(name) {
                ReplCommand::Prompt(crate::prompts::expand(&body, rest))
            } else if let Some((_, id, _)) = provider_shortcuts()
                .into_iter()
                .find(|(short, _, _)| short.eq_ignore_ascii_case(name))
            {
                match super::split_plugin_command(t) {
                    Some((cmd, argv, raw)) => ReplCommand::ProviderCommand {
                        cmd,
                        argv,
                        raw,
                        provider_id: id,
                    },
                    None => ReplCommand::Unknown(t.to_string()),
                }
            } else {
                ReplCommand::Unknown(t.to_string())
            }
        }
    }
}

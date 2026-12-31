use super::*;

pub(super) fn truncate_cmd(cmd: &str) -> &str {
    let line = cmd.lines().next().unwrap_or(cmd);
    if crate::text_width::display_width(line) <= 80 {
        return line;
    }
    let mut width = 0;
    let mut end = line.len();
    for (idx, ch) in line.char_indices() {
        let w = crate::text_width::char_width(ch);
        if width + w > 80 {
            end = idx;
            break;
        }
        width += w;
    }
    &line[..end]
}

pub(super) enum CommandBody {
    Heredoc {
        body: String,
        target: Option<String>,
    },
    Script(String),
}

pub(super) fn command_body(command: &str) -> Option<CommandBody> {
    let full = command.trim();
    if full.is_empty() {
        return None;
    }
    let core = gray_tools::shell::label::core_command(full).command;
    let header_fits = truncate_cmd(core).len() == core.len();
    if !full.contains('\n') {
        return (!header_fits).then(|| CommandBody::Script(full.to_string()));
    }
    if header_fits && let Some((body, target)) = sole_heredoc(full) {
        return Some(CommandBody::Heredoc { body, target });
    }
    Some(CommandBody::Script(full.to_string()))
}

pub(super) fn sole_heredoc(command: &str) -> Option<(String, Option<String>)> {
    let mut lines = command.lines();
    let opener = lines.next()?;
    if opener.matches("<<").count() != 1 || opener.contains("<<<") {
        return None;
    }
    let after = opener.split_once("<<")?.1.trim();
    let after = after.strip_prefix('-').unwrap_or(after).trim();
    let delim = after
        .split_whitespace()
        .next()
        .map(|t| t.trim_matches(|c| c == '\'' || c == '"'))
        .filter(|d| !d.is_empty())?;
    let target = opener
        .split('>')
        .skip(1)
        .filter_map(|t| {
            t.trim_start_matches('>')
                .split_whitespace()
                .next()
                .map(|s| s.trim_matches(|c| c == '\'' || c == '"').to_string())
        })
        .find(|t| !t.is_empty() && !t.starts_with('&'));
    let body: Vec<&str> = lines.collect();
    let (last, body) = body.split_last()?;
    if last.trim() != delim || body.is_empty() || body.iter().any(|l| l.trim() == delim) {
        return None;
    }
    Some((body.join("\n"), target))
}

pub(super) fn bash_header(
    args: &serde_json::Value,
    bullet: Span<'static>,
    action_style: Style,
    cmd_style: Style,
    dim_style: Style,
) -> Line<'static> {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("run");
    let job = args
        .get("job_id")
        .and_then(|v| v.as_str())
        .map(job_label)
        .unwrap_or_else(|| "job".to_string());
    let waits = args
        .get("wait_ms")
        .and_then(|v| v.as_u64())
        .filter(|ms| *ms > 0);
    let verb = |v: &'static str| Span::styled(v, action_style);
    match action {
        "output" | "status" => {
            let mut spans = vec![
                bullet,
                verb(if waits.is_some() {
                    "Waited on "
                } else {
                    "Checked "
                }),
                Span::styled(job, cmd_style),
            ];
            if let Some(ms) = waits {
                spans.push(Span::styled(
                    format!(" \u{00b7} up to {}", human_secs(ms.div_ceil(1000))),
                    dim_style,
                ));
            }
            Line::from(spans)
        }
        "cancel" => Line::from(vec![bullet, verb("Stopped "), Span::styled(job, cmd_style)]),
        "list" => Line::from(vec![
            bullet,
            verb("Listed "),
            Span::styled("background jobs", dim_style),
        ]),
        _ => {
            let full = args
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let core =
                gray_tools::shell::label::core_command(gray_tools::shell::label::headline(full));
            let wrote = gray_tools::shell::label::file_write(core.command);
            let background = args.get("background").and_then(|v| v.as_bool()) == Some(true);
            let cli = cli_card_command(core.command);
            let labeled = (cli.is_none() && !background)
                .then(|| labeled_command(full, core.command))
                .flatten();
            let shown = match (&labeled, &wrote) {
                (Some(l), _) => &l.shown,
                (None, Some(write)) => write.target,
                (None, None) => without_heredoc(cli.unwrap_or(core.command)),
            };
            let cut = truncate_cmd(shown);

            let cmd =
                if cut.len() < shown.len() || (wrote.is_none() && full.lines().nth(1).is_some()) {
                    format!("{}\u{2026}", cut.trim_end())
                } else {
                    cut.to_string()
                };
            let mut spans = vec![bullet];
            if cli.is_some() {
                let (sub, rest) = cmd.split_once(char::is_whitespace).unwrap_or((&cmd, ""));
                spans.push(Span::styled(humanize_tool_name(sub), action_style));
                if !rest.is_empty() {
                    spans.push(Span::styled(format!(" {rest}"), cmd_style));
                }
            } else {
                let action = match (&labeled, background) {
                    (Some(l), _) => format!("{} ", l.label),
                    (None, true) => "Started ".to_string(),
                    (None, false) if wrote.is_some() => "Wrote ".to_string(),
                    (None, false) => "Ran ".to_string(),
                };
                spans.push(Span::styled(action, action_style));
                spans.push(Span::styled(cmd, cmd_style));
            }
            if let Some(before) = labeled.as_ref().and_then(|l| l.after.as_deref()) {
                spans.push(Span::styled(
                    format!(" \u{00b7} after {}", truncate_cmd(before)),
                    dim_style,
                ));
            }
            if let Some(dir) = core.cwd.filter(|d| !d.trim().is_empty()) {
                spans.push(Span::styled(format!(" \u{00b7} {dir}"), dim_style));
            }
            if background {
                spans.push(Span::styled(" \u{00b7} in background", dim_style));
            }
            Line::from(spans)
        }
    }
}

fn without_heredoc(command: &str) -> &str {
    match command.split_once(" <<") {
        Some((program, tag)) if !tag.starts_with('<') && !tag.trim().contains(' ') => {
            program.trim_end().trim_end_matches(" -")
        }
        _ => command,
    }
}

pub(super) struct LabeledCommand {
    pub(super) label: String,
    pub(super) shown: String,
    after: Option<String>,
}

pub(super) fn labeled_command(full: &str, command: &str) -> Option<LabeledCommand> {
    use gray_tools::shell::tools::bash::{search_words, split_image_tail};
    if full.lines().nth(1).is_some() {
        return None;
    }
    let (command, after) = match split_image_tail(command) {
        Some(split) if split.always => (split.tail.trim(), Some(split.prefix.trim().to_string())),
        Some(_) => return None,
        None => (command, None),
    };
    let command = command
        .trim_end_matches(" 2>&1")
        .trim_end_matches(" 2>/dev/null");
    search_words(command)?;
    let (label, shown) = gray_plugin::command_label(command)?;
    let shown = match shown.trim() {
        "" => command.trim().to_string(),
        rest if rest.starts_with('-') => command.trim().to_string(),
        rest => rest.to_string(),
    };
    Some(LabeledCommand {
        label,
        shown,
        after,
    })
}

pub(super) fn cli_card_command(command: &str) -> Option<&str> {
    let head = command.split_whitespace().next()?;
    let program = head.rsplit('/').next()?;
    if !matches!(program, "gray" | "kit") {
        return None;
    }
    let rest = command.get(head.len()..)?.trim_start();
    let (program, rest) = if program == "gray" && rest.split_whitespace().next() == Some("kit") {
        ("kit", rest["kit".len()..].trim_start())
    } else {
        (program, rest)
    };
    match (program, rest) {
        ("kit", "" | "--list") => return Some("list"),
        ("kit", "-h" | "--help") => return Some("help"),
        _ => {}
    }
    let sub = rest.split_whitespace().next()?;
    if sub.starts_with('-')
        || !sub
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    if program != "kit" || matches!(sub, "list" | "search" | "help" | "open") {
        return Some(rest);
    }
    let args = rest[sub.len()..].trim_start();
    if let Some(next) = args.split_whitespace().next()
        && !next.starts_with('-')
    {
        let defs = TOOL_DEFS.read().unwrap_or_else(|e| e.into_inner());
        if matches!(
            gray_core::kit::resolve_target_with(&[sub, next], |name| defs.contains_key(name)),
            Some((_, 2))
        ) {
            let action = without_tool_namespace(next, sub);
            return Some(&args[next.len() - action.len()..]);
        }
    }
    if sub.contains('-')
        && !TOOL_DEFS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&sub.replace('-', "_"))
    {
        return Some(rest);
    }
    let (_, action) = tool_name_parts(sub);
    Some(&rest[sub.len() - action.len()..])
}

pub fn is_background_bash(name: &str, args: Option<&serde_json::Value>) -> bool {
    name == "bash"
        && args
            .and_then(|a| a.get("background"))
            .and_then(|v| v.as_bool())
            == Some(true)
}

pub fn bash_output_elapsed(output: &str) -> Option<&str> {
    let line = output.trim_start().lines().next()?.trim();
    if line.starts_with("still running ") || line.starts_with("job ") {
        return None;
    }
    let field = line.split(" \u{00b7} ").nth(1)?.trim();
    let valid = !field.is_empty()
        && field.as_bytes()[0].is_ascii_digit()
        && (field.ends_with('s') || field.ends_with('m'))
        && field
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b's' | b'm' | b'h'));
    valid.then_some(field)
}

pub(crate) fn live_bash_verb(done: &str) -> Option<&'static str> {
    Some(match done {
        "Ran " => "Running ",
        "Wrote " => "Writing ",
        "Skipped " => "Skipping ",
        "Started " => "Starting ",
        "Waited on " => "Waiting on ",
        "Checked " => "Checking ",
        "Stopped " => "Stopping ",
        "Listed " => "Listing ",
        "Viewed " => "Viewing ",
        "Read " => "Reading ",
        "Searched " => "Searching ",
        _ => return None,
    })
}

fn job_label(id: &str) -> String {
    match id.strip_prefix("bash-") {
        Some(hex) if hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            format!("job {}", &hex[..6])
        }
        _ => id.to_string(),
    }
}

fn human_secs(secs: u64) -> String {
    match (secs / 3600, (secs % 3600) / 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, 0) => format!("{m}m"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, 0, _) => format!("{h}h"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

pub(super) fn humanize_bash_notices(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let open = lines
        .iter()
        .position(|l| l.trim_start().starts_with("<untrusted-output"));
    let close = lines.iter().rposition(|l| {
        let t = l.trim();
        t == "</untrusted-output>" || t == "<\\/untrusted-output>"
    });
    let in_body = |i: usize| match (open, close) {
        (Some(o), Some(c)) => i > o && i < c,
        (Some(o), None) => i > o,
        _ => false,
    };
    let more_after = |i: usize| lines.len() > i + 1;
    let mut out: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if in_body(i) || Some(i) == open || Some(i) == close {
            out.push(line.to_string());
            continue;
        }
        let t = line.trim();

        if i == 0 && more_after(i) && t.starts_with("job ") && t.split_whitespace().count() == 2 {
            continue;
        }
        if MODEL_HINTS.iter().any(|h| t.starts_with(h)) {
            continue;
        }
        if let Some(rest) = t.strip_prefix("still running \u{00b7} job ") {
            out.push(running_line(rest));
        } else if let Some(rest) = t.strip_prefix("Liveness: ") {
            out.push(rest.split(" \u{2014} ").next().unwrap_or(rest).to_string());
        } else if let Some(rest) = t.strip_prefix("cancellation requested for job ") {
            out.push(format!(
                "stopping {}",
                rest.split(';').next().unwrap_or(rest)
            ));
        } else if let Some(cut) = line.find("; rerun without the pipe to check") {
            let tail = &line[cut + "; rerun without the pipe to check".len()..];
            out.push(format!("{}{tail}", &line[..cut]));
        } else if t == "Partial output (snapshot):" {
            out.push("output so far:".to_string());
        } else if let Some(rest) = t.strip_prefix("job ")
            && rest.contains(" \u{00b7} ")
        {
            out.push(drop_log_field(&rest.replace("elapsed ", "")));
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

const MODEL_HINTS: &[&str] = &[
    "[took ",
    "[timeout ",
    "The user moved this to the background.",
];

fn running_line(fields: &str) -> String {
    let mut parts = fields.split(" \u{00b7} ");
    let id = job_label(parts.next().unwrap_or("job"));
    let mut out = format!("running in background as job {id}");
    for field in parts {
        if let Some(after) = field.strip_prefix("yielded after ") {
            let after = after.split(" (").next().unwrap_or(after);
            out.push_str(&format!(" \u{00b7} after {after}"));
        } else if let Some(quiet) = field.strip_prefix("silent: no new output for ") {
            out.push_str(&format!(" \u{00b7} quiet for {quiet}"));
        } else if let Some(limit) = field
            .strip_prefix("timeout ")
            .and_then(|t| t.strip_suffix('s'))
            .and_then(|t| t.parse::<u64>().ok())
        {
            out.push_str(&format!(" \u{00b7} limit {}", human_secs(limit)));
        }
    }
    out
}

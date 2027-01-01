use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::path::Path;

mod bash;
mod output;
mod preview;

pub(crate) use bash::live_bash_verb;
use bash::{
    CommandBody, bash_header, cli_card_command, command_body, humanize_bash_notices,
    labeled_command, sole_heredoc, truncate_cmd,
};
pub use bash::{bash_output_elapsed, is_background_bash};
pub use output::{
    append_bash_exit, format_tool_result_lines_with_context, render_code_block, shows_as_error,
};
use output::{drop_log_field, prettify_output, render_numbered_lines, strip_shell_fence};
pub(crate) use output::{failed_exit_label, plain_tool_output};
pub use preview::preview_at;
use preview::{ellipsize_cells, extract_partial_scalar, is_template, template_header_lines};

fn arg_path(args: &serde_json::Value) -> &str {
    args.get("path")
        .or_else(|| args.get("file_path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

fn arg_content(args: &serde_json::Value) -> &str {
    args.get("content")
        .or_else(|| args.get("contents"))
        .or_else(|| args.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

pub fn shorten_path(path_str: &str, cwd: Option<&Path>) -> String {
    let path = Path::new(path_str);
    let mut rel = path_str.to_string();
    if let Some(cwd) = cwd
        && let Ok(stripped) = path.strip_prefix(cwd)
    {
        let s = stripped.display().to_string();
        if !s.is_empty() {
            rel = s;
        }
    }
    if rel == path_str
        && let Some(home) = gray_core::paths::user_home()
        && let Some(short) = gray_core::paths::tilde(path, &home)
    {
        rel = short;
    }
    const MAX: usize = 80;
    if rel.chars().count() <= MAX {
        return rel;
    }

    let chars: Vec<char> = rel.chars().collect();
    let tail_len = 49;
    let head_len = MAX - 1 - tail_len;
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{head}…{tail}")
}

pub fn expand_tabs(s: &str) -> String {
    const TAB_SIZE: usize = 4;
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut result = String::with_capacity(s.len() + 16);
    let mut col = 0;
    for ch in s.chars() {
        if ch == '\t' {
            let count = TAB_SIZE.saturating_sub(col % TAB_SIZE).max(1);
            for _ in 0..count {
                result.push(' ');
            }
            col += count;
        } else {
            result.push(ch);
            col += 1;
        }
    }
    result
}

pub fn format_live_tool_header(
    name: &str,
    args_so_far: &str,
    cwd: Option<&Path>,
    label: Option<&str>,
    preview: Option<&str>,
) -> Vec<Line<'static>> {
    const RAW_CAP: usize = 9000;
    let trimmed = args_so_far.trim();
    if trimmed.is_empty() {
        return vec![tool_name_line(name, label)];
    }

    let unfinished = trimmed.starts_with('{') && !trimmed.ends_with('}');
    if !unfinished && let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return format_tool_card_lines(name, &v, cwd, label, preview);
    }

    match extract_partial_scalar(name, trimmed, RAW_CAP, preview) {
        Some(partial) => format_tool_card_lines(name, &partial, cwd, label, preview),
        None => vec![tool_name_line(name, label)],
    }
}

fn tool_hue(name: &str) -> Color {
    let t = crate::theme::theme();
    match name {
        "bash" | "shell" => t.hue_green,
        "read" | "view" | "ls" | "glob" | "grep" | "find" | "search" | "file_search" => t.hue_blue,
        "write" | "edit" | "patch" | "apply_patch" | "edit_patch" => t.hue_yellow,
        "web_search" | "web_fetch" => t.hue_magenta,
        "task" | "agent" | "subagent" | "todo" | "todo_write" | "task_create" | "task_list"
        | "task_get" | "task_update" => t.hue_cyan,
        _ => t.tool_accent,
    }
}

fn tool_name_line(name: &str, label: Option<&str>) -> Line<'static> {
    let hue = tool_hue(name);
    let label = tool_display_name(name, label);
    Line::from(vec![
        Span::styled(
            format!("{} ", crate::tui::glyph("\u{2b22}", "#")),
            Style::default().fg(hue).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            label,
            Style::default()
                .fg(crate::theme::theme().text_body)
                .add_modifier(Modifier::BOLD),
        ),
    ])
}

pub fn with_tool_label(args: &serde_json::Value, label: Option<&str>) -> serde_json::Value {
    let Some(label) = label.map(str::trim).filter(|t| !t.is_empty()) else {
        return args.clone();
    };
    match args {
        serde_json::Value::Object(map) => {
            let mut map = map.clone();
            map.insert(
                "label".to_string(),
                serde_json::Value::String(label.to_string()),
            );
            serde_json::Value::Object(map)
        }
        _ => args.clone(),
    }
}

#[derive(Clone, Copy, Default)]
pub struct ToolDisplay<'a> {
    pub labels: Option<&'a std::collections::HashMap<String, String>>,
    pub previews: Option<&'a std::collections::HashMap<String, String>>,
}

impl<'a> ToolDisplay<'a> {
    pub fn label(self, name: &str) -> Option<&'a str> {
        self.labels.and_then(|m| m.get(name)).map(String::as_str)
    }

    pub fn preview(self, name: &str) -> Option<&'a str> {
        self.previews.and_then(|m| m.get(name)).map(String::as_str)
    }
}

pub fn format_tool_card_lines(
    name: &str,
    args: &serde_json::Value,
    cwd: Option<&Path>,
    label: Option<&str>,
    preview: Option<&str>,
) -> Vec<Line<'static>> {
    format_tool_call_lines(name, &with_tool_label(args, label), cwd, preview)
}

pub fn danger_note(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let segments = regex::Regex::new(r"[;&|\n]+").unwrap();
    let mut recursive_delete = false;
    for segment in segments.split(&lower) {
        let words: Vec<&str> = segment.split_whitespace().collect();
        let mut at = 0;
        while at < words.len()
            && (words[at] == "env" || (!words[at].starts_with('-') && words[at].contains('=')))
        {
            at += 1;
        }
        let Some(cmd) = words
            .get(at)
            .map(|w| w.trim_matches(|c: char| matches!(c, '(' | '`' | '$')))
        else {
            continue;
        };
        let args = &words[at + 1..];
        match cmd {
            "sudo" | "doas" => return Some("runs as root"),
            "mkfs" => return Some("formats a disk"),
            "dd" if args.iter().any(|a| a.starts_with("of=/dev/")) => {
                return Some("writes directly to a device");
            }
            "rm" => {
                let short: String = args
                    .iter()
                    .filter(|a| a.starts_with('-') && !a.starts_with("--"))
                    .flat_map(|a| a[1..].chars())
                    .collect();
                let recursive =
                    short.contains('r') || short.contains('R') || args.contains(&"--recursive");
                let force = short.contains('f') || args.contains(&"--force");
                if recursive && force {
                    return Some("deletes files recursively with force");
                }
                recursive_delete |= recursive;
            }
            "git"
                if args.first() == Some(&"push")
                    && args.iter().any(|a| {
                        matches!(*a, "--force" | "-f") || a.starts_with("--force-with-lease")
                    }) =>
            {
                return Some("force-pushes a branch");
            }
            "chmod"
                if args
                    .iter()
                    .any(|a| matches!(*a, "-r" | "-R" | "--recursive"))
                    && args.contains(&"777") =>
            {
                return Some("opens a tree to everyone");
            }
            _ => {}
        }
    }
    let pipe = regex::Regex::new(r"\|\s*(sudo\s+)?(sh|bash|zsh|dash|ksh)\b").unwrap();
    let fetch = regex::Regex::new(r"<\s*\(\s*(curl|wget)\b").unwrap();
    if pipe.is_match(&lower) || fetch.is_match(&lower) {
        return Some("pipes a download into a shell");
    }
    recursive_delete.then_some("deletes files recursively")
}

pub fn format_tool_call_lines(
    name: &str,
    args: &serde_json::Value,
    cwd: Option<&Path>,
    preview_path: Option<&str>,
) -> Vec<Line<'static>> {
    if name == "bash"
        && let Some(card) = kit_card::parse(args)
    {
        let mut lines = format_tool_card_lines(
            &card.def.name,
            &card.args,
            cwd,
            card.def.label.as_deref(),
            card.def.preview.as_deref(),
        );
        if let Some(head) = lines.first_mut().filter(|_| card.more > 0) {
            head.spans.push(Span::styled(
                format!(" \u{00b7} +{} more", card.more),
                Style::default().fg(crate::theme::theme().tool_dim),
            ));
        }
        return lines;
    }
    let bullet = Span::styled(
        format!("{} ", crate::tui::glyph("\u{2b22}", "#")),
        Style::default()
            .fg(tool_hue(name))
            .add_modifier(Modifier::BOLD),
    );
    let action_style = Style::default()
        .fg(crate::theme::theme().text_body)
        .add_modifier(Modifier::BOLD);
    let path_style = Style::default()
        .fg(crate::theme::theme().tool_path)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    let cmd_style = Style::default()
        .fg(crate::theme::theme().tool_command)
        .add_modifier(Modifier::BOLD);
    let dim_style = Style::default().fg(crate::theme::theme().tool_dim);

    let head = match name {
        "bash" => bash_header(args, bullet, action_style, cmd_style, dim_style),
        "write" => {
            let path = shorten_path(arg_path(args), cwd);
            let content = arg_content(args);
            let lines_count = content.lines().count();
            Line::from(vec![
                bullet,
                Span::styled("Wrote ", action_style),
                Span::styled(path, path_style),
                Span::styled(format!(" ({lines_count} lines)"), dim_style),
            ])
        }
        "edit" => {
            let path = shorten_path(arg_path(args), cwd);
            Line::from(vec![
                bullet,
                Span::styled("Edit ", action_style),
                Span::styled(path, path_style),
            ])
        }
        "read" => {
            let path = shorten_path(arg_path(args), cwd);
            let offset = args.get("offset").and_then(|v| v.as_u64());
            let limit = args.get("limit").and_then(|v| v.as_u64());
            let span_detail = match (offset, limit) {
                (Some(o), Some(l)) => format!(" (lines {o}-{})", o + l),
                (Some(o), None) => format!(" (line {o}+)"),
                _ => String::new(),
            };
            Line::from(vec![
                bullet,
                Span::styled("Read ", action_style),
                Span::styled(path, path_style),
                Span::styled(span_detail, dim_style),
            ])
        }
        "grep" | "find" => {
            let verb = if name == "find" { "Find " } else { "Grep " };
            let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
            let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let mut spans = vec![
                bullet,
                Span::styled(verb, action_style),
                Span::styled(format!("\"{pattern}\""), cmd_style),
            ];
            if !raw_path.is_empty() && raw_path != "." {
                spans.push(Span::styled(" in ", dim_style));
                spans.push(Span::styled(shorten_path(raw_path, cwd), path_style));
            }
            Line::from(spans)
        }
        "ls" => {
            let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            Line::from(vec![
                bullet,
                Span::styled("List ", action_style),
                Span::styled(shorten_path(raw_path, cwd), path_style),
            ])
        }
        n if mcp_parts(n).is_some() => {
            let mut spans = vec![
                bullet,
                Span::styled(tool_display_name(n, None), action_style),
            ];
            let preview = mcp_arg_preview(args);
            if !preview.is_empty() {
                spans.push(Span::styled(format!(" \u{b7} {preview}"), dim_style));
            }
            Line::from(spans)
        }
        other => {
            let headline = if gray_core::kit::is_kit_name(other) {
                humanize_tool_name(
                    args.get("action")
                        .and_then(|a| a.as_str())
                        .unwrap_or("tool"),
                )
            } else {
                tool_display_name(other, args.get("label").and_then(|v| v.as_str()))
            };

            let declared = preview_path.map(str::trim).filter(|t| !t.is_empty());
            if let Some(template) = declared.filter(|t| is_template(t)) {
                return template_header_lines(
                    bullet,
                    headline,
                    args,
                    template,
                    action_style,
                    dim_style,
                );
            }
            if let Some(preview_path) = declared
                && let Some(text) = preview_at(args, preview_path)
            {
                let shown = ellipsize_cells(&text);
                return vec![Line::from(vec![
                    bullet,
                    Span::styled(headline.clone(), action_style),
                    Span::raw(" "),
                    Span::styled(format!("\"{shown}\""), cmd_style),
                ])];
            }
            let path = shorten_path(arg_path(args), cwd);
            if !path.is_empty() {
                Line::from(vec![
                    bullet,
                    Span::styled(headline.clone(), action_style),
                    Span::raw(" "),
                    Span::styled(path, path_style),
                ])
            } else {
                let obj_args: Vec<(&String, &serde_json::Value)> = args
                    .as_object()
                    .map(|obj| obj.iter().filter(|(k, _)| *k != "label").collect())
                    .unwrap_or_default();
                let headline_idx = obj_args
                    .iter()
                    .position(|(_, v)| v.as_str().map(str::trim).is_some_and(|s| !s.is_empty()));
                let mut spans = vec![bullet, Span::styled(headline.clone(), action_style)];
                if let Some(i) = headline_idx {
                    let text = obj_args[i].1.as_str().unwrap().trim();
                    let shown = ellipsize_cells(text);
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(format!("\"{shown}\""), cmd_style));
                }
                let flags: Vec<String> = obj_args
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| Some(*i) != headline_idx)
                    .take(3)
                    .map(|(_, (k, v))| match v {
                        serde_json::Value::Bool(true) => (*k).clone(),
                        serde_json::Value::String(s) => {
                            let s = s.trim();
                            let cut = truncate_cmd(s);
                            if s.contains(char::is_whitespace) {
                                format!("{k}=\"{}\"", cut.trim_end())
                            } else {
                                format!("{k}={cut}")
                            }
                        }
                        serde_json::Value::Array(a) => format!("{k}=[{} items]", a.len()),
                        serde_json::Value::Object(_) => format!("{k}={{...}}"),
                        other => format!("{k}={other}"),
                    })
                    .collect();
                if !flags.is_empty() {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(flags.join(" "), dim_style));
                }
                Line::from(spans)
            }
        }
    };
    vec![head]
}

pub(crate) fn verbless_card(name: &str, args: &serde_json::Value) -> bool {
    if name != "bash" {
        return false;
    }
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("run");
    if matches!(action, "output" | "status" | "cancel" | "list") {
        return false;
    }
    let full = args
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let core = gray_tools::shell::label::core_command(gray_tools::shell::label::headline(full));
    kit_card::parse(args).is_some()
        || cli_card_command(core.command).is_some()
        || labeled_command(full, core.command)
            .is_some_and(|l| live_bash_verb(&format!("{} ", l.label)).is_none())
}

pub fn append_tool_duration(headers: &mut [Line<'static>], elapsed: std::time::Duration) {
    append_tool_duration_str(headers, &gray_tools::shell::view::format_elapsed(elapsed));
}

pub fn append_tool_duration_str(headers: &mut [Line<'static>], dur: &str) {
    let dur = match dur.ends_with("ms") {
        true => dur.to_string(),
        false => dur.replace('h', "h ").replace('m', "m "),
    };
    if let Some(line) = headers.first_mut() {
        line.spans.push(Span::styled(
            format!(" \u{00b7} {}", dur.trim_end()),
            Style::default().fg(crate::theme::theme().tool_dim),
        ));
    }
}

pub(crate) fn mcp_parts(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

fn mcp_arg_preview(args: &serde_json::Value) -> String {
    let first = args.as_object().and_then(|m| {
        m.values()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(|s| s.lines().next().unwrap_or(s).to_string())
    });
    let text = match first {
        Some(t) => t,
        None => match args.as_object() {
            Some(m) if m.is_empty() => return String::new(),
            None => return String::new(),
            _ => serde_json::to_string(args).unwrap_or_default(),
        },
    };
    ellipsize_cells(&text)
}

fn without_tool_namespace<'a>(name: &'a str, namespace: &str) -> &'a str {
    name.get(..namespace.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(namespace))
        .and_then(|_| name[namespace.len()..].strip_prefix(['_', '-']))
        .filter(|action| !action.is_empty())
        .unwrap_or(name)
}

fn tool_name_parts(name: &str) -> (Option<&str>, &str) {
    if let Some((server, tool)) = mcp_parts(name) {
        return (Some(server), without_tool_namespace(tool, server));
    }
    if let Some((group, action)) = name.split_once(['_', '-'])
        && !group.is_empty()
        && !action.is_empty()
    {
        return (Some(group), action);
    }
    (None, name)
}

pub(crate) fn tool_display_name(name: &str, label: Option<&str>) -> String {
    if gray_core::kit::is_kit_name(name) {
        return "Tool".to_string();
    }
    let (namespace, action) = tool_name_parts(name);
    let Some(label) = label.map(str::trim).filter(|label| !label.is_empty()) else {
        return humanize_tool_name(action);
    };
    if let Some(namespace) = namespace {
        let (prefix, rest) = label.split_once(char::is_whitespace).unwrap_or((label, ""));
        let key = |b: u8| b.to_ascii_lowercase();
        if prefix
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(key)
            .eq(namespace.bytes().filter(u8::is_ascii_alphanumeric).map(key))
        {
            let rest = rest.trim_start();
            return if rest.is_empty() {
                humanize_tool_name(action)
            } else {
                rest.to_string()
            };
        }
    }
    label.to_string()
}

pub(crate) fn humanize_tool_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut capitalize = true;
    for ch in name.chars() {
        if ch == '_' || ch == '-' {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            capitalize = true;
        } else if capitalize {
            out.extend(ch.to_uppercase());
            capitalize = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        name.to_string()
    } else {
        out
    }
}
pub mod ask_card;
mod diff;

pub use diff::{DiffHunk, DiffLine, DiffTag, parse_diff_hunks, render_diff_hunks};
pub(crate) use diff::{highlight_line_spans, wrap_body_line};

static TOOL_DEFS: std::sync::RwLock<
    std::collections::BTreeMap<String, gray_core::message::ToolDef>,
> = std::sync::RwLock::new(std::collections::BTreeMap::new());

pub fn note_tool_defs(defs: &[gray_core::message::ToolDef]) {
    let mut known = TOOL_DEFS.write().unwrap_or_else(|e| e.into_inner());
    for def in defs {
        known.insert(def.name.clone(), def.clone());
    }
}

pub fn tool_may_render_body(tool_name: &str) -> bool {
    tool_name != "read"
        && !TOOL_DEFS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(tool_name)
            .is_some_and(|def| def.hide_body)
}

mod kit_card;
mod plain;
mod subagent;
mod web;

pub use plain::{format_tool_call_lines_plain, format_tool_result_plain_with_context};

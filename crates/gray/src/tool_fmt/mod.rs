use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::path::Path;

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

fn truncate_cmd(cmd: &str) -> &str {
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

fn extract_partial_scalar(
    name: &str,
    raw: &str,
    cap: usize,
    preview: Option<&str>,
) -> Option<serde_json::Value> {
    let key = match name {
        "bash" => "command",
        _ => preview
            .and_then(first_placeholder_key)
            .filter(|key| find_key_value_start(raw, key).is_some())
            .unwrap_or_else(|| scalar_key(name, raw)),
    };
    let from = find_key_value_start(raw, key)?;
    let (value, _closed) = decode_partial_string(&raw[from..], cap)?;
    let mut obj = serde_json::Map::with_capacity(1);
    obj.insert(key.to_string(), serde_json::Value::String(value));
    Some(serde_json::Value::Object(obj))
}

fn first_placeholder_key(spec: &str) -> Option<&str> {
    let open = spec.find('{')?;
    let inner = &spec[open + 1..spec[open + 1..].find('}')? + open + 1];
    let path = inner.split('|').next()?.trim();
    path.split('.')
        .next()
        .map(str::trim)
        .filter(|k| !k.is_empty())
}

fn scalar_key(name: &str, raw: &str) -> &'static str {
    match name {
        "read" | "write" | "edit" | "ls" => "path",
        "grep" | "find" => "pattern",
        _ => {
            let path_pos = raw.find("\"path\"").map(|i| (i, "path"));
            let pattern_pos = raw.find("\"pattern\"").map(|i| (i, "pattern"));
            let command_pos = raw.find("\"command\"").map(|i| (i, "command"));
            [path_pos, pattern_pos, command_pos]
                .into_iter()
                .flatten()
                .min_by_key(|(i, _)| *i)
                .map(|(_, k)| k)
                .unwrap_or("path")
        }
    }
}

fn find_key_value_start(raw: &str, key: &str) -> Option<usize> {
    let quoted = format!("\"{key}\"");
    let mut search = raw;
    let mut base = 0usize;
    loop {
        let rel = search.find(quoted.as_str())?;
        let mut i = base + rel + quoted.len();
        let b = raw.as_bytes();
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n' || b[i] == b'\r') {
            i += 1;
        }
        if i < b.len() && b[i] == b':' {
            i += 1;
            while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n' || b[i] == b'\r') {
                i += 1;
            }
            if i < b.len() && b[i] == b'"' {
                return Some(i + 1);
            }
            return None;
        }
        base += rel + quoted.len();
        search = &raw[base..];
    }
}

fn decode_partial_string(raw: &str, cap: usize) -> Option<(String, bool)> {
    let mut out = String::new();
    let mut len = 0;
    let mut chars = raw.chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            closed = true;
            break;
        }
        if c != '\\' {
            out.push(c);
        } else {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => break,
            }
        }
        len += 1;
        if len > cap {
            return None;
        }
    }
    if out.is_empty() && !closed {
        return None;
    }
    Some((out, closed))
}

enum CommandBody {
    Heredoc {
        body: String,
        target: Option<String>,
    },
    Script(String),
}

fn command_body(command: &str) -> Option<CommandBody> {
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

fn sole_heredoc(command: &str) -> Option<(String, Option<String>)> {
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

pub fn preview_at(args: &serde_json::Value, spec: &str) -> Option<String> {
    if !is_template(spec) {
        return dot_path_at(args, spec);
    }
    let (head, detail) = render_template(args, spec);
    let parts: Vec<String> = std::iter::once(head)
        .chain(detail)
        .filter(|s| !s.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(PREVIEW_SEP))
}

fn dot_path_at(args: &serde_json::Value, path: &str) -> Option<String> {
    let mut cur = args;
    for key in path.split('.').map(str::trim).filter(|k| !k.is_empty()) {
        cur = cur.as_object()?.get(key)?;
    }
    cur.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

const PREVIEW_SEP: &str = " \u{b7} ";

fn is_template(spec: &str) -> bool {
    spec.contains('{')
}

fn render_template(args: &serde_json::Value, spec: &str) -> (String, Option<String>) {
    let (first, second) = split_template_lines(spec);
    let head = render_segments(args, first);
    let detail = second
        .map(|line| render_segments(args, &line))
        .filter(|s| !s.is_empty());
    (head, detail)
}

fn split_template_lines(spec: &str) -> (&str, Option<String>) {
    let real = spec.find('\n').map(|at| (at, 1));
    let escaped = spec.find("\\n").map(|at| (at, 2));
    let cut = match (real, escaped) {
        (Some(r), Some(e)) => Some(if r.0 < e.0 { r } else { e }),
        (r, e) => r.or(e),
    };
    match cut {
        None => (spec, None),
        Some((at, len)) => {
            let rest = spec[at + len..].replace("\\n", " ").replace('\n', " ");
            (&spec[..at], Some(rest))
        }
    }
}

fn render_segments(args: &serde_json::Value, line: &str) -> String {
    line.split(PREVIEW_SEP)
        .filter_map(|segment| render_segment(args, segment))
        .collect::<Vec<_>>()
        .join(PREVIEW_SEP)
}

fn render_segment(args: &serde_json::Value, segment: &str) -> Option<String> {
    let mut out = String::new();
    let mut placeholders = 0usize;
    let mut filled = false;
    let mut rest = segment;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open + 1..].find('}').map(|c| open + 1 + c) else {
            break;
        };
        out.push_str(&rest[..open]);
        let text = placeholder_text(args, &rest[open + 1..close]);
        filled |= !text.is_empty();
        out.push_str(&text);
        placeholders += 1;
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    if placeholders > 0 && !filled {
        return None;
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_string())
}

fn placeholder_text(args: &serde_json::Value, inner: &str) -> String {
    let (path, filter) = match inner.split_once('|') {
        Some((path, filter)) => (path, filter.trim()),
        None => (inner, ""),
    };
    if filter == "count" {
        return path
            .split('.')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .try_fold(args, |cur, k| cur.get(k))
            .and_then(|v| v.as_array())
            .map(|a| a.len().to_string())
            .unwrap_or_default();
    }
    let raw = value_text(args, path);
    match filter {
        "model" => model_display_name(&one_line(&raw)),
        "verb" => one_line(&raw)
            .split('_')
            .find(|w| !w.is_empty())
            .unwrap_or_default()
            .to_string(),
        "firstline" => raw
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(ellipsize_cells)
            .unwrap_or_default(),
        "full" => full_text(&raw),
        _ => one_line(&raw),
    }
}

fn value_text(args: &serde_json::Value, path: &str) -> String {
    let keys: Vec<&str> = path
        .split('.')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .collect();
    let mut cur = args;
    for (i, key) in keys.iter().enumerate() {
        if let Some(items) = cur.as_array() {
            let rest = keys[i..].join(".");
            return items
                .iter()
                .map(|item| value_text(item, &rest))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        match cur.as_object().and_then(|obj| obj.get(*key)) {
            Some(next) => cur = next,
            None => return String::new(),
        }
    }
    match cur {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(scalar_item_text)
            .collect::<Vec<_>>()
            .join(", "),
        serde_json::Value::Null | serde_json::Value::Object(_) => String::new(),
    }
}

fn scalar_item_text(item: &serde_json::Value) -> Option<String> {
    let text = match item {
        serde_json::Value::String(s) => one_line(s),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn full_text(text: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() && kept.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        kept.push(line);
    }
    while kept.last().is_some_and(|l| l.is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn ellipsize_cells(text: &str) -> String {
    let cut = truncate_cmd(text);
    if cut.len() < text.len() {
        format!("{}\u{2026}", cut.trim_end())
    } else {
        cut.to_string()
    }
}

fn model_display_name(id: &str) -> String {
    let id = id.trim();
    let friendly = crate::setup::friendly_model_name(id);
    let short = friendly
        .strip_prefix("Claude ")
        .unwrap_or(friendly.as_str())
        .trim();
    if short.is_empty() {
        id.to_string()
    } else {
        short.to_string()
    }
}

fn template_header_lines(
    bullet: Span<'static>,
    headline: String,
    args: &serde_json::Value,
    template: &str,
    action_style: Style,
    dim_style: Style,
) -> Vec<Line<'static>> {
    let indent = " ".repeat(crate::text_width::display_width(&bullet.content));
    let (head, detail) = render_template(args, template);
    let mut first = vec![bullet, Span::styled(headline, action_style)];
    if !head.is_empty() {
        first.push(Span::raw(" "));
        first.push(Span::styled(ellipsize_cells(&head), dim_style));
    }
    let mut lines = vec![Line::from(first)];
    if let Some(detail) = detail {
        if detail_is_full(template) || detail.contains('\n') {
            for text in detail.lines() {
                lines.push(Line::from(vec![
                    Span::raw(indent.clone()),
                    Span::styled(text.trim_end().to_string(), dim_style),
                ]));
            }
        } else {
            lines.push(Line::from(vec![
                Span::raw(indent),
                Span::styled(ellipsize_cells(&detail), dim_style),
            ]));
        }
    }
    lines
}

fn detail_is_full(template: &str) -> bool {
    let Some(detail) = split_template_lines(template).1 else {
        return false;
    };
    let mut rest = detail.as_str();
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open + 1..].find('}').map(|c| open + 1 + c) else {
            return false;
        };
        if rest[open + 1..close]
            .split_once('|')
            .is_some_and(|(_, filter)| filter.trim() == "full")
        {
            return true;
        }
        rest = &rest[close + 1..];
    }
    false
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
                let recursive = short.contains('r')
                    || short.contains('R')
                    || args.iter().any(|a| *a == "--recursive");
                let force = short.contains('f') || args.iter().any(|a| *a == "--force");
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
                    && args.iter().any(|a| *a == "777") =>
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
    let mut head = head;
    if name == "bash"
        && let Some(note) = args
            .get("command")
            .and_then(|v| v.as_str())
            .and_then(danger_note)
    {
        head.spans.push(Span::styled(
            format!(" \u{b7} \u{26a0} {note}"),
            Style::default()
                .fg(crate::theme::theme().error)
                .add_modifier(Modifier::BOLD),
        ));
    }
    vec![head]
}

fn bash_header(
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

struct LabeledCommand {
    label: String,
    shown: String,
    after: Option<String>,
}

fn labeled_command(full: &str, command: &str) -> Option<LabeledCommand> {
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

fn cli_card_command(command: &str) -> Option<&str> {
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

pub fn is_background_bash(name: &str, args: Option<&serde_json::Value>) -> bool {
    name == "bash"
        && args
            .and_then(|a| a.get("background"))
            .and_then(|v| v.as_bool())
            == Some(true)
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

fn humanize_bash_notices(text: &str) -> String {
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

pub fn render_code_block(content: &str, path: Option<&Path>) -> Vec<Line<'static>> {
    let syntect = gray_markdown::get_syntect();
    let mut highlighter = path.and_then(|p| syntect.highlight_lines_by_file_path(p));
    render_numbered_lines(&content.lines().collect::<Vec<_>>(), &mut highlighter)
}

fn prettify_output(trimmed: &str) -> (String, Option<&'static str>) {
    let head = trimmed
        .trim_start()
        .get(..9)
        .unwrap_or(trimmed.trim_start())
        .to_ascii_lowercase();
    if head.starts_with("<!doctype") || head.starts_with("<html") {
        return (trimmed.replace("><", ">\n<"), Some("html"));
    }
    if head.starts_with("<?xml") {
        return (trimmed.replace("><", ">\n<"), Some("xml"));
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Ok(pretty) = serde_json::to_string_pretty(&v)
    {
        return (pretty, Some("json"));
    }
    (trimmed.to_string(), None)
}

fn numbered_line(
    line_num: usize,
    text: &str,
    highlighter: &mut Option<gray_markdown::syntect::easy::HighlightLines<'_>>,
    gutter_width: usize,
) -> Line<'static> {
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(
            format!("{line_num:>gutter_width$} | "),
            Style::default().fg(crate::theme::theme().diff_gutter),
        ),
    ];
    spans.extend(highlight_line_spans(
        &expand_tabs(text),
        highlighter,
        gray_markdown::get_syntect(),
        None,
    ));
    Line::from(spans)
}

fn omitted_marker(line: &str) -> Option<(usize, usize, usize)> {
    let rest = line.trim().strip_prefix("[\u{2026} lines ")?;
    let (first, rest) = rest.split_once('\u{2013}')?;
    let (last, rest) = rest.split_once(" of ")?;
    let total = rest.strip_suffix(" omitted]")?;
    let num = |s: &str| s.replace(',', "").parse::<usize>().ok();
    Some((num(first)?, num(last)?, num(total)?))
}

fn render_numbered_lines(
    raw_lines: &[&str],
    highlighter: &mut Option<gray_markdown::syntect::easy::HighlightLines<'_>>,
) -> Vec<Line<'static>> {
    const MAX_LINES_TO_SHOW: usize = 40;
    const HEAD: usize = 18;
    const TAIL: usize = 6;
    let total = raw_lines.len();
    if total == 0 {
        return Vec::new();
    }
    let marker = raw_lines.iter().position(|l| omitted_marker(l).is_some());
    let marker_info = marker.and_then(|i| omitted_marker(raw_lines[i]));
    let real_total = marker_info.map_or(total, |(_, _, t)| t);
    let gutter_width = real_total.to_string().len().max(3);
    let real_num = |idx: usize| match (marker, marker_info) {
        (Some(m), Some((_, last, _))) if idx > m => last + (idx - m),
        _ => idx + 1,
    };
    let push_line =
        |lines: &mut Vec<Line<'static>>,
         idx: usize,
         line_text: &str,
         highlighter: &mut Option<gray_markdown::syntect::easy::HighlightLines<'_>>| {
            if Some(idx) == marker {
                let gutter_pad = " ".repeat(gutter_width + 3);
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::raw(gutter_pad),
                    Span::styled(
                        line_text.trim().to_string(),
                        Style::default()
                            .fg(crate::theme::theme().tool_dim)
                            .add_modifier(Modifier::ITALIC),
                    ),
                ]));
                return;
            }
            lines.push(numbered_line(
                real_num(idx),
                line_text,
                highlighter,
                gutter_width,
            ));
        };
    let mut lines = Vec::new();

    if total > MAX_LINES_TO_SHOW {
        for (idx, line_text) in raw_lines.iter().take(HEAD).enumerate() {
            push_line(&mut lines, idx, line_text, highlighter);
        }
        let omitted = real_total.saturating_sub(HEAD + TAIL);
        let gutter_pad = " ".repeat(gutter_width + 3);
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::raw(gutter_pad),
            Span::styled(
                format!("… +{omitted} lines of {real_total} · /last shows more"),
                Style::default()
                    .fg(crate::theme::theme().tool_dim)
                    .add_modifier(Modifier::ITALIC),
            ),
        ]));
        for (idx, line_text) in raw_lines.iter().enumerate().skip(total - TAIL) {
            push_line(&mut lines, idx, line_text, highlighter);
        }
        return lines;
    }
    for (idx, line_text) in raw_lines.iter().enumerate() {
        push_line(&mut lines, idx, line_text, highlighter);
    }

    lines
}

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

fn strip_shell_fence(trimmed: &str) -> String {
    let mut lines: Vec<&str> = trimmed.lines().collect();
    if let Some(idx) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("<untrusted-output"))
        && idx <= 3
    {
        lines.remove(idx);
    }
    let near_end = lines.len().saturating_sub(5);
    if let Some(idx) = lines
        .iter()
        .rposition(|l| l.trim() == "</untrusted-output>")
        .or_else(|| {
            lines
                .iter()
                .rposition(|l| l.trim() == "<\\/untrusted-output>")
                .filter(|idx| *idx >= near_end)
        })
    {
        lines.remove(idx);
    }

    let mut owned: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    for l in owned.iter_mut().take(2) {
        *l = drop_log_field(l);
    }
    owned
        .join("\n")
        .replace("<\\/untrusted-output>", "</untrusted-output>")
}

fn drop_success_header(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    let head_end = lines
        .iter()
        .position(|l| l.trim_start().starts_with("<untrusted-output"))
        .unwrap_or(lines.len().min(1));
    let is_header = |l: &str| {
        let first = l.trim().split(" \u{00b7} ").next().unwrap_or("");
        first == "no output" || first == "CR folded for display"
    };
    match lines[..head_end].iter().position(|l| is_header(l)) {
        Some(i) => {
            let mut kept = lines.clone();
            kept.remove(i);
            kept.join("\n")
        }
        None => output.to_string(),
    }
}

pub(crate) fn plain_tool_output(
    tool_name: &str,
    args: Option<&serde_json::Value>,
    output: &str,
) -> String {
    if tool_name == "bash" {
        let output = drop_view_echo(args, output.trim());
        strip_bash_summary(&strip_shell_fence(&humanize_bash_notices(
            &drop_success_header(output),
        )))
    } else {
        strip_shell_fence(output.trim())
    }
}

fn strip_bash_summary(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.first().is_some_and(|l| bash_exit_label(l).is_some()) {
        lines.remove(0);
    }
    lines.retain(|l| !(l.starts_with("[exit code: ") && l.ends_with(']')));
    lines.join("\n").trim().to_string()
}

fn bash_exit_label(line: &str) -> Option<&str> {
    let label = line.trim().split(" \u{00b7} ").next()?;
    let code = label.strip_prefix("exit ")?;
    code.split(' ')
        .next()
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .then_some(label)
}

pub fn shows_as_error(name: &str, output: &str, is_error: bool) -> bool {
    let command_ran = || {
        output.lines().any(|l| {
            l == "<untrusted-output>"
                || bash_exit_label(l).is_some()
                || l.contains(" failed (exit ")
        })
    };
    is_error && !(name == "bash" && command_ran())
}

pub(crate) fn failed_exit_label(name: &str, output: &str) -> Option<String> {
    output
        .trim_start()
        .lines()
        .next()
        .filter(|_| name == "bash")
        .and_then(bash_exit_label)
        .filter(|label| !label.starts_with("exit 0"))
        .map(str::to_string)
}

pub fn append_bash_exit(headers: &mut [Line<'static>], name: &str, output: &str) {
    let Some(line) = headers.first_mut() else {
        return;
    };
    let Some(exit) = failed_exit_label(name, output) else {
        return;
    };
    line.spans.push(Span::styled(
        format!(" \u{00b7} {exit}"),
        Style::default().fg(crate::theme::theme().error),
    ));
}

fn drop_log_field(header: &str) -> String {
    const SEP: &str = " \u{00b7} ";
    let Some(start) = header.find(" \u{00b7} log ") else {
        return header.to_string();
    };
    let rest = &header[start + SEP.len()..];
    match rest.find(SEP) {
        Some(end) => format!("{}{}", &header[..start], &rest[end..]),
        None => header[..start].to_string(),
    }
}

pub fn format_tool_result_lines_with_context(
    tool_name: &str,
    args: Option<&serde_json::Value>,
    output: &str,
    is_error: bool,
    cwd: Option<&Path>,
) -> Vec<Line<'static>> {
    if shows_as_error(tool_name, output, is_error) {
        let trimmed = output.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let mut lines = Vec::new();

        for (i, l) in trimmed.lines().take(8).enumerate() {
            let prefix = if i == 0 {
                "    \u{2717}   "
            } else {
                "        "
            };
            lines.push(Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(crate::theme::theme().diff_del_fg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    (*l).to_string(),
                    Style::default().fg(crate::theme::theme().diff_del_fg),
                ),
            ]));
        }
        return lines;
    }

    if let Some(lines) = subagent::subagent_body(tool_name, output) {
        return lines;
    }

    let raw_path = args.map(arg_path).unwrap_or("");
    let path_buf = if !raw_path.is_empty() {
        Some(if let Some(c) = cwd {
            c.join(raw_path)
        } else {
            Path::new(raw_path).to_path_buf()
        })
    } else {
        None
    };
    let file_path = path_buf.as_deref();

    if tool_name == "edit" || output.starts_with("--- ") || output.contains("@@ ") {
        let hunks = parse_diff_hunks(output);
        if !hunks.is_empty() {
            return render_diff_hunks(&hunks, file_path, cwd);
        }
        return Vec::new();
    }

    if tool_name == "write" {
        let content = args.map(arg_content).unwrap_or("");
        if !content.is_empty() {
            return render_code_block(content, file_path);
        }
        return Vec::new();
    }

    if !tool_may_render_body(tool_name) {
        return Vec::new();
    }

    let mut trimmed = plain_tool_output(tool_name, args, output);
    let hints = take_bash_hints(&mut trimmed);
    let card = args
        .filter(|_| tool_name == "bash")
        .and_then(kit_card::parse);
    let failed = output.lines().next().and_then(bash_exit_label).is_some();
    let target = match &card {
        Some(card) if !failed && (card.more == 0 || card.same) => card.def.name.as_str(),
        _ => tool_name,
    };
    if card.as_ref().is_some_and(|c| c.more == 0) && !tool_may_render_body(target) {
        return Vec::new();
    }
    let mut rows = if trimmed.is_empty() {
        Vec::new()
    } else if let Some(lines) = subagent::subagent_body(target, &trimmed) {
        lines
    } else if let Some(lines) = web::web_body(target, &trimmed) {
        lines
    } else {
        let (pretty, token) = prettify_output(&trimmed);
        let syntect = gray_markdown::get_syntect();
        let mut highlighter = token.and_then(|t| syntect.highlight_lines_for_token(t));
        render_numbered_lines(&pretty.lines().collect::<Vec<_>>(), &mut highlighter)
    };

    if tool_name == "bash"
        && let Some(cmd) = args.and_then(|a| a.get("command")).and_then(|v| v.as_str())
        && card.as_ref().is_none_or(|c| c.more > 0)
        && let Some(shown) = command_body(cmd)
    {
        let mut code = match shown {
            CommandBody::Heredoc { body, target } => {
                let hp = target.map(|t| match cwd {
                    Some(c) => c.join(&t),
                    None => std::path::PathBuf::from(&t),
                });
                render_code_block(&body, hp.as_deref())
            }
            CommandBody::Script(script) => {
                let syntect = gray_markdown::get_syntect();
                let mut highlighter = syntect.highlight_lines_for_token("bash");
                let script = kit_card::hide_program(&script);
                render_numbered_lines(&script.lines().collect::<Vec<_>>(), &mut highlighter)
            }
        };
        if !rows.is_empty() {
            code.push(Line::default());
        }
        code.append(&mut rows);
        rows = code;
    }
    for hint in hints {
        rows.push(Line::from(Span::styled(
            hint,
            Style::default().fg(crate::theme::theme().tool_dim),
        )));
    }
    rows
}

fn take_bash_hints(text: &mut String) -> Vec<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut hints: Vec<String> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Read more: ") || t.starts_with("Search all ") {
            hints.push(t.to_string());
        } else {
            kept.push(line);
        }
    }
    if hints.is_empty() {
        return hints;
    }
    *text = kept.join("\n").trim().to_string();
    hints
}

fn drop_view_echo<'a>(args: Option<&serde_json::Value>, output: &'a str) -> &'a str {
    let viewed = args
        .and_then(|a| a.get("command"))
        .and_then(|v| v.as_str())
        .is_some_and(|c| {
            gray_tools::shell::tools::bash::viewed_paths(
                gray_tools::shell::label::core_command(c).command,
            )
            .is_some()
        });
    let (first, rest) = output.split_once('\n').unwrap_or((output, ""));
    if viewed
        && first.starts_with("Shown: ")
        && !first.contains("; skipped:")
        && !first.contains("(showing first")
    {
        rest.trim_start()
    } else {
        output
    }
}

mod kit_card;
mod plain;
mod subagent;
mod web;

pub use plain::{format_tool_call_lines_plain, format_tool_result_plain_with_context};

#[cfg(test)]
mod partial_string_tests {
    use super::*;

    #[test]
    fn cap_counts_characters() {
        assert_eq!(
            decode_partial_string(r"é\né", 3),
            Some(("é\né".to_string(), false))
        );
        assert_eq!(decode_partial_string("éééé", 3), None);
    }

    #[test]
    fn a_long_string_is_read_in_one_pass() {
        let raw = "x".repeat(1_000_000);
        let start = std::time::Instant::now();
        assert!(decode_partial_string(&raw, usize::MAX).is_some());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}

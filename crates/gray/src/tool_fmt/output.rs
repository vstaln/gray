use super::*;

pub fn render_code_block(content: &str, path: Option<&Path>) -> Vec<Line<'static>> {
    let syntect = gray_markdown::get_syntect();
    let mut highlighter = path.and_then(|p| syntect.highlight_lines_by_file_path(p));
    render_numbered_lines(&content.lines().collect::<Vec<_>>(), &mut highlighter)
}

pub(super) fn prettify_output(trimmed: &str) -> (String, Option<&'static str>) {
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

pub(super) fn render_numbered_lines(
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

pub(super) fn strip_shell_fence(trimmed: &str) -> String {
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

pub(super) fn drop_log_field(header: &str) -> String {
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

use super::*;

pub(super) fn extract_partial_scalar(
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

pub(super) fn is_template(spec: &str) -> bool {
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

pub(super) fn ellipsize_cells(text: &str) -> String {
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

pub(super) fn template_header_lines(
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

use gray_markdown::decode_html_entities_text;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::BTreeMap;

const SNIPPET_CHARS: usize = 200;

pub(super) fn web_body(tool_name: &str, trimmed: &str) -> Option<Vec<Line<'static>>> {
    match tool_name {
        "web_search" => search_body(trimmed),
        "web_fetch" => Some(super::render_numbered_lines(
            &fetch_body_text(trimmed).lines().collect::<Vec<_>>(),
            &mut None,
        )),
        _ => None,
    }
}

fn search_body(trimmed: &str) -> Option<Vec<Line<'static>>> {
    let (pretty, _) = super::prettify_output(trimmed);
    if pretty.contains("\"results\": []") {
        return Some(vec![Line::from("  no results")]);
    }
    let mut lines = Vec::new();
    let mut result = BTreeMap::new();
    for line in pretty.lines().chain(["}"]) {
        let line = line.trim();
        if line.starts_with('}') {
            push_result(&mut lines, &std::mem::take(&mut result));
        } else if let Ok(serde_json::Value::Object(field)) =
            serde_json::from_str(&format!("{{{}}}", line.trim_end_matches(',')))
        {
            for (key, value) in field {
                if let Some(text) = value.as_str() {
                    let text = decode_html_entities_text(text);
                    result.insert(key, text.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
        }
    }
    (!lines.is_empty()).then_some(lines)
}

fn push_result(lines: &mut Vec<Line<'static>>, result: &BTreeMap<String, String>) {
    let theme = crate::theme::theme();
    let Some(url) = result.get("url") else {
        return;
    };
    if !lines.is_empty() {
        lines.push(Line::default());
    }
    let title = result.get("title").filter(|t| !t.is_empty()).unwrap_or(url);
    lines.push(Line::from(vec![
        Span::raw("  "),
        Span::styled(
            title.clone(),
            Style::default()
                .fg(theme.text_body)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::raw("  "),
        Span::styled(url.clone(), Style::default().fg(theme.tool_dim)),
    ]));
    if let Some(snippet) = result.get("snippet").filter(|s| !s.is_empty()) {
        let mut shown: String = snippet.chars().take(SNIPPET_CHARS).collect();
        if shown.len() < snippet.len() {
            shown = format!("{}\u{2026}", shown.trim_end());
        }
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(shown, Style::default().fg(theme.text_muted)),
        ]));
    }
}

fn fetch_body_text(trimmed: &str) -> String {
    const MAX_CHARS: usize = 2000;
    let decoded = decode_html_entities_text(trimmed);
    if decoded.chars().count() <= MAX_CHARS {
        return decoded;
    }
    let mut cut = decoded
        .char_indices()
        .nth(MAX_CHARS)
        .map(|(i, _)| i)
        .unwrap_or(decoded.len());

    if let Some((ws, _)) = decoded[..cut]
        .char_indices()
        .rev()
        .take(200)
        .find(|(_, c)| c.is_whitespace())
    {
        cut = ws;
    }
    let remaining = decoded[cut..].chars().count();
    format!("{}\n… +{remaining} chars", decoded[..cut].trim_end())
}

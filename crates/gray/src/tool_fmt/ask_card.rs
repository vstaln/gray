use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

const INDENT: &str = "  ";
const ARROW_PAD: &str = "    ";

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct AskedRow {
    pub question: String,
    pub answers: Vec<String>,
}

pub fn asked_header(n: usize) -> Line<'static> {
    let theme = crate::theme::theme();
    let mut spans = vec![
        Span::styled(
            format!("{} ", crate::tui::glyph("\u{2b22}", "#")),
            Style::default()
                .fg(theme.tool_accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "Asked",
            Style::default()
                .fg(theme.text_body)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    if n > 1 {
        spans.push(Span::styled(
            format!(" {n} questions"),
            Style::default().fg(theme.tool_dim),
        ));
    }
    Line::from(spans)
}

pub fn asked_lines(rows: &[AskedRow], fallback: &str) -> Vec<Line<'static>> {
    let theme = crate::theme::theme();
    let q_style = Style::default().fg(theme.text_body);
    let arrow_style = Style::default().fg(theme.tool_dim);
    let a_style = Style::default()
        .fg(theme.tool_command)
        .add_modifier(Modifier::BOLD);
    let none_style = Style::default()
        .fg(theme.tool_dim)
        .add_modifier(Modifier::ITALIC);

    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            lines.push(Line::from(""));
        }
        for r in row.question.trim().lines() {
            lines.push(Line::from(vec![
                Span::raw(INDENT),
                Span::styled(r.to_string(), q_style),
            ]));
        }
        let picked: Vec<String> = row
            .answers
            .iter()
            .map(|s| match s.strip_prefix("user_note: ") {
                Some(note) => format!("note: {note}"),
                None => s.clone(),
            })
            .collect();
        let (text, style) = if picked.is_empty() {
            (fallback.to_string(), none_style)
        } else {
            (picked.join(" \u{b7} "), a_style)
        };
        for (j, r) in text.lines().enumerate() {
            let lead = if j == 0 {
                Span::styled(
                    format!("{INDENT}{} ", crate::tui::glyph("\u{2192}", ">")),
                    arrow_style,
                )
            } else {
                Span::raw(ARROW_PAD)
            };
            lines.push(Line::from(vec![lead, Span::styled(r.to_string(), style)]));
        }
    }
    lines
}

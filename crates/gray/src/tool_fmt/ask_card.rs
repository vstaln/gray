use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

const INDENT: &str = "  ";
const ARROW_PAD: &str = "    ";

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

    let term_w = crossterm::terminal::size()
        .map(|(w, _)| w as usize)
        .unwrap_or(100)
        .max(40);
    let q_w = term_w.saturating_sub(4 + INDENT.len()).max(20);
    let a_w = term_w.saturating_sub(4 + ARROW_PAD.len()).max(20);

    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            lines.push(Line::from(""));
        }
        for r in wrap(row.question.trim(), q_w) {
            lines.push(Line::from(vec![
                Span::raw(INDENT),
                Span::styled(r, q_style),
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
        for (j, r) in wrap(&text, a_w).into_iter().enumerate() {
            let lead = if j == 0 {
                Span::styled(
                    format!("{INDENT}{} ", crate::tui::glyph("\u{2192}", ">")),
                    arrow_style,
                )
            } else {
                Span::raw(ARROW_PAD)
            };
            lines.push(Line::from(vec![lead, Span::styled(r, style)]));
        }
    }
    lines
}

fn wrap(text: &str, w: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let sep = usize::from(!cur.is_empty());
            if cur.width() + sep + word.width() <= w {
                if sep == 1 {
                    cur.push(' ');
                }
                cur.push_str(word);
                continue;
            }
            if !cur.is_empty() {
                rows.push(std::mem::take(&mut cur));
            }
            let mut piece = String::new();
            for c in word.chars() {
                if piece.width() + c.to_string().width() > w {
                    rows.push(std::mem::take(&mut piece));
                }
                piece.push(c);
            }
            cur = piece;
        }
        rows.push(cur);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}

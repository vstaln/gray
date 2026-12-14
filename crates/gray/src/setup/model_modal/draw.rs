use super::*;

pub(crate) const RECOMMENDED_HEAD: usize = 5;

pub(super) fn bar_soft() -> ratatui::style::Color {
    use ratatui::style::Color;
    match crate::theme::theme().accent {
        Color::Rgb(r, g, b) => Color::Rgb(
            (r as f32 * 0.45) as u8,
            (g as f32 * 0.45) as u8,
            (b as f32 * 0.45) as u8,
        ),
        c => c,
    }
}

pub(crate) fn meter_spans(
    levels: &[&'static str],
    level: &'static str,
    selected: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::style::Style;
    use ratatui::text::Span;
    let t = crate::theme::theme();
    let fg = |c: ratatui::style::Color| Style::default().fg(c);
    let (cell, hollow) = ("■", "□");
    let fill = meter_fill(levels, level, METER_W);
    let pos = levels.iter().position(|l| *l == level);
    let (on, on_dim) = (t.on_selection, bar_soft());
    let sel = |s: Style| {
        if selected { s.bg(t.accent) } else { s }
    };
    let arrow = |live: bool| {
        sel(fg(if selected {
            if live { on } else { on_dim }
        } else if live {
            t.accent
        } else {
            t.text_faint
        }))
    };
    let (left, right) = if selected {
        ("← ", " →")
    } else {
        ("  ", "  ")
    };
    vec![
        Span::styled(left, arrow(pos.is_some_and(|p| p > 0))),
        Span::styled(
            cell.repeat(fill),
            sel(fg(if selected { on } else { t.text_muted })),
        ),
        Span::styled(
            hollow.repeat(METER_W - fill),
            sel(fg(if selected { on_dim } else { t.text_faint })),
        ),
        Span::styled(right, arrow(pos.is_some_and(|p| p + 1 < levels.len()))),
        Span::styled(" ", sel(Style::default())),
        Span::styled(
            format!("{:<7}", effort_label(level)),
            sel(fg(if selected { on } else { t.text_muted })),
        ),
    ]
}

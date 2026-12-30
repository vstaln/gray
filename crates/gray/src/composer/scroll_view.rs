use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::SharedTui;
use crate::setup::BackgroundSnapshot;

struct Chrome {
    box_lines: Vec<Line<'static>>,
    footer: Line<'static>,
    view_h: usize,
}

fn chrome(bg: &BackgroundSnapshot, w: usize, h: usize) -> Chrome {
    let theme = crate::theme::theme();
    let chips = crate::composer::draw::attachment_cells(&bg.attachments, &bg.prompt_text);
    let ibox =
        crate::composer::draw::build_input_box(&bg.prompt_text, 0, w, None, None, &chips, None);
    let box_lines = ibox.lines;

    let (_, max_label) = crate::setup::context::model_context_info(&bg.model_name);
    let ctx_display = format!(
        "{}/{}",
        crate::setup::context::format_context_length(bg.used_tokens),
        max_label
    );
    let cache_display = bg
        .cache_hit_rate
        .map(|rate| format!(" · {:.1}% cache", rate * 100.0))
        .unwrap_or_default();
    let model_display = crate::setup::context::friendly_model_name(&bg.model_name);
    let show_effort = !bg.model_name.is_empty()
        && crate::setup::context::model_supports_reasoning(
            &crate::setup::context::active_models_scope(),
            &bg.model_name,
        ) != Some(false);
    let right_text = if show_effort {
        let effort_display = if bg.thinking_effort.is_empty() {
            "high"
        } else {
            &bg.thinking_effort
        };
        format!("{model_display} · {effort_display}")
    } else {
        model_display.clone()
    };
    let left_len = 2 + ctx_display.chars().count() + cache_display.chars().count();
    let pad_len = w.saturating_sub(left_len + right_text.chars().count());
    let footer = Line::from(vec![
        Span::styled("  ", Style::default().fg(theme.text_dim)),
        Span::styled(ctx_display, Style::default().fg(theme.text_dim)),
        Span::styled(cache_display, Style::default().fg(theme.text_dim)),
        Span::raw(" ".repeat(pad_len)),
        Span::styled(right_text, Style::default().fg(theme.text_dim)),
    ]);

    let view_h = h.saturating_sub(box_lines.len() + 2).max(1);
    Chrome {
        box_lines,
        footer,
        view_h,
    }
}

fn indicator_line(
    above: usize,
    first: usize,
    last: usize,
    total: usize,
    w: usize,
) -> Line<'static> {
    let theme = crate::theme::theme();
    let text = if above > 0 {
        format!(" ↑ {above} lines above · {first}–{last} of {total} · esc to close")
    } else {
        format!(" {first}–{last} of {total} · esc to close")
    };
    Line::from(Span::styled(
        crate::text_width::fit_chars(&text, w),
        Style::default().fg(theme.text_dim),
    ))
}

fn draw(
    frame: &mut ratatui::Frame,
    bg: &BackgroundSnapshot,
    lines: &[Line<'static>],
    top: usize,
) -> usize {
    let area = frame.area();
    let w = area.width as usize;
    let h = area.height as usize;
    frame.render_widget(
        Block::default().style(Style::default().bg(crate::theme::theme().window())),
        area,
    );
    let chrome = chrome(bg, w, h);
    let view_h = chrome.view_h;
    let max_top = lines.len().saturating_sub(view_h);
    let top = top.min(max_top);
    let mut y = area.y;
    for i in 0..view_h {
        let line = lines
            .get(top + i)
            .cloned()
            .unwrap_or_else(|| Line::from(""));
        frame.render_widget(
            Paragraph::new(line),
            ratatui::layout::Rect::new(area.x, y, area.width, 1),
        );
        y += 1;
    }
    let first = top + 1;
    let last = (top + view_h).min(lines.len());
    frame.render_widget(
        Paragraph::new(indicator_line(top, first, last, lines.len(), w)),
        ratatui::layout::Rect::new(area.x, y, area.width, 1),
    );
    y += 1;
    for line in chrome.box_lines {
        if y >= area.y + area.height {
            break;
        }
        frame.render_widget(
            Paragraph::new(line),
            ratatui::layout::Rect::new(area.x, y, area.width, 1),
        );
        y += 1;
    }
    if y < area.y + area.height {
        frame.render_widget(
            Paragraph::new(chrome.footer),
            ratatui::layout::Rect::new(area.x, y, area.width, 1),
        );
    }
    top
}

pub(crate) fn run(shared: &SharedTui) -> anyhow::Result<()> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, poll, read};
    use std::time::Duration;

    let bg = shared.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
    let (_session, mut terminal) = crate::setup::open_modal_queued()?;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut top = usize::MAX;
    let mut size = (0u16, 0u16);
    let mut dirty = true;
    loop {
        let term = terminal.size()?;
        if (term.width, term.height) != size {
            size = (term.width, term.height);
            let w = size.0.max(20) as usize;
            lines =
                super::transcript::layout_history(&bg.history_entries, w, size.1, bg.hide_thinking);
            let view_h = chrome(&bg, w, size.1 as usize).view_h;
            let max_top = lines.len().saturating_sub(view_h);
            let page = view_h.saturating_sub(1).max(1);
            top = if top == usize::MAX {
                max_top.saturating_sub(page)
            } else {
                top.min(max_top)
            };
            dirty = true;
        }
        let w = size.0.max(20) as usize;
        let view_h = chrome(&bg, w, size.1 as usize).view_h;
        let page = view_h.saturating_sub(1).max(1);
        let max_top = lines.len().saturating_sub(view_h);
        if std::mem::take(&mut dirty) {
            let mut drawn = top;
            terminal.draw(|frame| drawn = draw(frame, &bg, &lines, top))?;
            top = drawn;
        }

        if crate::composer::input::stdin_gone() {
            return Ok(());
        }
        if !poll(Duration::from_millis(250))? {
            continue;
        }
        let event = read()?;
        dirty = true;
        let Event::Key(k) = event else {
            if matches!(event, Event::Resize(..)) {
                size = (0, 0);
            }
            continue;
        };
        if k.kind == KeyEventKind::Release {
            dirty = false;
            continue;
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            KeyCode::PageUp => top = top.saturating_sub(page),
            KeyCode::PageDown => {
                if top >= max_top {
                    return Ok(());
                }
                top = (top + page).min(max_top);
            }
            KeyCode::Up | KeyCode::Char('k') => top = top.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                if top >= max_top {
                    return Ok(());
                }
                top = (top + 1).min(max_top);
            }
            KeyCode::Home => top = 0,
            KeyCode::End => top = max_top,
            _ => return Ok(()),
        }
        top = top.min(max_top);
    }
}

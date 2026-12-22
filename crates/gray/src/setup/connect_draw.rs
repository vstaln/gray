use super::connect::ConnectColors;
use super::*;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

fn centered_dialog(
    frame: &mut Frame,
    area: Rect,
    w: u16,
    h: u16,
    min_w: u16,
    min_h: u16,
    colors: &ConnectColors,
) -> Rect {
    let w = w
        .min(area.width.saturating_sub(4))
        .max(min_w)
        .min(area.width);
    let h = h
        .min(area.height.saturating_sub(2))
        .max(min_h)
        .min(area.height);
    let x = (area.width.saturating_sub(w)) / 2;
    let y = (area.height.saturating_sub(h)) / 3;
    let rect = Rect::new(x, y, w, h);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Block::default().style(Style::default().bg(colors.box_bg)),
        rect,
    );
    Rect::new(x + 3, y + 1, w.saturating_sub(6), h.saturating_sub(2))
}

fn render_header_esc(frame: &mut Frame, inner: Rect, title: &str, colors: &ConnectColors) {
    let pad_len =
        (inner.width as usize).saturating_sub(title.chars().count() + "esc".chars().count());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                title,
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(" ".repeat(pad_len), Style::default().bg(colors.box_bg)),
            Span::styled(
                "esc",
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
        ])),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
}

fn footer_key_spans<'a>(keys: &[(&'a str, &'a str)], colors: &ConnectColors) -> Vec<Span<'a>> {
    keys.iter()
        .flat_map(|(k, v)| {
            [
                Span::styled(
                    *k,
                    Style::default()
                        .fg(crate::theme::theme().text_bright)
                        .add_modifier(Modifier::BOLD)
                        .bg(colors.box_bg),
                ),
                Span::styled(*v, Style::default().fg(colors.text_dim).bg(colors.box_bg)),
            ]
        })
        .collect()
}

fn render_footer(frame: &mut Frame, inner: Rect, spans: Vec<Span<'_>>) {
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
    );
}

fn render_note_or_status(
    frame: &mut Frame,
    inner: Rect,
    status_msg: &Option<String>,
    note: &str,
    colors: &ConnectColors,
) {
    let (text, style) = match status_msg {
        Some(msg) => (
            format!(" \u{2022} {msg}"),
            Style::default()
                .fg(crate::theme::theme().error)
                .bg(colors.box_bg),
        ),
        None => (
            note.to_string(),
            Style::default()
                .fg(crate::theme::theme().text_dim)
                .bg(colors.box_bg),
        ),
    };
    let width = inner.width.max(1) as usize;
    let rows = (text.chars().count().div_ceil(width)).clamp(1, 2) as u16;
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(text, style)))
            .wrap(ratatui::widgets::Wrap { trim: true }),
        Rect::new(inner.x, inner.y + 5, inner.width, rows),
    );
}

fn render_input_row(frame: &mut Frame, inner: Rect, content: Line, colors: &ConnectColors) {
    let rect = Rect::new(inner.x, inner.y + 3, inner.width, 1);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(content).style(Style::default().bg(colors.input_bg)),
        rect,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_selecting(
    frame: &mut Frame,
    area: Rect,
    all_items: &[ConnectItem],
    filter: &str,
    sel: usize,
    scroll_top: &mut usize,
    config: &Config,
    auth: &std::collections::BTreeMap<String, catalog::AuthEntry>,
    colors: &ConnectColors,
) {
    let filtered: Vec<&ConnectItem> = all_items
        .iter()
        .filter(|item| {
            let f = filter.to_lowercase();
            f.is_empty()
                || item.name.to_lowercase().contains(&f)
                || item.id.to_lowercase().contains(&f)
                || item.sublabel.to_lowercase().contains(&f)
        })
        .collect();
    let inner = centered_dialog(frame, area, 68, 18, 42, 10, colors);

    render_header_esc(frame, inner, "Connect a provider", colors);

    let search_line = if filter.is_empty() {
        Line::from(vec![
            Span::styled(
                "Search: ",
                Style::default()
                    .fg(colors.accent_peach)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                "Type to filter providers...",
                Style::default()
                    .fg(crate::theme::theme().text_dim)
                    .bg(colors.box_bg),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(
                "Search: ",
                Style::default()
                    .fg(colors.accent_peach)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                filter,
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                "▎",
                Style::default().fg(colors.accent_peach).bg(colors.box_bg),
            ),
        ])
    };
    frame.render_widget(
        Paragraph::new(search_line),
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
    );

    let list_y = inner.y + 3;
    let list_h = inner.height.saturating_sub(4) as usize;
    let mut rows = Vec::new();
    for (idx, item) in filtered.iter().enumerate() {
        rows.push(Some(idx));
        if super::catalog::is_custom_id(&item.id) && idx + 1 < filtered.len() && list_h > 1 {
            rows.push(None);
        }
    }

    if filtered.is_empty() {
        let empty_msg = Paragraph::new(Line::from(vec![Span::styled(
            "  No matching providers found",
            Style::default().fg(colors.text_dim).bg(colors.box_bg),
        )]));
        frame.render_widget(empty_msg, Rect::new(inner.x, list_y + 1, inner.width, 1));
    } else {
        let safe_sel = sel.min(filtered.len().saturating_sub(1));
        let selected_row = rows
            .iter()
            .position(|row| *row == Some(safe_sel))
            .unwrap_or(0);
        if selected_row < *scroll_top {
            *scroll_top = selected_row;
        } else if selected_row >= *scroll_top + list_h {
            *scroll_top = selected_row.saturating_sub(list_h.saturating_sub(1));
        }

        for (r, row) in rows.iter().skip(*scroll_top).take(list_h).enumerate() {
            let Some(idx) = *row else {
                let rule = "─".repeat(inner.width as usize);
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        rule,
                        Style::default().fg(colors.text_dim).bg(colors.box_bg),
                    ))),
                    Rect::new(inner.x, list_y + r as u16, inner.width, 1),
                );
                continue;
            };

            let item = filtered[idx];
            let is_selected = idx == safe_sel;

            let is_connected = item.is_connected(config, auth);

            let check_glyph = if is_connected { "✓ " } else { "  " };

            let sub = if item.sublabel.is_empty() {
                String::new()
            } else {
                format!(" {}", item.sublabel)
            };

            let lead = if is_selected { "›" } else { " " };
            let raw_content = format!("{lead}{check_glyph}{}{sub}", item.name);
            let fill = (inner.width as usize).saturating_sub(raw_content.chars().count());
            let full_row_str = format!("{}{}", raw_content, " ".repeat(fill));

            let row_line = if is_selected {
                Line::from(Span::styled(
                    full_row_str,
                    Style::default()
                        .fg(crate::theme::theme().on_selection)
                        .bg(colors.accent_peach)
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                let check_span = if is_connected {
                    Span::styled(
                        " ✓ ",
                        Style::default()
                            .fg(crate::theme::theme().success)
                            .add_modifier(Modifier::BOLD)
                            .bg(colors.box_bg),
                    )
                } else {
                    Span::styled("   ", Style::default().bg(colors.box_bg))
                };
                let name_span = Span::styled(
                    &item.name,
                    Style::default()
                        .fg(crate::theme::theme().text_bright)
                        .add_modifier(Modifier::BOLD)
                        .bg(colors.box_bg),
                );
                let sub_span = Span::styled(
                    sub,
                    Style::default()
                        .fg(crate::theme::theme().text_dim)
                        .bg(colors.box_bg),
                );
                let pad_span = Span::styled(" ".repeat(fill), Style::default().bg(colors.box_bg));
                Line::from(vec![check_span, name_span, sub_span, pad_span])
            };

            frame.render_widget(
                Paragraph::new(row_line),
                Rect::new(inner.x, list_y + r as u16, inner.width, 1),
            );
        }
    }

    let mut footer_spans =
        footer_key_spans(&[("↑↓ ", "navigate    "), ("enter ", "select")], colors);

    if filtered
        .get(sel.min(filtered.len().saturating_sub(1)))
        .is_some_and(|item| super::connect::is_removable(item, config, auth))
    {
        footer_spans.extend([
            Span::styled(
                "    ",
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
            Span::styled(
                "shift+enter ",
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                "remove",
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
        ]);
    }
    render_footer(frame, inner, footer_spans);
}

pub(crate) fn render_confirm_remove(
    frame: &mut Frame,
    area: Rect,
    item: &ConnectItem,
    colors: &ConnectColors,
) {
    let dialog_w = 64.min(area.width.saturating_sub(4)).max(40).min(area.width);
    let dialog_h = 9.min(area.height.saturating_sub(2)).max(7).min(area.height);
    let dialog_x = (area.width.saturating_sub(dialog_w)) / 2;
    let dialog_y = (area.height.saturating_sub(dialog_h)) / 3;
    let dialog_rect = Rect::new(dialog_x, dialog_y, dialog_w, dialog_h);

    frame.render_widget(Clear, dialog_rect);
    frame.render_widget(
        Block::default().style(Style::default().bg(colors.box_bg)),
        dialog_rect,
    );

    let pad_x = 3u16;
    let inner_w = dialog_w.saturating_sub(pad_x * 2);
    let inner = Rect::new(
        dialog_x + pad_x,
        dialog_y + 1,
        inner_w,
        dialog_h.saturating_sub(2),
    );

    let title_str = "Remove provider";
    let esc_str = "esc";
    let pad_len =
        (inner.width as usize).saturating_sub(title_str.chars().count() + esc_str.chars().count());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                title_str,
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(" ".repeat(pad_len), Style::default().bg(colors.box_bg)),
            Span::styled(
                esc_str,
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
        ])),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );

    let rows = [
        Line::from(vec![Span::styled(
            format!("Remove {}?", item.name),
            Style::default()
                .fg(crate::theme::theme().accent)
                .add_modifier(Modifier::BOLD)
                .bg(colors.box_bg),
        )]),
        Line::from(vec![Span::styled(
            format!(" {}", item.base_url),
            Style::default()
                .fg(crate::theme::theme().text_dim)
                .bg(colors.box_bg),
        )]),
        Line::from(vec![Span::styled(
            "The stored API key will be deleted.",
            Style::default().fg(colors.text_dim).bg(colors.box_bg),
        )]),
    ];
    for (i, row) in rows.iter().enumerate() {
        frame.render_widget(
            Paragraph::new(row.clone()),
            Rect::new(inner.x, inner.y + 2 + i as u16, inner.width, 1),
        );
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "enter ",
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                "confirm    ",
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
            Span::styled(
                "esc ",
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.box_bg),
            ),
            Span::styled(
                "cancel",
                Style::default().fg(colors.text_dim).bg(colors.box_bg),
            ),
        ])),
        Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
    );
}

pub(crate) fn render_entering_url(
    frame: &mut Frame,
    area: Rect,
    url_buf: &str,
    suggestions: &[&super::context::LocalEndpointSuggestion],
    sel: usize,
    status_msg: &Option<String>,
    colors: &ConnectColors,
) {
    let shown = suggestions.len().min(8) as u16;
    let inner = centered_dialog(frame, area, 64, 13 + shown, 40, 8, colors);

    render_header_esc(frame, inner, "Custom Provider", colors);
    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            "Provider: Custom (OpenAI-compatible)",
            Style::default().fg(colors.text_dim).bg(colors.box_bg),
        )])),
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
    );

    let input_content = if url_buf.is_empty() {
        Line::from(vec![Span::styled(
            " Paste or type base URL (https://…/v1)...",
            Style::default()
                .fg(crate::theme::theme().text_dim)
                .bg(colors.input_bg),
        )])
    } else {
        Line::from(vec![
            Span::styled(
                format!(" {url_buf}"),
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD)
                    .bg(colors.input_bg),
            ),
            Span::styled(
                "▎",
                Style::default().fg(colors.accent_peach).bg(colors.input_bg),
            ),
        ])
    };

    render_input_row(frame, inner, input_content, colors);
    render_note_or_status(
        frame,
        inner,
        status_msg,
        " (Route suffixes like /chat/completions are trimmed)",
        colors,
    );

    for (i, suggestion) in suggestions.iter().take(8).enumerate() {
        let is_selected = i == sel && !suggestions.is_empty();
        let y = inner.y + 7 + i as u16;
        if y >= inner.y + inner.height.saturating_sub(1) {
            break;
        }
        let badge = if suggestion.running { " ●" } else { "  " };
        let name = format!(" {:<10}", suggestion.name);
        let url = format!(" {}", suggestion.url);
        let row_line = if is_selected {
            let raw = format!("{badge}{name}{url}");
            let fill = (inner.width as usize).saturating_sub(raw.chars().count());
            Line::from(Span::styled(
                format!("{raw}{}", " ".repeat(fill)),
                Style::default()
                    .fg(crate::theme::theme().on_selection)
                    .bg(colors.accent_peach)
                    .add_modifier(Modifier::BOLD),
            ))
        } else {
            let badge_span = if suggestion.running {
                Span::styled(
                    badge,
                    Style::default()
                        .fg(crate::theme::theme().success)
                        .bg(colors.box_bg),
                )
            } else {
                Span::styled(badge, Style::default().bg(colors.box_bg))
            };
            Line::from(vec![
                badge_span,
                Span::styled(
                    name,
                    Style::default()
                        .fg(crate::theme::theme().text_bright)
                        .add_modifier(Modifier::BOLD)
                        .bg(colors.box_bg),
                ),
                Span::styled(
                    url,
                    Style::default()
                        .fg(crate::theme::theme().text_dim)
                        .bg(colors.box_bg),
                ),
            ])
        };
        frame.render_widget(
            Paragraph::new(row_line),
            Rect::new(inner.x, y, inner.width, 1),
        );
    }

    let mut footer = footer_key_spans(&[("enter ", "continue")], colors);
    if !suggestions.is_empty() {
        footer = footer_key_spans(
            &[
                ("↑↓ ", "pick    "),
                ("tab ", "fill    "),
                ("enter ", "continue"),
            ],
            colors,
        );
    }
    render_footer(frame, inner, footer);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_entering_key(
    frame: &mut Frame,
    area: Rect,
    item: &ConnectItem,
    key_buf: &str,
    existing_key: &Option<String>,
    env_var: Option<&str>,
    status_msg: &Option<String>,
    colors: &ConnectColors,
) {
    let provider_line = format!("Provider: {}", item.name);
    let provenance = env_var.map(|var| format!(" (from ${var})"));
    let get_a_key =
        crate::setup::presets::key_url(&item.id).map(|url| format!(" Get a key: {url}"));
    let action_label = if existing_key.is_some() {
        "update"
    } else {
        "submit"
    };
    let note = " (Key stored securely in ~/.gray/auth.json)";
    let status_line = status_msg
        .as_ref()
        .map(|msg| format!(" \u{2022} {msg}"))
        .unwrap_or_else(|| note.to_string());
    let input_width = if key_buf.is_empty() {
        existing_key.as_ref().map_or(
            if super::catalog::is_custom_id(&item.id) {
                " Paste or type API key (Enter to skip)...".chars().count()
            } else {
                " Paste or type API key...".chars().count()
            },
            |k| {
                mask_key_pretty(k).chars().count()
                    + "  \u{00b7} Enter to keep, paste to replace".chars().count()
                    + 1
            },
        )
    } else {
        key_buf.chars().count() + 1
    };
    let longest = [
        "API Key Configuration".chars().count() + "esc".chars().count(),
        provider_line.chars().count(),
        input_width,
        status_line.chars().count(),
        provenance.as_ref().map_or(0, |s| s.chars().count()),
        get_a_key.as_ref().map_or(0, |s| s.chars().count()),
        "enter ".chars().count() + action_label.chars().count(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0) as u16;

    let hint_rows = u16::from(provenance.is_some()) + u16::from(get_a_key.is_some());
    let inner = centered_dialog(
        frame,
        area,
        (longest + 6).max(64),
        10 + hint_rows.saturating_sub(1),
        40,
        8,
        colors,
    );

    render_header_esc(frame, inner, "API Key Configuration", colors);
    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            provider_line,
            Style::default().fg(colors.text_dim).bg(colors.box_bg),
        )])),
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
    );

    let input_content = if key_buf.is_empty() {
        if let Some(existing) = existing_key.as_ref() {
            let masked = mask_key_pretty(existing);
            Line::from(vec![
                Span::styled(
                    format!(" {masked}"),
                    Style::default()
                        .fg(crate::theme::theme().text_soft)
                        .bg(colors.input_bg),
                ),
                Span::styled(
                    "  \u{00b7} Enter to keep, paste to replace",
                    Style::default()
                        .fg(crate::theme::theme().text_dim)
                        .bg(colors.input_bg),
                ),
            ])
        } else if super::catalog::is_custom_id(&item.id) {
            Line::from(vec![Span::styled(
                " Paste or type API key (Enter to skip)...",
                Style::default()
                    .fg(crate::theme::theme().text_dim)
                    .bg(colors.input_bg),
            )])
        } else {
            Line::from(vec![Span::styled(
                " Paste or type API key...",
                Style::default()
                    .fg(crate::theme::theme().text_dim)
                    .bg(colors.input_bg),
            )])
        }
    } else {
        let masked = "•".repeat(key_buf.chars().count());
        Line::from(vec![Span::styled(
            format!(" {masked}"),
            Style::default()
                .fg(crate::theme::theme().text_bright)
                .add_modifier(Modifier::BOLD)
                .bg(colors.input_bg),
        )])
    };

    render_input_row(frame, inner, input_content, colors);

    render_note_or_status(frame, inner, status_msg, note, colors);

    let footer_y = inner.y + inner.height.saturating_sub(1);
    for (i, hint) in [provenance, get_a_key].into_iter().flatten().enumerate() {
        let hint_y = inner.y + 6 + i as u16;
        if hint_y >= footer_y {
            break;
        }
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                hint,
                Style::default()
                    .fg(crate::theme::theme().text_dim)
                    .bg(colors.box_bg),
            ))),
            Rect::new(inner.x, hint_y, inner.width, 1),
        );
    }

    render_footer(
        frame,
        inner,
        footer_key_spans(&[("enter ", action_label)], colors),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_authorizing_plugin(
    frame: &mut Frame,
    area: Rect,
    item: &ConnectItem,
    verification_uri: Option<&str>,
    status_msg: Option<&str>,
    elapsed: std::time::Duration,
    can_sign_in: bool,
    colors: &ConnectColors,
) {
    let failed = status_msg.and_then(|m| m.strip_prefix(LOGIN_FAILED));
    let status = failed
        .or(status_msg)
        .unwrap_or("Checking your terminal login");
    let uri = verification_uri.unwrap_or("");
    let spin = if failed.is_some() {
        '✗'
    } else if crate::tui::unicode_safe() {
        "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
            .chars()
            .nth((elapsed.as_millis() / 80) as usize % 10)
            .unwrap_or('⠋')
    } else {
        "|/-\\"
            .chars()
            .nth((elapsed.as_millis() / 80) as usize % 4)
            .unwrap_or('|')
    };
    let status = format!("{spin} {status}");

    let text_w = 68u16
        .min(area.width.saturating_sub(4))
        .saturating_sub(6)
        .max(1);
    let status_rows = (status.chars().count() as u16).div_ceil(text_w).clamp(1, 8);
    let uri_rows = if uri.is_empty() {
        0
    } else {
        (uri.chars().count() as u16).div_ceil(text_w).clamp(1, 12)
    };
    let dialog_h = if uri.is_empty() {
        7 + status_rows - 1
    } else {
        8 + status_rows + uri_rows
    };
    let inner = centered_dialog(frame, area, 68, dialog_h, 42, 6, colors);
    let title = format!("Connect \u{2014} {}", item.name);
    render_header_esc(frame, inner, &title, colors);
    let status_style = if failed.is_some() {
        Style::default()
            .fg(crate::theme::theme().error)
            .bg(colors.box_bg)
    } else {
        Style::default()
            .fg(crate::theme::theme().text_bright)
            .bg(colors.box_bg)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(status, status_style)))
            .wrap(ratatui::widgets::Wrap { trim: true }),
        Rect::new(inner.x, inner.y + 2, inner.width, status_rows),
    );
    let mut lines = vec![];

    if !uri.is_empty() {
        lines.push(Line::from(vec![Span::styled(
            uri,
            Style::default().fg(colors.text_dim).bg(colors.box_bg),
        )]));
        lines.push(Line::from(""));
    }
    let keys: &[(&str, &str)] = if can_sign_in {
        &[("enter ", "sign in    "), ("esc ", "cancel")]
    } else {
        &[("esc ", "cancel")]
    };
    lines.push(Line::from(footer_key_spans(keys, colors)));

    let body = Rect::new(
        inner.x,
        inner.y + 3 + status_rows,
        inner.width,
        inner.height.saturating_sub(3 + status_rows),
    );
    frame.render_widget(
        Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }),
        body,
    );
}

pub(crate) const LOGIN_FAILED: &str = "\u{0}failed:";

pub(crate) fn signing_in_area(area: Rect) -> Rect {
    let outer = signing_in_frame(area);
    Rect::new(
        outer.x + 1,
        outer.y + 1,
        outer.width.saturating_sub(2),
        outer.height.saturating_sub(3),
    )
}

fn signing_in_frame(area: Rect) -> Rect {
    let w = area.width.saturating_sub(4).clamp(1, 100);
    let h = area.height.saturating_sub(2).clamp(1, 24);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 3,
        w,
        h,
    )
}

pub(crate) fn render_signing_in(
    frame: &mut Frame,
    area: Rect,
    pane: &mut super::login_pty::PtyPane,
    colors: &ConnectColors,
) {
    pane.tick(signing_in_area(area));
    let outer = signing_in_frame(area);
    let body = Rect::new(
        outer.x,
        outer.y,
        outer.width,
        outer.height.saturating_sub(1),
    );
    pane.draw(frame, body);
    let keys: &[(&str, &str)] = if pane.exited() {
        &[("enter ", "return")]
    } else if pane.link().is_some() {
        &[("ctrl+o ", "open link    "), ("esc ", "cancel")]
    } else {
        &[("esc ", "cancel")]
    };
    let footer = Rect::new(outer.x, body.y + body.height, outer.width, 1);
    frame.render_widget(Clear, footer);
    frame.render_widget(
        Paragraph::new(Line::from(footer_key_spans(keys, colors)))
            .style(Style::default().bg(colors.box_bg)),
        footer,
    );
}

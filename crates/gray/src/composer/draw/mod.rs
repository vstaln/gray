use std::time::Duration;

use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::{MIN_VIEWPORT_H, PANEL_ROWS, Tui};
use crate::text_width::display_width;

mod ask;
pub(crate) mod widgets;

pub(crate) use widgets::{
    HomeRows, InputCell, build_input_box, chip_cells, home_band_h, needs_seam,
    queued_preview_lines, shimmer_spans, status_dock_h, tail_block_h, tail_gap_h,
    tail_starts_blank,
};

pub(crate) fn desired_viewport_h(
    status_h: u16,
    queued_h: u16,
    live_h: u16,
    box_rows: u16,
    panel_h: u16,
    footer_h: u16,
    max_h: u16,
) -> u16 {
    (status_h + queued_h + live_h + box_rows + panel_h + footer_h).clamp(MIN_VIEWPORT_H, max_h)
}

pub(crate) fn attachment_cells(attachments: &[std::path::PathBuf], text: &str) -> Vec<InputCell> {
    let t = crate::theme::theme();
    let mut open = std::collections::HashMap::<String, usize>::new();
    for (_, name) in crate::repl::attachments::attachment_markers(text) {
        *open.entry(name).or_default() += 1;
    }
    let parts: Vec<(&str, String)> = attachments
        .iter()
        .filter(
            |path| match open.get_mut(&crate::repl::attachments::attachment_label(path)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            },
        )
        .map(|path| {
            let kind = crate::repl::attachments::attachment_kind(path).label();
            (kind, crate::repl::attachments::attachment_label(path))
        })
        .collect();
    let chips: Vec<(&str, &str)> = parts.iter().map(|(k, n)| (*k, n.as_str())).collect();
    chip_cells(
        &chips,
        Style::default().fg(t.text_bright).bg(t.input_bg),
        Style::default().fg(t.text_muted).bg(t.surface_bg),
        Style::default().bg(t.surface_bg),
    )
}

pub(crate) fn popup_rows(matches: usize, room: u16) -> usize {
    matches
        .min(PANEL_ROWS)
        .min(usize::from(room.saturating_sub(1)))
}

pub(crate) fn viewport_cap(rows: u16) -> u16 {
    rows.saturating_sub(2).max(MIN_VIEWPORT_H)
}

pub(crate) fn widget_row_cap(screen_h: u16) -> u16 {
    (screen_h.saturating_mul(2) / 5).max(4)
}

pub(crate) fn footer_paint_row(footer_y: u16, area: Rect) -> Option<u16> {
    (area.height > 0).then(|| footer_y.min(area.y + area.height - 1))
}

pub(crate) fn band_budget(screen_h: u16, reserved_rows: u16) -> u16 {
    screen_h.saturating_sub(reserved_rows)
}

pub(crate) fn trim_to_allowance(counts: &mut [u16], allowance: u16) {
    let mut left = allowance;
    for count in counts.iter_mut() {
        let keep = left.min(*count);
        *count = keep;
        left = left.saturating_sub(keep);
    }
}

fn effort_segment_text(effort_display: &str, composite: bool) -> String {
    match composite {
        false => effort_display.to_string(),
        true => String::new(),
    }
}

pub(crate) fn continue_ghost(
    allow_empty_submit: bool,
    is_task_running: bool,
    text: &str,
) -> Option<&'static str> {
    (allow_empty_submit && !is_task_running && text.trim().is_empty())
        .then_some(crate::repl::CONTINUE_GHOST)
}

pub(crate) fn footer_badge_visible(model: &str, snapshot: Option<bool>) -> bool {
    !model.is_empty()
        && snapshot.unwrap_or_else(|| {
            let scope = crate::setup::context::active_models_scope();
            crate::setup::context::model_supports_reasoning(&scope, model) != Some(false)
        })
}

pub(crate) fn draw(tui: &mut Tui) -> anyhow::Result<()> {
    tui.status_line_seen = crate::statusline::version();

    if tui.batch_depth > 0 {
        return Ok(());
    }
    frame(tui, true)
}

pub(crate) fn settle_band(tui: &mut Tui) -> anyhow::Result<()> {
    frame(tui, false)
}

fn frame(tui: &mut Tui, paint: bool) -> anyhow::Result<()> {
    if tui.modal_open {
        return Ok(());
    }
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let screen_size = ratatui::layout::Size::new(cols, rows);
    let w = cols as usize;
    let stream_tail: Vec<Line<'static>> = tui.stream_tail_rows(w);

    let text = tui.textarea.text().to_string();
    let cursor = tui.textarea.cursor().min(text.len());

    let suggestion = crate::ghost::shown(&text, tui.is_task_running);
    let ghost = continue_ghost(tui.allow_empty_submit, tui.is_task_running, &text)
        .or(suggestion.as_deref());
    let model_display = tui
        .model_label
        .clone()
        .unwrap_or_else(|| crate::setup::friendly_model_name(&tui.model_name));
    let line_cfg = crate::statusline::config();
    let effort_seg = line_cfg
        .left()
        .iter()
        .chain(line_cfg.right().iter())
        .any(|s| s == "effort");
    let show_effort = footer_badge_visible(&tui.model_name, tui.turn_show_effort);
    let effort_display = if !show_effort || tui.thinking_effort == "off" {
        String::new()
    } else {
        tui.thinking_effort.clone()
    };
    let model_text = match effort_display.chars().next() {
        Some(c)
            if !effort_seg
                && tui.model_label_parts.is_none()
                && !model_display
                    .to_lowercase()
                    .contains(&tui.thinking_effort.to_lowercase()) =>
        {
            let rest = &effort_display[c.len_utf8()..];
            format!("{model_display} {}{rest}", c.to_uppercase())
        }
        _ => model_display.clone(),
    };
    let (home_model_name, home_model_tail) = tui
        .model_label_parts
        .as_ref()
        .map(|parts| {
            (
                parts.iter().map(|(t, _)| t.as_str()).collect::<String>(),
                String::new(),
            )
        })
        .unwrap_or_else(|| {
            if effort_display.is_empty()
                || model_display
                    .to_lowercase()
                    .contains(&tui.thinking_effort.to_lowercase())
            {
                (model_display.clone(), String::new())
            } else {
                (model_display.clone(), format!(" {effort_display}"))
            }
        });
    let home = tui.is_home().then_some(HomeRows {
        notice: tui.home_notice.as_deref(),
        stats: tui.plugin_stats.as_deref(),
        model: Some(home_model_name.as_str()),
        model_tail: (!home_model_tail.is_empty()).then_some(home_model_tail.as_str()),
        above: tui.home_update.as_deref(),
        quality_of_life: tui.home_quality_of_life.as_deref(),
        session: tui.home_session.as_deref(),
    });
    let home_mode = home.is_some();

    let footer_h: u16 = u16::from(!home_mode);

    let needs_seam = needs_seam(&tui.transcript) && !tail_starts_blank(&stream_tail);
    let hint = tui.hint_active().map(str::to_string);
    let dock_live = tui.status.is_some() || hint.is_some();
    let status_hint_h =
        u16::from(tui.status.is_some() && hint.is_some() && tui.hint_line.is_none());
    let tail_gap = tail_gap_h(dock_live, &stream_tail);
    let thinking_gap =
        tui.status.is_some() && stream_tail.is_empty() && tui.between_thinking_lines();
    let status_h: u16 = if home_mode {
        u16::from(needs_seam) + u16::from(dock_live) + status_hint_h
    } else if tui.ask_modal.is_some() {
        u16::from(needs_seam)
    } else {
        status_dock_h(dock_live, needs_seam, thinking_gap, status_hint_h)
    };

    let seam_h: u16 = u16::from(needs_seam);
    let n = tui.queued_inputs.len() + tui.queued_sends.len();
    let queued_est: u16 = if n == 0 {
        0
    } else {
        1 + n.min(3) as u16 + u16::from(n > 3) + 1
    };
    let search_h: u16 = u16::from(tui.search.is_some());

    let ask_full: Vec<Line<'static>> = tui
        .ask_modal
        .as_ref()
        .map(|m| ask::ask_lines(m, w, usize::MAX))
        .unwrap_or_default();
    let ask_est = ask_full.len().min(u16::MAX as usize) as u16;

    let live_tail_counts: Vec<usize> = tui
        .live_tools
        .iter()
        .take(super::MAX_LIVE_TOOLS)
        .map(|t| t.tail.rows().len())
        .collect();
    let mut live_wrapped: Vec<Line<'static>> = Vec::new();
    let mut live_wrapped_is_tail: Vec<bool> = Vec::new();
    {
        let mut card = 0usize;
        let mut pos_in_card = 0usize;
        for l in tui.live_tool_rows(w) {
            let is_tail = pos_in_card > 0;
            for r in crate::composer::transcript::wrap_styled_line(l, w.saturating_sub(4).max(1)) {
                live_wrapped.push(r);
                live_wrapped_is_tail.push(is_tail);
            }
            pos_in_card += 1;
            if pos_in_card > live_tail_counts.get(card).copied().unwrap_or(0) {
                card += 1;
                pos_in_card = 0;
            }
        }
    }
    let live_est =
        (live_wrapped.len() as u16).saturating_add(u16::from(tui.live_tool_overflow() > 0));
    let live_gap = u16::from(live_est > 0);
    let tail_est = stream_tail.len() as u16 + tail_gap;

    let chips = attachment_cells(&tui.attachments, &text);
    let bottom_notes: Option<String> = home.and_then(|h| h.quality_of_life).map(str::to_string);
    let action_banner = tui.action.banner();
    let action_inline = action_banner.is_some() && text.is_empty() && chips.is_empty();
    let ghost = ghost.filter(|_| !action_inline);
    let action_glyph = tui.action.prompt_glyph();
    let inline_glyph = action_glyph.filter(|_| action_inline);
    let action_below = action_banner.is_some() && !action_inline;
    let mut ibox = build_input_box(
        &text,
        cursor,
        w,
        ghost,
        home.map(|h| HomeRows {
            quality_of_life: None,
            ..h
        }),
        &chips,
        inline_glyph,
    );
    if action_below {
        ibox.add_action_row();
    }
    let viewport = tui.terminal.viewport_area;
    let viewport_y = viewport.y;
    let notes_at_bottom = bottom_notes.is_some()
        && !viewport.is_empty()
        && viewport_y as usize + status_h as usize + ibox.lines.len() + 2 <= rows as usize;
    let ibox = if bottom_notes.is_none() || notes_at_bottom {
        ibox
    } else {
        let mut ibox = build_input_box(&text, cursor, w, ghost, home, &chips, inline_glyph);
        if action_below {
            ibox.add_action_row();
        }
        ibox
    };
    let asking = tui.ask_modal.is_some();
    let ask_gap = u16::from(asking);
    let box_h = if asking {
        0
    } else {
        ibox.lines.len().max(1) as u16
    };

    let below_band = (ibox.lines.len().saturating_sub(ibox.lead_h + ibox.band_h)) as u16;
    let home_room = rows
        .saturating_sub(tui.terminal.viewport_area.y + status_h + box_h.saturating_sub(below_band));
    let home_drop = home_mode && !asking && home_room >= tui.matches.len().min(3) as u16;
    let panel_rows = if home_drop {
        popup_rows(tui.matches.len(), home_room.saturating_add(1))
    } else {
        popup_rows(
            tui.matches.len(),
            viewport_cap(rows).saturating_sub(status_h + box_h + footer_h),
        )
    };
    let panel_est: u16 = if panel_rows == 0 {
        search_h
    } else if home_drop {
        (panel_rows as u16).saturating_sub(below_band)
    } else {
        panel_rows as u16 + 1
    };

    let box_rows_est: u16 = box_h;
    let widget_budget = rows
        .saturating_sub(
            box_h + status_h + queued_est + live_est + 3 * live_gap + tail_est + panel_est + 2,
        )
        .min(widget_row_cap(rows));
    let mut widget_rows = tui.plugin_widget.rows(widget_budget as usize, w);
    let max_viewport_h = viewport_cap(rows);

    let mut band_allowance = band_budget(max_viewport_h, status_h + box_h + panel_est + 1)
        .saturating_sub(2 * ask_gap + live_gap)
        .max(if asking { ask_est.min(6) } else { 0 });

    let live_room = band_allowance.saturating_sub(ask_est + queued_est + widget_rows.len() as u16);
    let live_pad = u16::from(live_est > 0 && live_room >= 3);
    band_allowance -= 2 * live_pad;
    let reserve_overflow_row = tui.live_tool_overflow() > 0 && band_allowance > 0;
    if reserve_overflow_row {
        band_allowance -= 1;
    }
    let mut reserved = [
        ask_est,
        queued_est,
        widget_rows.len() as u16,
        live_wrapped.len() as u16,
        tail_est,
    ];
    trim_to_allowance(&mut reserved, band_allowance);
    let (ask_est, queued_est, widget_h, live_est, tail_est) = (
        reserved[0],
        reserved[1],
        reserved[2],
        reserved[3] + u16::from(reserve_overflow_row),
        tail_block_h(reserved[4], tail_gap),
    );
    let desired = desired_viewport_h(
        status_h,
        queued_est,
        live_est + 2 * live_pad + live_gap + tail_est + widget_h + ask_est + 2 * ask_gap,
        box_rows_est,
        panel_est,
        footer_h,
        max_viewport_h,
    );
    let desired = if notes_at_bottom {
        desired.max(rows.saturating_sub(viewport_y))
    } else {
        desired
    };

    tui.begin_sync();

    if let Err(e) = tui.terminal.set_viewport_height(desired, screen_size) {
        tui.end_sync();
        return Err(e.into());
    }

    if !paint {
        tui.end_sync();
        return Ok(());
    }

    let live_overflow = tui.live_tool_overflow();
    let ask_modal: Option<super::AskModal> = tui.ask_modal.clone();
    let compaction_elapsed = tui.compaction_elapsed();
    let turn_started = tui.turn_started;
    let is_task_running = tui.is_task_running;

    let pill_turn_output = tui.turn_output_accum;
    let pill_streamed = tui.streamed_bytes;
    let pill_tok_suffix = super::live_pill_suffix(pill_turn_output, pill_streamed);

    let uncached = (!is_task_running && tui.cache_is_cold())
        .then(|| tui.latest_usage.or(tui.cumulative_usage))
        .flatten()
        .map(|u| super::live_context_total(Some(u), 0))
        .filter(|t| *t >= crate::cache::WARN_MISS_TOKENS);
    let cache_timer = tui
        .cache_remaining()
        .map(|left| {
            (
                format!(
                    "{} {}",
                    crate::tui::glyph("\u{25f7}", "*"),
                    crate::cache::format_remaining(left)
                ),
                if left < Duration::from_secs(60) {
                    crate::theme::theme().text_dim
                } else {
                    crate::theme::theme().cache_hit
                },
            )
        })
        .or_else(|| {
            uncached.map(|t| {
                (
                    format!(
                        "~{} uncached  /continue to start fresh",
                        crate::setup::format_context_length(t)
                    ),
                    crate::theme::theme().hue_orange,
                )
            })
        });

    let reveal = tui.home_reveal_alpha();
    let mut strip_hits: Vec<(u16, u16, u16, String)> = Vec::new();
    let mut popup_hits: Vec<(u16, u16, u16, usize)> = Vec::new();
    let mut input_hit: Option<super::InputHit> = None;
    let home_actions = tui.home_actions.clone();
    let res = tui.terminal.draw(|frame| {
        let area = frame.area();

        frame.render_widget(
            Block::default().style(Style::default().bg(crate::theme::theme().window())),
            area,
        );
        let w = area.width as usize;

        let status_y = area.y;

        let mut queued_preview: Vec<Line<'static>> =
            queued_preview_lines(&tui.queued_inputs, &tui.queued_sends, w);

        let mut live_rows = live_wrapped;
        let mut live_is_tail = live_wrapped_is_tail;
        let mut tail_rows = stream_tail;

        let mut ask_rows = ask_full;

        let mut rows_h = [
            ask_rows.len() as u16,
            queued_preview.len() as u16,
            widget_rows.len() as u16,
            live_rows.len() as u16,
            tail_rows.len() as u16 + tail_gap,
        ];
        trim_to_allowance(&mut rows_h, band_allowance);
        if let Some(m) = ask_modal.as_ref()
            && ask_rows.len() > rows_h[0] as usize
        {
            ask_rows = ask::ask_lines(m, w, rows_h[0] as usize);
        }
        queued_preview.truncate(rows_h[1] as usize);
        widget_rows.truncate(rows_h[2] as usize);
        while live_rows.len() > rows_h[3] as usize {
            if let Some(idx) = live_is_tail.iter().rposition(|&t| t) {
                live_rows.remove(idx);
                live_is_tail.remove(idx);
            } else {
                live_rows.pop();
                live_is_tail.pop();
            }
        }
        let tail_h = tail_block_h(rows_h[4], tail_gap);

        let tail_text = tail_h.saturating_sub(tail_gap);
        tail_rows.drain(..tail_rows.len() - tail_text as usize);
        let show_live_overflow = reserve_overflow_row;
        let live_h = rows_h[3] + u16::from(show_live_overflow);
        let queued_h = rows_h[1];
        let ask_h = rows_h[0];
        let widget_h = rows_h[2];

        let panel_gap: u16 = if panel_rows > 0 && !home_drop {
            panel_rows as u16 + 1
        } else if panel_rows > 0 {
            0
        } else {
            search_h
        };
        let box_rows = box_h;
        let tail_y = status_y + seam_h;
        let live_y = tail_y + tail_h + live_pad;
        let pill_y = live_y + live_h + live_pad + live_gap;
        let queued_y = pill_y + status_h - seam_h;
        let ask_y = queued_y + queued_h + ask_gap;
        let widget_y = ask_y + ask_h + ask_gap;
        let box_y = widget_y + widget_h + panel_gap;
        let panel_y = if home_mode {
            area.y + area.height.saturating_sub(1)
        } else {
            box_y + box_rows
        };
        let footer_y = panel_y;

        if asking {
        } else if let Some((started, label)) = &tui.status {
            let tool_running = tui.live_tools.iter().any(|t| t.running);
            let silent = is_task_running
                && !tool_running
                && compaction_elapsed.is_none()
                && matches!(label.as_str(), "Working" | "Thinking")
                && tui
                    .heard
                    .is_some_and(|heard| heard.elapsed() >= super::SILENT_MODEL);
            let label = match silent {
                true => format!(
                    "Waiting for {}",
                    crate::setup::friendly_model_name(&tui.model_name)
                ),
                false => label.clone(),
            };
            let label_text = format!(" {} {label}\u{2026}", crate::tui::glyph("\u{2b21}", "o"));

            let elapsed = match compaction_elapsed {
                Some(d) => d,
                None => super::pill_elapsed(turn_started, *started, is_task_running),
            };
            let tps_suffix = match compaction_elapsed {
                Some(_) => String::new(),
                None if tool_running => String::new(),
                None => super::live_tps_suffix(pill_turn_output, pill_streamed, tui.turn_stream_ms),
            };
            let elapsed_str = super::fmt_elapsed_compact(elapsed.as_secs());
            let can_background = tui
                .live_tools
                .iter()
                .any(|t| t.running && t.started.is_some_and(|s| s.elapsed().as_secs() >= 3))
                && crate::host::background_source()
                    .is_some_and(|(exec, ..)| exec.has_foreground_command());
            let keys = match can_background {
                true if w >= 60 => "esc to interrupt  ctrl+b to background",
                true => "esc stop  ctrl+b background",
                false => "esc to interrupt",
            };
            let label_room = w.saturating_sub(display_width(&format!(" {elapsed_str}  {keys}")));
            let label_text = match label_room >= 12 {
                true => crate::text_width::fit_chars(&label_text, label_room),
                false => label_text,
            };
            let mut spans = shimmer_spans(&label_text, elapsed);
            let room = (area.width as usize)
                .saturating_sub(spans.iter().map(|s| display_width(&s.content)).sum());
            let candidates = [
                format!(" {elapsed_str}{pill_tok_suffix}{tps_suffix}  {keys}"),
                format!(" {elapsed_str}{pill_tok_suffix}  {keys}"),
                format!(" {elapsed_str}  {keys}"),
                format!("  {keys}"),
            ];
            let suffix = candidates.into_iter().find(|c| display_width(c) <= room);
            if suffix.is_none() {
                spans.clear();
            }
            spans.push(Span::styled(
                suffix.unwrap_or_else(|| format!(" {keys}")),
                Style::default().fg(crate::theme::theme().tool_dim),
            ));
            let y = pill_y + u16::from(thinking_gap);
            if let Some(hint) = hint.as_ref().filter(|_| status_hint_h > 0) {
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        format!(" {hint}"),
                        Style::default().fg(crate::theme::theme().tool_dim),
                    )),
                    Rect::new(area.x, y, area.width, 1),
                );
            }
            frame.render_widget(
                Paragraph::new(Line::from(spans)),
                Rect::new(area.x, y + status_hint_h, area.width, 1),
            );
        } else if let Some(hint) = &hint {
            let mut line = tui.hint_line.clone().unwrap_or_else(|| {
                Line::from(Span::styled(
                    hint.clone(),
                    Style::default().fg(crate::theme::theme().tool_dim),
                ))
            });
            line.spans.insert(0, Span::raw(" "));
            let x = if home_mode {
                (area.x + ibox.x as u16).min(area.right())
            } else {
                area.x
            };
            frame.render_widget(
                Paragraph::new(line),
                Rect::new(x, pill_y, area.right() - x, 1),
            );
        }

        for (i, line) in queued_preview.iter().enumerate() {
            let y = queued_y + i as u16;
            if y < area.y || y >= area.y + area.height {
                continue;
            }
            frame.render_widget(
                chrome_row(line.clone()),
                Rect::new(area.x, y, area.width, 1),
            );
        }
        for (i, line) in tail_rows.iter().enumerate() {
            let y = tail_y + i as u16;
            if y < area.y || y >= area.y + area.height {
                continue;
            }
            frame.render_widget(
                Paragraph::new(line.clone()),
                Rect::new(area.x, y, area.width, 1),
            );
        }
        if live_pad > 0 {
            for y in [live_y - live_pad, live_y + live_h] {
                if y < area.bottom() {
                    frame.render_widget(
                        chrome_row(Line::default()),
                        Rect::new(area.x, y, area.width, 1),
                    );
                }
            }
        }
        for (i, line) in live_rows.iter().enumerate() {
            let y = live_y + i as u16;
            if y < area.y || y >= area.y + area.height {
                continue;
            }
            frame.render_widget(
                live_tool_row(line.clone()),
                Rect::new(area.x, y, area.width, 1),
            );
        }
        if show_live_overflow {
            let y = live_y + live_rows.len() as u16;
            if y >= area.y && y < area.y + area.height {
                frame.render_widget(
                    chrome_row(Line::from(vec![Span::styled(
                        format!("    … +{live_overflow} more"),
                        Style::default()
                            .fg(crate::theme::theme().text_muted)
                            .add_modifier(Modifier::DIM)
                            .add_modifier(Modifier::ITALIC),
                    )])),
                    Rect::new(area.x, y, area.width, 1),
                );
            }
        }
        if asking {
            for y in [ask_y.saturating_sub(ask_gap), ask_y + ask_h] {
                if y >= area.y && y < area.bottom() {
                    frame.render_widget(
                        chrome_row(Line::default()),
                        Rect::new(area.x, y, area.width, 1),
                    );
                }
            }
        }
        for (i, line) in ask_rows.iter().enumerate() {
            let y = ask_y + i as u16;
            if y < area.y || y >= area.y + area.height {
                continue;
            }
            frame.render_widget(
                chrome_row(line.clone()),
                Rect::new(area.x, y, area.width, 1),
            );
        }
        for (i, line) in widget_rows.iter().enumerate() {
            let y = widget_y + i as u16;
            if y < area.bottom() {
                frame.render_widget(
                    chrome_row(line.clone()),
                    Rect::new(area.x, y, area.width, 1),
                );
            }
        }
        let rendered_box_h = box_h.min(area.bottom().saturating_sub(box_y));
        if rendered_box_h > 0 {
            let lead = (ibox.lead_h as u16).min(rendered_box_h);
            let band_h = (ibox.band_h as u16).min(rendered_box_h.saturating_sub(lead));
            let box_x = area.x + (ibox.x as u16).min(area.width);
            let box_w = (ibox.width as u16).min(area.right().saturating_sub(box_x));
            input_hit = Some(super::InputHit {
                x: box_x + 3,
                top: box_y + lead,
                rows: band_h,
                width: ibox.width,
            });
            frame.render_widget(
                Block::default().style(Style::default().bg(crate::theme::theme().surface_bg)),
                Rect::new(box_x, box_y + lead, box_w, band_h),
            );

            frame.render_widget(
                Paragraph::new(ibox.lines.clone()),
                Rect::new(box_x, box_y, area.right() - box_x, rendered_box_h),
            );
            let strip_at = match bottom_notes.as_deref() {
                Some(notes) if notes_at_bottom => {
                    let y = area.bottom().saturating_sub(1);
                    (y >= box_y + rendered_box_h).then(|| {
                        let (line, hits) = widgets::notice_strip(notes, box_w as usize);
                        frame.render_widget(Paragraph::new(line), Rect::new(box_x, y, box_w, 1));
                        (y, hits)
                    })
                }
                Some(notes) => {
                    let row = ibox.lines.len().saturating_sub(1) as u16;
                    (row < rendered_box_h)
                        .then(|| (box_y + row, widgets::notice_strip(notes, ibox.width).1))
                }
                None => None,
            };
            if let Some((y, hits)) = strip_at {
                for (x0, x1, idx) in hits {
                    let action = match idx {
                        Some(i) => home_actions.get(i).cloned().unwrap_or_default(),
                        None => "/qol".to_string(),
                    };
                    if action.starts_with('/') {
                        strip_hits.push((y, box_x + x0 as u16, box_x + x1 as u16, action));
                    }
                }
            }
            if let Some(badge) = tui.input_badge.as_deref().filter(|_| !action_inline) {
                let badge = format!(" {badge} ");
                let badge = badge.as_str();
                let bw = display_width(badge) as u16;
                let used: u16 = ibox
                    .lines
                    .get(ibox.lead_h + 1)
                    .map(|l| {
                        l.spans
                            .iter()
                            .map(|s| display_width(&s.content))
                            .sum::<usize>() as u16
                    })
                    .unwrap_or(0);
                let y = box_y + ibox.lead_h as u16 + 1;
                if used + bw < box_w
                    && y < box_y + rendered_box_h
                    && y < area.bottom()
                    && box_w > bw
                {
                    let th = crate::theme::theme();
                    frame.render_widget(
                        Paragraph::new(Span::styled(
                            badge,
                            Style::default()
                                .fg(th.accent_soft)
                                .bg(th.surface_bg)
                                .add_modifier(Modifier::DIM),
                        )),
                        Rect::new(box_x + box_w - bw - 1, y, bw, 1),
                    );
                }
            }
        }

        if let Some(banner) = action_banner.as_ref().filter(|_| !asking) {
            let row = if action_inline {
                ibox.cur_row
            } else {
                ibox.lead_h + ibox.band_h - 2
            };
            let y = box_y + row as u16;
            let x = area.x + ibox.x as u16 + 3;
            if let Some(glyph) = action_glyph.filter(|_| action_below && y < area.bottom()) {
                frame.render_widget(
                    Paragraph::new(Span::styled(
                        glyph,
                        Style::default()
                            .fg(crate::theme::theme().text_soft)
                            .add_modifier(Modifier::BOLD),
                    )),
                    Rect::new(x - 2, y, 1, 1),
                );
            }
            let w = ibox.width.saturating_sub(5);
            if y < area.bottom() {
                frame.render_widget(
                    Paragraph::new(widgets::action_line(banner, w)),
                    Rect::new(x, y, (w as u16).min(area.right().saturating_sub(x)), 1),
                );
            }
        }

        if let Some(search) = &tui.search {
            let q = search.query.clone();
            let no_match = search.idx.is_none();
            let mut spans = vec![Span::styled(
                " search: ".to_string(),
                Style::default()
                    .fg(crate::theme::theme().accent)
                    .add_modifier(Modifier::BOLD),
            )];
            spans.push(Span::styled(
                q,
                Style::default().fg(crate::theme::theme().text_body),
            ));
            if no_match {
                spans.push(Span::styled(
                    "  (no match)".to_string(),
                    Style::default()
                        .fg(crate::theme::theme().text_muted)
                        .add_modifier(Modifier::ITALIC),
                ));
            }
            let y = box_y.saturating_sub(1);
            if y < area.bottom() {
                frame.render_widget(
                    chrome_row(Line::from(spans)),
                    Rect::new(area.x, y, area.width, 1),
                );
            }
        }

        if panel_rows > 0 {
            let start = tui
                .sel
                .saturating_sub(panel_rows.saturating_sub(1))
                .min(tui.sel);

            let total = tui.matches.len();
            let end = (start + panel_rows).min(total);
            let hidden_above = start;
            let hidden_below = total.saturating_sub(end);

            let pad_x: u16 = 2;
            let mut item_w = 24usize;
            let swatches: Vec<Option<Vec<Span<'static>>>> = tui
                .matches
                .iter()
                .skip(start)
                .take(panel_rows)
                .map(|(name, _)| theme_row_swatch(name))
                .collect();
            for ((name, desc), swatch) in tui.matches.iter().skip(start).zip(&swatches) {
                item_w = item_w.max(match_row_width(name, desc, swatch_width(swatch)) + 1);
            }
            let pop_w = (item_w as u16 + pad_x * 2)
                .min(area.width.saturating_sub(4))
                .max(30)
                .min(area.width);
            let inner_w = pop_w.saturating_sub(pad_x * 2) as usize;
            let pop_h = panel_rows as u16;
            let pop_x = (area.x + ibox.x as u16).min(area.right().saturating_sub(pop_w));
            let pop_y = if home_drop {
                (box_y + (ibox.lead_h + ibox.band_h) as u16)
                    .min(area.bottom().saturating_sub(pop_h))
            } else {
                box_y.saturating_sub(pop_h).max(area.y)
            };
            let rect = Rect::new(pop_x, pop_y, pop_w, pop_h);
            if home_drop {
                let covered = Rect::new(area.x, pop_y, area.width, pop_h).intersection(area);
                frame.render_widget(ratatui::widgets::Clear, covered);
                frame.render_widget(
                    Block::default().style(Style::default().bg(crate::theme::theme().window())),
                    covered,
                );
            }
            if !home_drop {
                let top = pop_y.saturating_sub(1).max(area.y);
                let band = Rect::new(area.x, top, area.width, box_y.saturating_sub(top))
                    .intersection(area);
                frame.render_widget(ratatui::widgets::Clear, band);
                frame.render_widget(
                    Block::default().style(Style::default().bg(crate::theme::theme().surface_bg)),
                    band,
                );
            }
            frame.render_widget(ratatui::widgets::Clear, rect);
            frame.render_widget(
                Block::default().style(Style::default().bg(crate::theme::theme().surface_bg)),
                rect,
            );

            for ((i, (name, desc)), swatch) in
                tui.matches.iter().enumerate().skip(start).zip(swatches)
            {
                let item_y = pop_y + (i - start) as u16;
                popup_hits.push((item_y, rect.x, rect.right(), i));
                let is_sel = i == tui.sel;
                let cmd_str = row_label(name);
                let swatch_w = swatch_width(&swatch);

                let marker = match (
                    i == start && hidden_above > 0,
                    i + 1 == end && hidden_below > 0,
                ) {
                    (true, true) => "↕",
                    (true, false) => "↑",
                    (false, true) => "↓",
                    (false, false) => "",
                };
                let room = inner_w
                    .saturating_sub(display_width(&cmd_str) + swatch_w + display_width(marker));
                let desc_str = crate::text_width::fit_chars(&format!(" {} ", brief(desc)), room);
                let pad_len = room.saturating_sub(display_width(&desc_str));
                let line_bg = if is_sel {
                    crate::theme::theme().accent
                } else {
                    crate::theme::theme().raised_bg
                };
                let marker_style = if is_sel {
                    Style::default()
                        .fg(crate::theme::theme().on_selection)
                        .bg(line_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(crate::theme::theme().text_bright)
                        .bg(line_bg)
                        .add_modifier(Modifier::BOLD)
                };
                let line = if is_sel {
                    let mut spans = vec![
                        Span::styled(
                            cmd_str,
                            Style::default()
                                .fg(crate::theme::theme().on_selection)
                                .bg(line_bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            desc_str,
                            Style::default()
                                .fg(crate::theme::theme().text_faint)
                                .bg(line_bg),
                        ),
                        Span::styled(" ".repeat(pad_len), Style::default().bg(line_bg)),
                    ];
                    if let Some(sw) = swatch {
                        spans.extend(sw);
                    }
                    spans.push(Span::styled(marker.to_string(), marker_style));
                    Line::from(spans)
                } else {
                    let mut spans = vec![
                        Span::styled(
                            cmd_str,
                            Style::default()
                                .fg(crate::theme::theme().text_bright)
                                .add_modifier(Modifier::BOLD)
                                .bg(line_bg),
                        ),
                        Span::styled(
                            desc_str,
                            Style::default()
                                .fg(crate::theme::theme().text_muted)
                                .bg(line_bg),
                        ),
                        Span::styled(" ".repeat(pad_len), Style::default().bg(line_bg)),
                    ];
                    if let Some(sw) = swatch {
                        spans.extend(sw);
                    }
                    spans.push(Span::styled(marker.to_string(), marker_style));
                    Line::from(spans)
                };
                frame.render_widget(
                    Paragraph::new(line)
                        .block(Block::default().style(Style::default().bg(line_bg))),
                    Rect::new(pop_x + pad_x, item_y, inner_w as u16, 1),
                );
            }
        }

        if !home_mode {
            let (max_tokens, max_label) = crate::setup::model_context_info(&tui.model_name);

            let used_tokens = super::live_context_total(
                tui.latest_usage.or(tui.cumulative_usage),
                tui.streamed_bytes,
            );
            let hit_rate = tui.cache.hit_rate();
            let ctx_pct = (used_tokens * 100).checked_div(max_tokens).unwrap_or(0);
            let ctx_display = format!(
                "{} / {}",
                crate::setup::format_context_length(used_tokens),
                max_label
            );
            let ctx_compact = format!("ctx {ctx_pct}%");
            let cache_display = hit_rate
                .map(|rate| format!("{:.1}% cache", rate * 100.0))
                .unwrap_or_default();

            let cache_color = if hit_rate.is_some_and(|rate| rate > 0.0) {
                crate::theme::theme().cache_hit
            } else {
                crate::theme::theme().text_faint
            };

            let sep = line_cfg.separator();
            let muted = crate::theme::theme().text_muted;

            let level = std::cell::Cell::new(0u8);
            let dir_name = std::path::Path::new(&tui.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let compute_builtin = |name: &str| -> Option<crate::statusline::Seg> {
                use crate::statusline::Seg;
                let t = crate::theme::theme();
                let pieces = |parts: Vec<(String, Color)>| Seg {
                    text: parts.iter().map(|(s, _)| s.as_str()).collect(),
                    color: muted,
                    parts: Some(parts),
                };
                Some(match name {
                    "cache" | "timer" if level.get() > 3 => Seg::new("", muted),
                    "location" => {
                        let mut parts = vec![("\u{28ff} ".to_string(), t.text_bright)];
                        let dir = if level.get() > 1 {
                            dir_name.clone()
                        } else {
                            crate::statusline::short_cwd(&tui.cwd)
                        };
                        parts.push((dir, t.text_body));
                        let branch = crate::statusline::git_branch(std::path::Path::new(&tui.cwd));
                        if level.get() == 0 && !branch.is_empty() {
                            parts.push((format!(" ({branch})"), muted));
                        }
                        pieces(parts)
                    }
                    "state" => match turn_started.filter(|_| is_task_running) {
                        Some(start) => {
                            let frame = (start.elapsed().as_millis() / 80) as usize % 10;
                            let spin = if crate::tui::unicode_safe() {
                                "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().nth(frame).unwrap_or('⠋')
                            } else {
                                "|/-\\".chars().nth(frame % 4).unwrap_or('|')
                            };
                            pieces(vec![
                                (spin.to_string(), muted),
                                (" working".to_string(), t.text_bright),
                            ])
                        }
                        None => Seg::new(
                            format!("{} idle", crate::tui::glyph("\u{25cb}", "o")),
                            muted,
                        ),
                    },
                    "context" if level.get() > 2 => Seg::new(ctx_compact.clone(), muted),
                    "context" => Seg::new(ctx_display.clone(), muted),
                    "cache" if hit_rate.is_none() || uncached.is_some() => Seg::new("", muted),
                    "cache" => Seg::new(cache_display.clone(), cache_color),
                    "timer" => cache_timer
                        .as_ref()
                        .map(|(text, color)| Seg::new(text.clone(), *color))
                        .unwrap_or_else(|| Seg::new("", muted)),
                    "work" => Seg::new(tui.background_work.clone().unwrap_or_default(), t.accent),
                    "model" => {
                        let mut seg = Seg::new(model_text.clone(), t.text_bright);
                        if let Some(parts) = &tui.model_label_parts {
                            seg.parts = Some(
                                parts
                                    .iter()
                                    .map(|(txt, slot)| {
                                        (
                                            txt.clone(),
                                            if slot.is_some() { t.text_bright } else { muted },
                                        )
                                    })
                                    .collect(),
                            );
                        }
                        seg
                    }
                    "effort" => Seg::new(
                        effort_segment_text(&effort_display, tui.model_label_parts.is_some()),
                        muted,
                    ),
                    "cwd" => Seg::new(crate::statusline::short_cwd(&tui.cwd), muted),
                    "dir" => Seg::new(dir_name.clone(), muted),
                    "branch" => Seg::new(
                        crate::statusline::git_branch(std::path::Path::new(&tui.cwd)),
                        t.tool_dim,
                    ),
                    "command" => Seg::new(
                        crate::statusline::status("command").unwrap_or_default(),
                        muted,
                    ),
                    "status" => Seg::new(crate::statusline::all_statuses(&sep), muted),
                    other => match other.strip_prefix("status:") {
                        Some(key) => {
                            Seg::new(crate::statusline::status(key).unwrap_or_default(), muted)
                        }
                        None => return None,
                    },
                })
            };

            let seg_memo: std::cell::RefCell<
                std::collections::HashMap<String, Vec<Option<crate::statusline::Seg>>>,
            > = Default::default();
            let builtin = |name: &str| -> Option<crate::statusline::Seg> {
                let l = level.get() as usize;
                if let Some(hit) = seg_memo
                    .borrow()
                    .get(name)
                    .and_then(|slots| slots.get(l))
                    .and_then(|slot| slot.as_ref())
                {
                    return Some(hit.clone());
                }
                let seg = compute_builtin(name);
                if let Some(seg) = &seg {
                    let mut memo = seg_memo.borrow_mut();
                    if let Some(slot) = memo
                        .entry(name.to_string())
                        .or_insert_with(|| vec![None; 5])
                        .get_mut(l)
                    {
                        *slot = Some(seg.clone());
                    }
                }
                seg
            };
            let sep_color = crate::theme::theme().text_faint;
            let right_sep = line_cfg.right_separator();
            let seg_width = |segs: &[crate::statusline::Seg]| -> usize {
                segs.iter().map(|s| display_width(&s.text)).sum()
            };

            let (mut left_segs, mut right_segs) = (Vec::new(), Vec::new());
            for l in 0..=4 {
                level.set(l);
                left_segs =
                    crate::statusline::compose(&line_cfg.left(), &builtin, &sep, sep_color, muted);
                right_segs = crate::statusline::compose(
                    &line_cfg.right(),
                    &builtin,
                    &right_sep,
                    sep_color,
                    muted,
                );
                if seg_width(&left_segs) + seg_width(&right_segs) + 5 <= w {
                    break;
                }
            }
            if seg_width(&right_segs) + 2 > w {
                right_segs = crate::statusline::clip(right_segs, w.saturating_sub(2));
            }
            let left_segs =
                crate::statusline::clip(left_segs, w.saturating_sub(seg_width(&right_segs) + 5));
            let left_len = 1 + seg_width(&left_segs);
            let right_len = seg_width(&right_segs) + 1;
            let pad_len = w.saturating_sub(left_len + right_len);
            let to_spans = |s: crate::statusline::Seg| -> Vec<Span<'static>> {
                match s.parts {
                    Some(parts) => parts
                        .into_iter()
                        .map(|(text, color)| Span::styled(text, Style::default().fg(color)))
                        .collect(),
                    None => vec![Span::styled(s.text, Style::default().fg(s.color))],
                }
            };
            let mut footer_spans = vec![Span::raw(" ")];
            footer_spans.extend(left_segs.into_iter().flat_map(to_spans));
            footer_spans.push(Span::raw(" ".repeat(pad_len)));
            footer_spans.extend(right_segs.into_iter().flat_map(to_spans));

            if let Some(footer_y) = footer_paint_row(footer_y, area) {
                frame.render_widget(
                    Paragraph::new(Line::from(footer_spans)),
                    Rect::new(area.x, footer_y, area.width, 1),
                );
            }

            let used_bottom = footer_y + 1;
            if used_bottom < area.y + area.height {
                frame.render_widget(
                    ratatui::widgets::Clear,
                    Rect::new(
                        area.x,
                        used_bottom,
                        area.width,
                        (area.y + area.height) - used_bottom,
                    ),
                );
            }
        }

        let (cur_x, cur_y) = if let Some(search) = &tui.search {
            let x = area.x + 9 + display_width(&search.query) as u16;
            (
                x.min(area.x + area.width.saturating_sub(1)),
                box_y.saturating_sub(1),
            )
        } else {
            (
                (area.x + ibox.x as u16 + 3 + ibox.cur_col as u16)
                    .min(area.x + area.width.saturating_sub(1)),
                (box_y + ibox.cur_row as u16).min(area.y + area.height.saturating_sub(1)),
            )
        };
        if !asking && !(action_inline && tui.search.is_none()) {
            frame.set_cursor_position(Position::new(cur_x, cur_y));
        }
        if let Some(alpha) = reveal {
            crate::composer::fade_buffer(frame.buffer, alpha);
        }
    });
    if res.is_ok() {
        tui.strip_hits = strip_hits;
        tui.popup_hits = popup_hits;
        tui.input_hit = input_hit;
    }
    let background_result = if res.is_ok() {
        if let super::BackgroundSlot::Loaded(bg) = &mut tui.background {
            bg.draw(&mut std::io::stdout().lock(), cols, rows)
        } else {
            Ok(())
        }
    } else {
        Ok(())
    };
    tui.end_sync();
    res?;
    background_result?;
    Ok(())
}

fn live_tool_row(line: Line<'static>) -> Paragraph<'static> {
    Paragraph::new(line).block(
        Block::default()
            .padding(ratatui::widgets::Padding::left(1))
            .style(Style::default().bg(crate::theme::theme().surface_bg)),
    )
}

fn chrome_row(line: Line<'static>) -> Paragraph<'static> {
    Paragraph::new(line)
        .block(Block::default().style(Style::default().bg(crate::theme::theme().surface_bg)))
}

fn row_label(name: &str) -> String {
    const MAX: usize = 60;
    let Some(path) = name.strip_prefix('@') else {
        return format!(" /{name} ");
    };
    let chars = path.chars().count();
    if chars <= MAX {
        return format!(" {path} ");
    }
    let tail: String = path.chars().skip(chars - MAX + 1).collect();
    format!(" …{tail} ")
}

fn swatch_width(swatch: &Option<Vec<Span<'static>>>) -> usize {
    swatch
        .iter()
        .flatten()
        .map(|s| display_width(&s.content))
        .sum()
}

fn match_row_width(name: &str, desc: &str, swatch_w: usize) -> usize {
    display_width(&row_label(name)) + display_width(&format!(" {} ", brief(desc))) + swatch_w
}

fn brief(desc: &str) -> String {
    const MAX: usize = 48;
    let head = desc
        .split([':', ';', '[', '<', '(', '—'])
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', ',', '.', '-']);
    let head = if head.is_empty() { desc } else { head };
    if head.chars().count() <= MAX {
        return head.to_string();
    }
    let mut cut: String = head.chars().take(MAX - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

fn theme_row_swatch(name: &str) -> Option<Vec<Span<'static>>> {
    let theme_name = name
        .strip_prefix("theme ")
        .or_else(|| name.strip_prefix("themes "))?;
    let t = if crate::theme::is_builtin_name(theme_name) {
        crate::theme::GRAY_UI_THEME
    } else {
        cached_theme(&crate::theme::themes_dir().ok()?, theme_name)?
    };
    let mut spans = vec![Span::raw(" ")];
    spans.extend(crate::theme::swatch_spans(&t));
    Some(spans)
}

type ThemeCache = std::collections::BTreeMap<
    std::path::PathBuf,
    (Option<std::time::SystemTime>, Option<crate::theme::UiTheme>),
>;

fn cached_theme(dir: &std::path::Path, name: &str) -> Option<crate::theme::UiTheme> {
    static CACHE: std::sync::Mutex<ThemeCache> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    let path = dir.join(format!("{name}.json"));
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((seen, theme)) = cache.get(&path)
        && *seen == modified
    {
        return *theme;
    }
    let theme = crate::theme::load_theme_in(dir, name).ok().map(|(t, _)| t);
    cache.insert(path, (modified, theme));
    theme
}

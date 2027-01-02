use std::collections::HashMap;
use std::io::Write;
use std::ops::Range;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use gray_markdown::HyperlinkTarget;

use super::Tui;

mod boxes;
mod cards;
pub(crate) mod linkify;
mod margins;
pub(crate) mod rows;

pub(crate) use crate::tui::strip_ansi;
pub(crate) use boxes::{media_stub_saved_path, redraw_tables, render_markdown_lines};
pub(crate) use cards::{format_tool_box_lines, format_tool_box_lines_multi, one_row_title};
pub(crate) use gray_sessions::transcript::is_media_stub_text;
pub(crate) use rows::{
    GUTTER, format_user_prompt_lines, left_pad, prose_width, thinking_block_rows,
    thinking_fragment_rows, thinking_label, thinking_paint_text, thinking_run_rows, thinking_style,
    transcript_row_is_blank, wrap_styled_line, wrap_styled_line_with_ranges,
};

pub(crate) fn paint_insert_rows(
    buf: &mut ratatui::buffer::Buffer,
    rows: &[crate::composer::BatchedInsert],
) {
    let area = buf.area;
    let mut probe = linkify::PathProbe::default();
    for (i, (line, hls, bg)) in rows.iter().enumerate() {
        let row_area = ratatui::layout::Rect {
            x: area.x,
            y: area.y + i as u16,
            width: area.width,
            height: 1,
        };
        let p = Paragraph::new(line.clone()).style(Style::default().bg(*bg));
        p.render(row_area, buf);
        if !osc8_links_safe() {
            continue;
        }
        for h in hls {
            let mut covered = 0usize;
            let mut inside = false;
            let url = linkify::openable(&h.url, &mut probe);
            for col in h.column_range.clone() {
                let padded_col = col + GUTTER;
                if padded_col >= area.width as usize {
                    continue;
                }
                let x = area.x + padded_col as u16;
                let y = area.y + i as u16;
                if x >= area.x + area.width || y >= area.y + area.height {
                    continue;
                }
                let cell = &mut buf[(x, y)];
                let sym = cell.symbol().to_string();
                if covered > 0 || sym.is_empty() {
                    covered = covered.saturating_sub(1);
                    continue;
                }
                inside |= !sym.trim().is_empty();
                if !inside {
                    continue;
                }
                covered = crate::text_width::display_width(&sym).saturating_sub(1);
                let new_sym = format!("\x1b]8;id={};{}\x07{}\x1b]8;;\x07", h.id, url, sym);
                cell.set_symbol(&new_sym);
            }
        }
    }
}

fn osc8_links_safe() -> bool {
    static SAFE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SAFE.get_or_init(|| {
        std::env::var("TERM_PROGRAM").as_deref() != Ok("ghostty")
            || std::env::var("TERM_PROGRAM_VERSION").is_ok_and(|v| {
                let mut parts = v
                    .split(|c: char| !c.is_ascii_digit())
                    .map(|p| p.parse::<u32>().unwrap_or(0));
                (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (1, 2)
            })
    })
}

pub(crate) fn cap_history_entries(entries: &mut Vec<super::TranscriptEntry>) {
    if entries.len() > 1000 {
        entries.drain(0..100);
    }
}

pub(crate) fn drop_mascot_entry(entries: &mut Vec<super::TranscriptEntry>) -> bool {
    match entries
        .iter()
        .rposition(|e| matches!(e, super::TranscriptEntry::Mascot))
    {
        Some(i) => {
            entries.remove(i);
            true
        }
        None => false,
    }
}

pub(crate) fn layout_history(
    entries: &[super::TranscriptEntry],
    w: usize,
    mascot_h: u16,
    hide_thinking: bool,
) -> Vec<Line<'static>> {
    use super::TranscriptEntry;
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut owed = false;
    let place = |out: &mut Vec<Line<'static>>, owed: &mut bool, rows: Vec<Line<'static>>| {
        let shaped = margins::shape_block(rows, Vec::new());
        if margins::admit(owed, out, &shaped) {
            out.push(Line::default());
        }
        out.extend(shaped.lines);
    };
    for entry in entries {
        match entry {
            TranscriptEntry::Welcome => out.extend(super::build_welcome_lines(w)),
            TranscriptEntry::UserPrompt(text, attached) => {
                place(
                    &mut out,
                    &mut owed,
                    format_user_prompt_lines(text, attached, w).0,
                );
            }
            TranscriptEntry::ToolBox { header, body } => {
                place(
                    &mut out,
                    &mut owed,
                    format_tool_box_lines(header.clone(), body, w),
                );
            }
            TranscriptEntry::ToolBoxLines {
                header,
                body,
                links,
            } => {
                place(
                    &mut out,
                    &mut owed,
                    format_tool_box_lines_multi(header, body, links, w).0,
                );
            }
            TranscriptEntry::StyledLines {
                lines,
                table_source,
                ..
            } => {
                let rows = match table_source {
                    Some(source) => redraw_tables(source, lines, w).0,
                    None => lines.clone(),
                };
                place(&mut out, &mut owed, rows);
            }
            TranscriptEntry::ThinkingRun(text) => {
                place(
                    &mut out,
                    &mut owed,
                    thinking_block_rows(text, prose_width(w), false, hide_thinking),
                );
            }
            TranscriptEntry::Gap(_) => owed = true,
            TranscriptEntry::Mascot => {
                let art = crate::mascot::mascot_lines(
                    u16::try_from(w).unwrap_or(u16::MAX),
                    mascot_h,
                    Some(w),
                );
                place(&mut out, &mut owed, art.unwrap_or_default());
            }
        }
    }
    out
}

pub(crate) fn layout_history_tail(
    entries: &[super::TranscriptEntry],
    w: usize,
    mascot_h: u16,
    need: usize,
    hide_thinking: bool,
) -> Vec<Line<'static>> {
    let mut take = 8usize;
    loop {
        let start = entries.len().saturating_sub(take);
        let out = layout_history(&entries[start..], w, mascot_h, hide_thinking);
        if start == 0 || out.len() > need {
            return out;
        }
        take = take.saturating_mul(2);
    }
}

pub(crate) fn attach_stream_punctuation(
    entries: &mut Vec<super::TranscriptEntry>,
    target: Option<usize>,
    suffix: &str,
) -> Option<usize> {
    if suffix.is_empty() {
        return target;
    }

    let append_to_lines = |lines: &mut Vec<Line<'static>>| {
        let Some(line) = lines
            .iter_mut()
            .rev()
            .find(|line| !transcript_row_is_blank(line))
        else {
            return false;
        };
        if let Some(span) = line.spans.last_mut() {
            let mut content = span.content.to_string();
            content.push_str(suffix);
            span.content = content.into();
        } else {
            line.spans.push(Span::raw(suffix.to_string()));
        }
        true
    };

    if let Some(index) = target {
        if let Some(super::TranscriptEntry::StyledLines { lines, .. }) = entries.get_mut(index)
            && append_to_lines(lines)
        {
            return Some(index);
        }

        entries.push(super::TranscriptEntry::StyledLines {
            lines: vec![Line::from(suffix.to_string())],
            hyperlinks: Vec::new(),
            table_source: None,
        });
        cap_history_entries(entries);
        return None;
    }

    entries.push(super::TranscriptEntry::StyledLines {
        lines: vec![Line::from(suffix.to_string())],
        hyperlinks: Vec::new(),
        table_source: None,
    });
    cap_history_entries(entries);
    None
}

pub(crate) fn is_orphan_stream_punctuation(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && text.chars().all(|c| {
            matches!(
                c,
                '.' | ','
                    | ';'
                    | ':'
                    | '!'
                    | '?'
                    | '…'
                    | '—'
                    | '–'
                    | '"'
                    | '\''
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
            )
        })
}

pub(crate) fn should_drop_stream_punctuation(round_boundary: bool, text: &str) -> bool {
    round_boundary && is_orphan_stream_punctuation(text)
}

impl Tui {
    pub(crate) fn ensure_gap(&mut self) {
        if !self.gap_owed {
            self.history_entries.push(super::TranscriptEntry::Gap(1));
            cap_history_entries(&mut self.history_entries);
        }
        self.gap_owed = true;
    }

    pub(crate) fn pay_gap(&mut self) {
        if margins::gap_due(self.gap_owed, &self.transcript) {
            self.write_gap();
        }
        self.gap_owed = false;
    }

    fn write_gap(&mut self) {
        let blank = vec![Line::default()];
        self.insert_paragraph(&blank, crate::theme::theme().window_bg);
        self.record_rows(blank);
    }

    pub(crate) fn record_rows(&mut self, rows: Vec<Line<'static>>) {
        debug_assert!(
            margins::junction_blank_run(&self.transcript, &rows) <= 1,
            "two blank rows between blocks"
        );
        self.transcript.extend(rows);
        if self.transcript.len() > 1000 {
            self.transcript.drain(0..100);
        }
    }

    pub(crate) fn emit_styled(
        &mut self,
        lines: Vec<Line<'static>>,
        hyperlinks: Vec<HyperlinkTarget>,
    ) {
        self.drain_reveal();
        let shaped = margins::shape_block(lines, hyperlinks);
        let w = self.width().max(10);
        self.atomic(|t| {
            if margins::admit(&mut t.gap_owed, &t.transcript, &shaped) {
                t.write_gap();
            }
            if !shaped.lines.is_empty() {
                let painted =
                    t.render_and_insert_styled_lines(&shaped.lines, &shaped.hyperlinks, w);
                t.record_rows(painted);
            }
        });
    }

    pub(crate) fn emit_rows_with_hyperlinks(
        &mut self,
        rows: Vec<Line<'static>>,
        hyperlinks: Vec<HyperlinkTarget>,
        bg: Color,
    ) {
        self.drain_reveal();
        let mut shaped = margins::shape_block(rows, hyperlinks);
        shaped.hyperlinks =
            linkify::with_file_links(&shaped.lines, std::mem::take(&mut shaped.hyperlinks));
        self.atomic(|t| {
            if margins::admit(&mut t.gap_owed, &t.transcript, &shaped) {
                t.write_gap();
            }
            if !shaped.lines.is_empty() {
                let mut by_line: HashMap<usize, Vec<HyperlinkTarget>> = HashMap::new();
                for h in std::mem::take(&mut shaped.hyperlinks) {
                    by_line.entry(h.line_index).or_default().push(h);
                }
                t.insert_rows(
                    shaped
                        .lines
                        .iter()
                        .enumerate()
                        .map(|(i, l)| (l.clone(), by_line.remove(&i).unwrap_or_default(), bg))
                        .collect(),
                );
                t.record_rows(shaped.lines);
            }
        });
    }

    pub fn stream(&mut self, chunk: &str) {
        self.pending.push_str(&strip_ansi(chunk));
        while let Some(idx) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=idx).collect();
            let trimmed = line.trim_end_matches('\n').trim_end_matches('\r');
            let style = if self.thinking {
                thinking_style()
            } else {
                Style::default()
            };
            self.push_line_styled(trimmed.to_string(), style);
        }
        let _ = self.draw();
    }

    pub(crate) fn live_width(&mut self) -> usize {
        if let Ok((cols, _)) = crossterm::terminal::size()
            && cols.max(20) != self.last_width
        {
            self.pending_resize = None;
            self.reflow_on_resize(cols.max(20));
        }
        self.width().max(10)
    }

    pub fn stream_thinking(&mut self, chunk: &str) {
        self.turn_had_thinking = true;

        let clean = strip_ansi(chunk);
        self.streamed_bytes = self.streamed_bytes.saturating_add(clean.len() as u64);
        if self.hide_thinking {
            self.atomic(|t| {
                let started = !matches!(
                    t.history_entries.last(),
                    Some(crate::composer::TranscriptEntry::ThinkingRun(_))
                );
                t.append_thinking_text(&clean, false);
                if started {
                    t.paint_thinking_hidden_label();
                }
            });
            self.draw_paced();
            return;
        }

        self.release_held_punctuation("");
        if !self.thinking {
            self.ensure_gap();
        }
        if self.status.as_ref().map(|s| s.1.as_str()) != Some("Thinking") {
            self.set_status(Some("Thinking"));
        }
        self.thinking = true;

        gray_core::event::append_thinking_chunk(&mut self.pending, &clean);
        self.live_width();
        if !self.pending.contains('\n') {
            self.draw_paced();
            return;
        }
        self.atomic(|t| {
            while let Some(idx) = t.pending.find('\n') {
                let line: String = t.pending.drain(..=idx).collect();
                let trimmed = line.trim_end_matches('\n').trim_end_matches('\r');

                t.flush_thinking_fragment(trimmed, true);
            }
        });
    }

    pub fn set_hide_thinking(&mut self, hide: bool) {
        self.hide_thinking = hide;
    }

    pub fn stream_text(&mut self, chunk: &str) {
        self.end_thinking_run(true);
        if self.status.as_ref().map(|s| s.1.as_str()) != Some("Working") {
            self.set_status(Some("Working"));
        }
        let clean = strip_ansi(chunk);
        if should_drop_stream_punctuation(self.stream_round.is_boundary(), &clean) {
            let target = attach_stream_punctuation(
                &mut self.history_entries,
                self.stream_round.boundary_target(),
                clean.trim(),
            );
            self.stream_round = super::StreamRoundState::Boundary { target };
            self.streamed_bytes = self.streamed_bytes.saturating_add(clean.len() as u64);
            self.draw_paced();
            return;
        }
        if self.stream_round.is_boundary() && clean.trim().is_empty() {
            self.streamed_bytes = self.streamed_bytes.saturating_add(clean.len() as u64);
            self.draw_paced();
            return;
        }
        if is_orphan_stream_punctuation(&clean) {
            self.streamed_bytes = self.streamed_bytes.saturating_add(clean.len() as u64);
            self.stream_punct_hold.push_str(&clean);
            self.draw_paced();
            return;
        }
        self.stream_round = if !clean.trim().is_empty() {
            super::StreamRoundState::StreamingText
        } else {
            super::StreamRoundState::Fresh
        };

        self.streamed_bytes = self.streamed_bytes.saturating_add(clean.len() as u64);

        let mut clean = clean;
        if !self.stream_punct_hold.is_empty() {
            let held = std::mem::take(&mut self.stream_punct_hold);
            clean = format!("{held}{clean}");
        }
        self.feed_stream_text(&clean);
    }

    pub(crate) fn enable_reveal_pacing(&mut self) {
        self.reveal_pacing = true;
    }

    fn feed_stream_text(&mut self, clean: &str) {
        if self.reveal_pacing {
            self.reveal_buf.push_str(clean);
            self.reveal_steps += 1;
            if !self.between_frames() {
                self.tick_reveal();
            }
        } else {
            self.atomic(|t| t.feed_markdown(clean));
        }
    }

    pub(crate) fn tick_reveal(&mut self) {
        if self.modal_open {
            return;
        }
        if self.intro_started.is_some() {
            let _ = self.draw();
            return;
        }
        if self.home_reveal.is_some() {
            let _ = self.draw();
        }
        let steps = std::mem::take(&mut self.reveal_steps).max(1);
        if self.reveal_buf.is_empty() {
            if self.frame_due {
                let _ = self.draw();
            }
            return;
        }
        let total = self.reveal_buf.chars().count();
        let n = (total.div_ceil(20).max(3) * steps).min(total);
        let mut cut = self
            .reveal_buf
            .char_indices()
            .nth(n)
            .map_or(self.reveal_buf.len(), |(i, _)| i);
        if n < total && !self.reveal_buf[..cut].ends_with(char::is_whitespace) {
            let rest = &self.reveal_buf[cut..];
            let word = &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())];
            if word.chars().count() <= 8 {
                cut += word.len();
            }
        }
        let released: String = self.reveal_buf.drain(..cut).collect();
        self.atomic(|t| t.feed_markdown(&released));
    }

    pub(crate) fn drain_reveal(&mut self) {
        if self.reveal_buf.is_empty() || self.feeding_markdown {
            return;
        }
        let rest = std::mem::take(&mut self.reveal_buf);
        self.feed_markdown(&rest);
    }

    fn feed_markdown(&mut self, clean: &str) {
        let linked = linkify::rewrite(clean);
        let clean = linked.as_str();
        let was_feeding = self.feeding_markdown;
        self.feeding_markdown = true;
        let tw = prose_width(self.live_width());
        self.markdown_renderer.set_max_table_width(Some(tw));
        self.markdown_renderer
            .push_and_render(clean, Some(gray_markdown::get_syntect()));
        let frozen_len = self.markdown_renderer.frozen_lines_len();
        if frozen_len > self.committed_markdown_lines {
            self.atomic(|t| {
                if t.committed_markdown_lines == 0 {
                    t.ensure_gap();
                }
                let view = t.markdown_renderer.view();
                let new_lines: Vec<Line<'static>> =
                    view.lines[t.committed_markdown_lines..frozen_len].to_vec();
                let hyperlinks = view.hyperlinks.to_vec();
                let offset = t.committed_markdown_lines;
                t.committed_markdown_lines = frozen_len;
                let end = t.markdown_renderer.frozen_source_len();
                let source =
                    t.markdown_renderer.source()[t.committed_markdown_bytes..end].to_string();
                t.committed_markdown_bytes = end;
                t.push_markdown_lines(new_lines, &hyperlinks, offset, &source);
            });
        }
        self.feeding_markdown = was_feeding;
    }

    pub(crate) fn release_held_punctuation(&mut self, following: &str) {
        if self.stream_punct_hold.is_empty() {
            return;
        }
        let held = std::mem::take(&mut self.stream_punct_hold);
        let clean = format!("{held}{following}");
        self.feed_stream_text(&clean);
    }

    pub(crate) fn discard_held_punctuation(&mut self) {
        self.drain_reveal();
        self.stream_punct_hold.clear();
    }

    pub fn end_thinking(&mut self) {
        self.end_thinking_run(true);

        self.release_held_punctuation("");
        let _ = self.draw();
    }

    pub(crate) fn end_thinking_run(&mut self, spacer: bool) {
        if !self.thinking && self.pending.is_empty() {
            return;
        }

        self.thinking = false;
        if self.hide_thinking {
            self.pending.clear();
            if spacer {
                self.ensure_gap();
            }
            return;
        }
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            self.flush_thinking_fragment(&rest, false);
        }
        if spacer {
            self.ensure_gap();
        }
    }

    pub fn push_user_prompt(
        &mut self,
        text: &str,
        attached: &[std::path::PathBuf],
        trailing_gap: bool,
    ) {
        let text = typed_part(text);
        if attached.is_empty() && crate::tui::sanitize_user_text(text).trim().is_empty() {
            return;
        }
        self.atomic(|t| {
            t.flush_markdown();
            t.ensure_gap();
            let (lines, links) = format_user_prompt_lines(text, attached, t.width().max(10));
            t.history_entries.push(super::TranscriptEntry::UserPrompt(
                text.to_string(),
                attached.to_vec(),
            ));
            t.emit_rows_with_hyperlinks(lines, links, crate::theme::theme().surface_bg);
            if trailing_gap {
                t.ensure_gap();
            }
        });
        cap_history_entries(&mut self.history_entries);
        let _ = std::io::stdout().flush();
    }
}

pub(crate) use gray_sessions::transcript::{BG_NOTICE_MARKER, CRON_DELIVERY_MARKER};

fn is_notice_marker(line: &str) -> bool {
    line.starts_with(BG_NOTICE_MARKER)
        || line.starts_with(CRON_DELIVERY_MARKER)
        || line.starts_with(BG_JOBS_MARKER)
        || line.starts_with(CONTEXT_UPDATE_MARKER)
        || line.starts_with(SUBAGENT_DONE_MARKER)
}

const COMMAND_PROMPT_OPEN: &str = "\n<command-prompt>\n";

pub(crate) fn command_prompt(line: &str, prompt: &str) -> String {
    format!(
        "{}{COMMAND_PROMPT_OPEN}{prompt}\n</command-prompt>",
        line.trim()
    )
}

pub(crate) use gray_sessions::transcript::WAKE_MARKER;

pub(crate) fn wake_prompt(card: &str, prompt: String) -> String {
    let head = prompt.trim_start();
    if is_notice_marker(head) || NUDGE_LINE_PREFIXES.iter().any(|p| head.starts_with(p)) {
        return prompt;
    }
    let mut lines = card.lines().map(str::trim).filter(|l| !l.is_empty());
    let label: Vec<&str> = lines.by_ref().take(2).collect();
    format!("{prompt}\n{WAKE_MARKER}{}", label.join(": "))
}

pub(crate) fn typed_part(text: &str) -> &str {
    text.split_once(COMMAND_PROMPT_OPEN)
        .map_or(text, |(typed, _)| typed)
}

pub(crate) fn prompt_part(text: &str) -> &str {
    text.split_once(COMMAND_PROMPT_OPEN)
        .map_or(text, |(_, prompt)| {
            prompt.strip_suffix("\n</command-prompt>").unwrap_or(prompt)
        })
}

pub(crate) fn is_command_prompt(text: &str) -> bool {
    text.contains(COMMAND_PROMPT_OPEN)
}

pub(crate) const BG_JOBS_MARKER: &str = "[Background jobs still running]";

pub(crate) use gray_sessions::transcript::{CONTEXT_UPDATE_MARKER, SUBAGENT_DONE_MARKER};

const NUDGE_LINE_PREFIXES: &[&str] = &["Continue the pending user request"];

pub(crate) enum SyntheticNotice {
    Dim(String),
    Subagent(Box<crate::session_mailbox::CronCard>),
    Job(crate::repl::notice::JobCard),
    Monitor(MonitorCard),
}

pub(crate) use gray_sessions::transcript::MONITOR_OPEN;
const MONITOR_CLOSE: &str = "</monitor-event>";
const MONITOR_NOTE: &str = "This is output from the command you are monitoring";
const MONITOR_WAKE: &str = "monitor \u{b7} ";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MonitorCard {
    pub name: String,
    pub body: String,
    pub ended: Option<String>,
}

impl MonitorCard {
    fn read(open: &str, lines: &[&str]) -> Self {
        let attribute = |key: &str| {
            let (_, rest) = open.split_once(&format!("{key}=\""))?;
            let end = rest.find("\" id=\"").or_else(|| rest.rfind('"'))?;
            Some(rest[..end].to_string())
        };
        let id = open
            .rsplit_once(" id=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map_or("", |(id, _)| id);
        let ending = format!("[monitor {id} ");
        let ended = lines
            .last()
            .and_then(|l| l.strip_prefix(&ending)?.strip_suffix(']'))
            .map(str::to_string);
        let kept = lines.len() - usize::from(ended.is_some());
        Self {
            name: attribute("description").unwrap_or_else(|| id.to_string()),
            body: lines[..kept].join("\n").trim().to_string(),
            ended,
        }
    }

    pub fn of(prompt: &str) -> Option<Self> {
        let (_, notices) = split_synthetic_prompt(prompt);
        notices.into_iter().find_map(|n| match n {
            SyntheticNotice::Monitor(card) => Some(card),
            _ => None,
        })
    }

    pub fn summary(&self) -> &str {
        self.ended.as_deref().unwrap_or("new update")
    }

    pub fn failed(&self) -> bool {
        self.ended
            .as_deref()
            .is_some_and(|e| !matches!(e, "exited with code 0" | "stopped"))
    }
}

pub(crate) fn split_synthetic_prompt(text: &str) -> (String, Vec<SyntheticNotice>) {
    let mut visible: Vec<&str> = Vec::new();
    let mut notices: Vec<SyntheticNotice> = Vec::new();
    let mut in_notice = false;
    let mut captured = false;
    let mut hidden = false;
    let mut in_kit_tag = false;
    let mut report: Option<Vec<&str>> = None;
    let mut monitor: Option<(&str, Vec<&str>)> = None;
    let closes = text.contains(MONITOR_CLOSE);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((open, mut lines)) = monitor.take() {
            if trimmed == MONITOR_CLOSE {
                notices.push(SyntheticNotice::Monitor(MonitorCard::read(open, &lines)));
            } else {
                lines.push(line);
                monitor = Some((open, lines));
            }
            continue;
        }
        if closes && line.starts_with(MONITOR_OPEN) {
            finish_report(&mut report, &mut notices);
            in_notice = false;
            monitor = Some((line, Vec::new()));
            continue;
        }
        if closes && line.starts_with(MONITOR_NOTE) {
            continue;
        }
        if matches!(
            trimmed,
            "<kit>" | "<kit-update>" | "<toolbox>" | "<toolbox-update>" | "<command-prompt>"
        ) {
            in_kit_tag = true;
            continue;
        }
        if in_kit_tag {
            if matches!(
                trimmed,
                "</kit>"
                    | "</kit-update>"
                    | "</toolbox>"
                    | "</toolbox-update>"
                    | "</command-prompt>"
            ) {
                in_kit_tag = false;
            }
            continue;
        }
        if let Some(name) = line.strip_prefix(CRON_DELIVERY_MARKER) {
            finish_report(&mut report, &mut notices);
            in_notice = true;
            captured = true;
            let name = name.trim_end().trim_end_matches(']');
            notices.push(SyntheticNotice::Dim(format!("Scheduled task: {name}")));
            continue;
        }
        if is_notice_marker(line) {
            finish_report(&mut report, &mut notices);
            in_notice = true;
            captured = false;
            hidden = line.starts_with(CONTEXT_UPDATE_MARKER) || line.starts_with(BG_JOBS_MARKER);
            if line.starts_with(SUBAGENT_DONE_MARKER) {
                report = Some(Vec::new());
            }
            continue;
        }
        if let Some(card) = line.strip_prefix(WAKE_MARKER) {
            if closes && card.starts_with(MONITOR_WAKE) {
                continue;
            }
            visible.clear();
            notices.push(SyntheticNotice::Dim(card.trim().to_string()));
            continue;
        }
        if NUDGE_LINE_PREFIXES.iter().any(|p| line.starts_with(p)) {
            finish_report(&mut report, &mut notices);
            in_notice = true;
            captured = true;
            hidden = false;
            notices.push(SyntheticNotice::Dim(line.trim().to_string()));
            continue;
        }
        if line.starts_with(crate::session_send::SEND_FROM_PREFIX) {
            in_notice = false;
        }
        if let Some(lines) = report.as_mut() {
            lines.push(line);
        } else if in_notice {
            if !hidden && !captured && !line.trim().is_empty() {
                notices.push(match crate::repl::notice::parse_job_notice(line.trim()) {
                    Some(job) => SyntheticNotice::Job(job),
                    None => SyntheticNotice::Dim(line.trim().to_string()),
                });
                captured = true;
            }
        } else {
            visible.push(line);
        }
    }
    finish_report(&mut report, &mut notices);
    (visible.join("\n").trim_end().to_string(), notices)
}

fn finish_report(report: &mut Option<Vec<&str>>, notices: &mut Vec<SyntheticNotice>) {
    if let Some(lines) = report.take() {
        notices.push(SyntheticNotice::Subagent(Box::new(subagent_card(&lines))));
    }
}

fn subagent_card(lines: &[&str]) -> crate::session_mailbox::CronCard {
    let mut head = None;
    let mut body: Vec<&str> = Vec::new();
    for line in lines {
        match head {
            None if line.trim().is_empty() => {}
            None => head = Some(line.trim()),
            Some(_) => body.push(line.strip_prefix("  ").unwrap_or(line)),
        }
    }
    let head = head.unwrap_or_default();
    let (handle, rest) = head.split_once(" [").unwrap_or((head, ""));
    let (status, _) = rest.split_once(']').unwrap_or((rest, ""));
    let elapsed_ms = head
        .split(" · ")
        .find_map(|part| Some(part.strip_suffix('s')?.parse::<f64>().ok()? * 1000.0))
        .map_or(0, |ms| ms as u64);
    crate::session_mailbox::CronCard {
        name: format!(
            "subagent/{}",
            if handle.is_empty() { "run" } else { handle }
        ),
        body: body.join("\n").trim().to_string(),
        failed: !matches!(status, "completed" | "stopped"),
        reminder: false,
        elapsed_ms,
    }
}

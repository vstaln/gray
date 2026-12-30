use super::*;

const REFLOW_REPLAY_ROWS: usize = 1000;

enum Replay {
    Welcome(Vec<Line<'static>>),
    Rows(
        Vec<Line<'static>>,
        Vec<HyperlinkTarget>,
        ratatui::style::Color,
    ),
    ToolBox(Vec<Line<'static>>, Vec<HyperlinkTarget>),
    Styled(Vec<Line<'static>>, Vec<HyperlinkTarget>),
    Gap,
}

impl Replay {
    fn painted_rows_at_least(&self) -> usize {
        match self {
            Self::Welcome(lines)
            | Self::Rows(lines, ..)
            | Self::ToolBox(lines, _)
            | Self::Styled(lines, _) => lines
                .iter()
                .filter(|l| !crate::composer::transcript::transcript_row_is_blank(l))
                .count(),
            Self::Gap => 0,
        }
    }

    fn format(entry: &TranscriptEntry, w: usize, screen_h: u16, hide_thinking: bool) -> Self {
        match entry {
            TranscriptEntry::Welcome => Self::Welcome(build_welcome_lines(w)),
            TranscriptEntry::UserPrompt(text, attached) => {
                let (lines, links) =
                    crate::composer::transcript::format_user_prompt_lines(text, attached, w);
                Self::Rows(lines, links, crate::theme::theme().surface_bg)
            }
            TranscriptEntry::ToolBox { header, body } => Self::ToolBox(
                crate::composer::transcript::format_tool_box_lines(header.clone(), body, w),
                Vec::new(),
            ),
            TranscriptEntry::ToolBoxLines {
                header,
                body,
                links,
            } => {
                let (lines, images) = crate::composer::transcript::format_tool_box_lines_multi(
                    header, body, links, w,
                );
                Self::ToolBox(lines, images)
            }
            TranscriptEntry::StyledLines {
                lines,
                hyperlinks,
                table_source,
            } => {
                let (lines, hyperlinks) = match table_source {
                    Some(source) => crate::composer::transcript::redraw_tables(source, lines, w),
                    None => (lines.clone(), hyperlinks.clone()),
                };
                Self::Styled(lines, hyperlinks)
            }
            TranscriptEntry::ThinkingRun(text) => Self::Rows(
                crate::composer::transcript::thinking_block_rows(
                    text,
                    crate::composer::transcript::prose_width(w),
                    false,
                    hide_thinking,
                ),
                Vec::new(),
                crate::theme::theme().window_bg,
            ),
            TranscriptEntry::Gap(_) => Self::Gap,
            TranscriptEntry::Mascot => Self::Styled(
                crate::mascot::mascot_lines(
                    u16::try_from(w).unwrap_or(u16::MAX),
                    screen_h,
                    Some(w),
                )
                .unwrap_or_default(),
                Vec::new(),
            ),
        }
    }
}

impl Tui {
    pub(crate) fn reanchor_viewport(&mut self, cols: u16) {
        self.last_width = cols;
        if let Ok((_, rows)) = crossterm::terminal::size() {
            self.last_height = rows;
        }
        self.pending_resize = None;

        let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
        self.atomic(|t| {
            let _ = t.terminal.clear();
        });
    }

    pub(super) fn commit_markdown_tail(&mut self) {
        self.drain_reveal();

        let mut held = crate::composer::transcript::linkify::flush();
        held.push_str(&std::mem::take(&mut self.stream_punct_hold));
        if !held.is_empty() {
            let linked = crate::composer::transcript::linkify::rewrite_final(&held);
            self.markdown_renderer
                .push_and_render(&linked, Some(gray_markdown::get_syntect()));
        }
        let start = std::mem::take(&mut self.committed_markdown_bytes);
        let source = self.markdown_renderer.source()[start..].to_string();
        let output = std::mem::replace(
            &mut self.markdown_renderer,
            gray_markdown::StreamingMarkdownRenderer::new(
                gray_markdown::gray_markdown_style(),
                true,
            ),
        )
        .finish_tail_into_output(Some(gray_markdown::get_syntect()));
        if output.lines.len() > self.committed_markdown_lines {
            if self.committed_markdown_lines == 0 {
                self.ensure_gap();
            }
            let remaining_lines: Vec<Line<'static>> =
                output.lines[self.committed_markdown_lines..].to_vec();
            let offset = self.committed_markdown_lines;

            self.push_markdown_lines(remaining_lines, &output.hyperlinks, offset, &source);
        }
        self.committed_markdown_lines = 0;
    }

    pub(crate) fn begin_sync(&mut self) {
        if self.sync_depth == 0 {
            let _ = crossterm::execute!(
                std::io::stdout(),
                crossterm::terminal::BeginSynchronizedUpdate
            );
        }
        self.sync_depth += 1;
    }

    pub(crate) fn end_sync(&mut self) {
        self.sync_depth = self.sync_depth.saturating_sub(1);
        if self.sync_depth == 0 {
            let _ = crossterm::execute!(
                std::io::stdout(),
                crossterm::terminal::EndSynchronizedUpdate
            );
        }
    }

    pub(crate) fn atomic<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.begin_sync();
        self.batch_depth += 1;
        let out = f(self);
        self.batch_depth -= 1;
        if self.batch_depth == 0 {
            let _ = self.draw();
        }
        self.end_sync();
        out
    }

    pub(crate) fn insert_paragraph(&mut self, lines: &[Line<'static>], bg: ratatui::style::Color) {
        self.insert_rows(
            lines
                .iter()
                .map(|line| (line.clone(), Vec::new(), bg))
                .collect(),
        );
    }

    pub(crate) fn insert_rows(&mut self, rows: Vec<BatchedInsert>) {
        if self.modal_open {
            self.modal_pending.extend(rows);
            return;
        }
        if let Some(batch) = &mut self.insert_batch {
            batch.extend(rows);
            return;
        }
        if rows.is_empty() {
            return;
        }
        self.atomic(|t| {
            let _ = draw::settle_band(t);
            let _ = t.terminal.insert_before(rows.len() as u16, |buf| {
                transcript::paint_insert_rows(buf, &rows);
            });
        });
    }

    pub(crate) fn repaint_for_palette(&mut self) {
        if palette_repaint_due(self.painted_palette, crate::theme::theme(), self.modal_open) {
            self.reflow_on_resize(self.last_width);
        }
    }

    pub(crate) fn reflow_on_resize(&mut self, new_cols: u16) {
        self.atomic(|t| t.reflow_on_resize_inner(new_cols));
    }

    pub(crate) fn refresh_transcript(&mut self) {
        let w = self.last_width;
        self.reflow_on_resize(w);
    }

    pub(super) fn reflow_on_resize_inner(&mut self, new_cols: u16) {
        self.reflow_unsynced(new_cols);
    }

    pub(super) fn reflow_unsynced(&mut self, new_cols: u16) {
        self.painted_palette = crate::theme::theme();
        let _ = self.hide_background();
        self.last_width = new_cols;
        let size = crossterm::terminal::size().ok();
        if let Some((_, rows)) = size {
            self.last_height = rows;
        }

        self.drain_reveal();

        self.modal_pending.clear();

        let (cols, rows) = size.unwrap_or((new_cols, self.last_height));
        let _ = self
            .terminal
            .clear_scrollback_and_screen(ratatui::layout::Size::new(cols, rows));

        let w = new_cols as usize;
        self.transcript.clear();
        self.gap_owed = false;
        self.begin_insert_batch();
        let entries = std::mem::take(&mut self.history_entries);
        let mut tail = Vec::new();
        let mut painted = 0;
        for entry in entries.iter().rev() {
            if painted >= REFLOW_REPLAY_ROWS {
                break;
            }
            let replay = Replay::format(entry, w, self.last_height.max(1), self.hide_thinking);
            painted += replay.painted_rows_at_least();
            tail.push(replay);
        }
        for replay in tail.into_iter().rev() {
            match replay {
                Replay::Welcome(lines) => {
                    self.record_rows(lines.clone());
                    self.insert_paragraph(&lines, crate::theme::theme().window_bg);
                }
                Replay::Rows(lines, links, bg) => {
                    self.emit_rows_with_hyperlinks(lines, links, bg);
                }
                Replay::ToolBox(lines, images) => self.emit_tool_box_rows(lines, images),
                Replay::Styled(lines, hyperlinks) => self.emit_styled(lines, hyperlinks),
                Replay::Gap => self.gap_owed = true,
            }
        }
        self.history_entries = entries;
        if let Some(rows) = &mut self.insert_batch {
            rows.drain(..rows.len().saturating_sub(REFLOW_REPLAY_ROWS));
        }
        self.end_insert_batch();

        if self.batch_depth == 0 {
            let _ = self.draw();
        }
    }

    pub(crate) fn retract_slash_echo(&mut self, cmd: &str) -> bool {
        let echoed = matches!(
            self.history_entries.last(),
            Some(TranscriptEntry::UserPrompt(text, _)) if text.trim() == cmd
        );
        if !echoed {
            return false;
        }
        self.history_entries.pop();
        self.reflow_on_resize(self.last_width);
        true
    }

    pub(crate) fn pop_mascot(&mut self) -> bool {
        crate::mascot::set_mascot_shown(false);
        if !crate::composer::transcript::drop_mascot_entry(&mut self.history_entries) {
            return false;
        }
        self.reflow_on_resize(self.last_width);
        true
    }
}

use super::*;

impl Tui {
    pub(crate) fn upsert_live_tool(
        &mut self,
        id: &str,
        header: Vec<Line<'static>>,
        running: bool,
        verbless: bool,
    ) {
        if let Some(slot) = self.live_tools.iter_mut().find(|t| t.id == id) {
            slot.header = header;
            if running && !slot.running {
                slot.started = Some(std::time::Instant::now());
            }
            slot.running = running;
            slot.verbless = verbless;
        } else {
            self.live_tools.push(LiveTool {
                id: id.to_string(),
                header,
                running,
                verbless,
                started: running.then(std::time::Instant::now),
                tail: LiveToolTail::default(),
            });
        }
        let _ = self.draw();
    }

    pub(crate) fn push_live_tool_output(&mut self, id: &str, bytes: &[u8]) {
        if let Some(slot) = self.live_tools.iter_mut().find(|t| t.id == id) {
            slot.tail.feed(bytes);
        }
    }

    pub(crate) fn remove_live_tool(&mut self, id: &str) {
        if let Some(pos) = self.live_tools.iter().position(|t| t.id == id) {
            self.live_tools.remove(pos);
            let _ = self.draw();
        }
    }

    pub(crate) fn live_tool_rows(&self, w: usize) -> Vec<Line<'static>> {
        let elapsed = self
            .turn_started
            .or_else(|| self.status.as_ref().map(|(started, _)| *started))
            .map(|started| started.elapsed())
            .unwrap_or_default();
        live_tool_rows(&self.live_tools, elapsed, w)
    }

    pub(crate) fn stream_tail_rows(&mut self, w: usize) -> Vec<Line<'static>> {
        if self.thinking && !self.hide_thinking {
            return if self.pending.trim().is_empty() {
                Vec::new()
            } else {
                self.thinking_tail_rows(transcript::prose_width(w))
            };
        }
        let view = self.markdown_renderer.view();
        let start = self.committed_markdown_lines.min(view.lines.len());
        let lines = &view.lines[start..];
        let max_w = transcript::prose_width(w);
        let wrapped = |line: &Line<'static>| {
            let mut rows = transcript::wrap_styled_line(line.clone(), max_w);
            for row in rows.iter_mut().filter(|row| !row.spans.is_empty()) {
                row.spans.insert(0, transcript::left_pad());
            }
            rows
        };
        // Only the end of a long tail fits on the screen. The first line stays,
        // because the gap above the tail depends on it.
        let mut shown = 0;
        let mut kept: Vec<Vec<Line<'static>>> = Vec::new();
        let mut rest = lines.iter();
        while shown < usize::from(self.last_height)
            && let Some(line) = rest.next_back()
        {
            let rows = wrapped(line);
            shown += rows.len();
            kept.push(rows);
        }
        kept.extend(rest.next().map(wrapped));
        kept.into_iter().rev().flatten().collect()
    }

    fn thinking_tail_rows(&mut self, width: usize) -> Vec<Line<'static>> {
        let theme = crate::theme::theme();
        if let Some(tail) = &self.thinking_tail
            && tail.width == width
            && tail.theme == theme
            && tail.text == self.pending
        {
            return tail.rows.clone();
        }
        let rows = transcript::thinking_run_rows(&self.pending, width, false);
        self.thinking_tail = Some(ThinkingTail {
            text: self.pending.clone(),
            width,
            theme,
            rows: rows.clone(),
        });
        rows
    }

    pub(crate) fn live_tool_overflow(&self) -> usize {
        live_tool_overflow(self.live_tools.len())
    }

    pub(crate) fn between_thinking_lines(&self) -> bool {
        self.thinking && !self.hide_thinking && self.pending.trim().is_empty()
    }

    pub(crate) fn clear_live_tools(&mut self) {
        if !self.live_tools.is_empty() {
            self.live_tools.clear();
            let _ = self.draw();
        }
    }
}

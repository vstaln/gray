use super::*;

const REPLAY_TAIL_MESSAGES: usize = 200;

impl Tui {
    pub fn push_tool_box(&mut self, header: Line<'static>, body: Vec<Line<'static>>) {
        self.atomic(|t| {
            t.insert_tool_box(header, body);
            t.ensure_gap();
        });
        cap_history_entries(&mut self.history_entries);
        let _ = std::io::stdout().flush();
    }

    pub fn push_tool_box_lines(
        &mut self,
        header: Vec<Line<'static>>,
        body: Vec<Line<'static>>,
        links: Vec<HyperlinkTarget>,
    ) {
        self.atomic(|t| {
            t.insert_tool_box_lines(header, body, links);
            t.ensure_gap();
        });
        cap_history_entries(&mut self.history_entries);
        let _ = std::io::stdout().flush();
    }

    fn insert_tool_box_lines(
        &mut self,
        header: Vec<Line<'static>>,
        body: Vec<Line<'static>>,
        images: Vec<HyperlinkTarget>,
    ) {
        self.flush_markdown();
        self.ensure_gap();
        let w = self.width().max(10);
        let (box_lines, image_links) = format_tool_box_lines_multi(&header, &body, &images, w);
        self.history_entries
            .push(crate::composer::TranscriptEntry::ToolBoxLines {
                header,
                body,
                links: images,
            });
        self.emit_tool_box_rows(box_lines, image_links);
    }

    pub(crate) fn emit_tool_box_rows(
        &mut self,
        lines: Vec<Line<'static>>,
        images: Vec<HyperlinkTarget>,
    ) {
        let mut hyperlinks = extract_tool_hyperlinks(&lines);
        hyperlinks.extend(images);
        self.emit_rows_with_hyperlinks(lines, hyperlinks, crate::theme::theme().surface_bg);
    }

    fn insert_tool_box(&mut self, header: Line<'static>, body: Vec<Line<'static>>) {
        self.flush_markdown();
        self.ensure_gap();
        let w = self.width().max(10);
        let box_lines = format_tool_box_lines(header.clone(), &body, w);
        let hyperlinks = extract_tool_hyperlinks(&box_lines);
        self.history_entries
            .push(crate::composer::TranscriptEntry::ToolBox { header, body });
        self.emit_rows_with_hyperlinks(box_lines, hyperlinks, crate::theme::theme().surface_bg);
    }

    pub(crate) fn push_line_styled(&mut self, line: String, style: Style) {
        let l = Line::from(vec![Span::styled(line, style)]);
        self.push_styled_lines_with_hyperlinks(vec![l], &[], 0);
    }

    pub(crate) fn append_thinking_text(&mut self, fragment: &str, terminated: bool) {
        if !matches!(
            self.history_entries.last(),
            Some(crate::composer::TranscriptEntry::ThinkingRun(_))
        ) {
            self.history_entries
                .push(crate::composer::TranscriptEntry::ThinkingRun(String::new()));
            cap_history_entries(&mut self.history_entries);
        }
        if let Some(crate::composer::TranscriptEntry::ThinkingRun(run)) =
            self.history_entries.last_mut()
        {
            run.push_str(fragment);
            if terminated {
                run.push('\n');
            }
        }
    }

    pub(crate) fn thinking_run_mid_line(&self) -> bool {
        matches!(
            self.history_entries.last(),
            Some(crate::composer::TranscriptEntry::ThinkingRun(run))
                if !run.is_empty() && !run.ends_with('\n')
        )
    }

    pub(crate) fn flush_thinking_fragment(&mut self, fragment: &str, terminated: bool) {
        self.drain_reveal();
        let mid_line = self.thinking_run_mid_line();
        let started = !matches!(
            self.history_entries.last(),
            Some(crate::composer::TranscriptEntry::ThinkingRun(_))
        );
        self.append_thinking_text(fragment, terminated);
        if started {
            self.paint_thinking_label();
        }
        if let Some(text) = thinking_paint_text(fragment, mid_line) {
            self.paint_thinking_fragment(text);
        }
    }

    pub(crate) fn paint_thinking_label(&mut self) {
        self.emit_styled(vec![thinking_label()], Vec::new());
        let _ = std::io::stdout().flush();
    }

    pub(crate) fn paint_thinking_hidden_label(&mut self) {
        self.ensure_gap();
        self.emit_styled(vec![super::rows::thinking_hidden_label()], Vec::new());
        let _ = std::io::stdout().flush();
    }

    pub(crate) fn paint_thinking_fragment(&mut self, fragment: &str) {
        let lines = thinking_fragment_rows(fragment, prose_width(self.width()));
        self.emit_styled(lines, Vec::new());
        let _ = std::io::stdout().flush();
    }

    pub(crate) fn render_and_insert_styled_lines(
        &mut self,
        lines: &[Line<'static>],
        hyperlinks: &[HyperlinkTarget],
        width: usize,
    ) -> Vec<Line<'static>> {
        if lines.is_empty() {
            return Vec::new();
        }
        let max_w = prose_width(width);
        let mut by_line: HashMap<usize, Vec<&HyperlinkTarget>> = HashMap::new();
        for h in hyperlinks {
            by_line.entry(h.line_index).or_default().push(h);
        }
        let mut all_wrapped: Vec<(Line<'static>, Vec<HyperlinkTarget>)> = Vec::new();
        let mut probe = super::linkify::PathProbe::default();
        for (idx, line) in lines.iter().enumerate() {
            let line_hyperlinks = by_line.get(&idx).cloned().unwrap_or_default();
            for (mut l, src_range) in wrap_styled_line_with_ranges(line.clone(), max_w) {
                let hl_owned: Vec<HyperlinkTarget> = if src_range.end == usize::MAX {
                    line_hyperlinks.iter().map(|h| (*h).clone()).collect()
                } else {
                    line_hyperlinks
                        .iter()
                        .filter_map(|h| {
                            let s = h.column_range.start.max(src_range.start);
                            let e = h.column_range.end.min(src_range.end);
                            if s >= e {
                                return None;
                            }
                            let mut hc = (*h).clone();
                            hc.column_range = (s - src_range.start)..(e - src_range.start);
                            Some(hc)
                        })
                        .collect()
                };
                if !l.spans.is_empty() {
                    l.spans.insert(0, left_pad());
                }
                let hl_owned = super::linkify::merge_file_links(&l, hl_owned, &mut probe);
                all_wrapped.push((l, hl_owned));
            }
        }
        let lines_only: Vec<Line<'static>> = all_wrapped.iter().map(|(l, _)| l.clone()).collect();
        let bg = crate::theme::theme().window();
        self.insert_rows(
            all_wrapped
                .into_iter()
                .map(|(line, hls)| (line, hls, bg))
                .collect(),
        );
        lines_only
    }

    pub fn push_styled_lines_with_hyperlinks(
        &mut self,
        lines: Vec<Line<'static>>,
        hyperlinks: &[HyperlinkTarget],
        line_offset: usize,
    ) {
        self.push_markdown_lines(lines, hyperlinks, line_offset, "");
    }

    pub(crate) fn push_markdown_lines(
        &mut self,
        lines: Vec<Line<'static>>,
        hyperlinks: &[HyperlinkTarget],
        line_offset: usize,
        source: &str,
    ) {
        if lines.is_empty() {
            return;
        }
        let rebased = rebase_hyperlinks_for_slice(hyperlinks, line_offset, lines.len());

        self.drain_reveal();
        self.history_entries
            .push(crate::composer::TranscriptEntry::StyledLines {
                lines: lines.clone(),
                hyperlinks: rebased.clone(),
                table_source: has_table(source).then(|| source.to_string()),
            });
        self.emit_styled(lines, rebased);
        cap_history_entries(&mut self.history_entries);
        let _ = std::io::stdout().flush();
    }

    pub(crate) fn push_mascot(&mut self) -> bool {
        let w = self.width().max(10);
        let cols = u16::try_from(w).unwrap_or(u16::MAX);
        let rows = self.last_height.max(1);
        let Some(lines) = crate::mascot::mascot_lines(cols, rows, Some(w)) else {
            return false;
        };
        crate::mascot::set_mascot_shown(true);
        self.flush_markdown();
        self.ensure_gap();
        self.history_entries
            .push(crate::composer::TranscriptEntry::Mascot);
        cap_history_entries(&mut self.history_entries);
        self.emit_styled(lines, Vec::new());
        self.ensure_gap();
        let _ = std::io::stdout().flush();
        true
    }

    pub fn push_dim(&mut self, line: String) {
        if !line.contains('\n')
            && self.home_toast(Line::styled(
                line.trim().to_string(),
                Style::default().fg(crate::theme::theme().tool_dim),
            ))
        {
            return;
        }
        let lines: Vec<Line<'static>> = line
            .split('\n')
            .map(|l| {
                Line::from(vec![Span::styled(
                    l.to_string(),
                    Style::new().add_modifier(Modifier::DIM),
                )])
            })
            .collect();
        self.push_styled_lines_with_hyperlinks(lines, &[], 0);
    }

    pub fn push_error(&mut self, msg: &str) {
        self.push_styled_lines_with_hyperlinks(error_lines(msg), &[], 0);
    }

    pub fn push_compaction_summary(&mut self, summary: &str) {
        let (lines, hyperlinks) = render_markdown_lines(summary, Some(self.width()));
        if lines.is_empty() {
            return;
        }
        self.push_markdown_lines(lines, &hyperlinks, 0, summary);
    }

    pub fn push_action(&mut self, text: &str, detail: Option<&str>) {
        let mut spans = vec![
            Span::styled(
                "✓ ",
                Style::default()
                    .fg(crate::theme::theme().success)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                text.to_string(),
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        if let Some(d) = detail {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                d.to_string(),
                Style::default().fg(crate::theme::theme().text_muted),
            ));
        }
        let line = Line::from(spans);
        if self.home_toast(line.clone()) {
            return;
        }
        let line = self.indent_home_receipt(line);
        self.push_styled_lines_with_hyperlinks(vec![line], &[], 0);
    }

    pub fn push_card(&mut self, title: &str, summary: &str) {
        let theme = crate::theme::theme();
        let mut lines = vec![Line::from(vec![
            Span::styled(
                "\u{203b} ",
                Style::default()
                    .fg(theme.text_muted)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                title.to_string(),
                Style::default()
                    .fg(theme.text_bright)
                    .add_modifier(Modifier::BOLD),
            ),
        ])];
        let paragraphs = summary
            .split("\n\n")
            .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|p| !p.is_empty());
        for para in paragraphs {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(para, Style::default().fg(theme.text_muted)),
            ]));
        }
        let lines = lines
            .into_iter()
            .map(|l| self.indent_home_receipt(l))
            .collect();
        self.flush_markdown();
        self.ensure_gap();
        self.push_styled_lines_with_hyperlinks(lines, &[], 0);
        self.ensure_gap();
    }

    fn indent_home_receipt(&self, mut line: Line<'static>) -> Line<'static> {
        let indent = home_receipt_indent(self.is_home(), self.width());
        if indent > 0 {
            line.spans.insert(0, Span::raw(" ".repeat(indent)));
        }
        line
    }

    pub fn push_warning(&mut self, text: &str) {
        let line = Line::from(vec![
            Span::styled(
                "⚠ ",
                Style::default()
                    .fg(crate::theme::theme().error_soft)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                text.to_string(),
                Style::default().fg(crate::theme::theme().text_soft),
            ),
        ]);
        if self.home_toast(line.clone()) {
            return;
        }
        let line = self.indent_home_receipt(line);
        self.push_styled_lines_with_hyperlinks(vec![line], &[], 0);
    }

    pub fn replay_session_history_with_tools(
        &mut self,
        history: std::sync::Arc<Vec<gray_core::Message>>,
        cwd: &std::path::Path,
        display: crate::tool_fmt::ToolDisplay<'_>,
        asks: std::collections::HashMap<String, Vec<crate::tool_fmt::ask_card::AskedRow>>,
        tail: Vec<String>,
    ) {
        self.left_home = true;
        let estimate: usize = history.iter().map(crate::compact::estimate_tokens).sum();
        let start = history
            .len()
            .checked_sub(REPLAY_TAIL_MESSAGES)
            .and_then(|cut| {
                history[..=cut]
                    .iter()
                    .rposition(|m| crate::session_store::real_user_text(m).is_some())
            })
            .unwrap_or(0);
        if start > 0 {
            self.push_dim(format!(
                "{start} earlier messages not shown · the agent still has the full history"
            ));
            self.ensure_gap();
        }
        self.replay_queue = Some(Box::new(crate::composer::ReplayQueue {
            history,
            next: start,
            tail,
            tool_calls: HashMap::new(),
            labels: display.labels.cloned(),
            previews: display.previews.cloned(),
            cwd: cwd.to_path_buf(),
            estimate,
            asks,
        }));
        self.replay_for(std::time::Duration::from_secs(2));
    }

    pub(crate) fn tick_replay(&mut self) {
        self.replay_for(std::time::Duration::from_millis(4));
    }

    fn replay_for(&mut self, budget: std::time::Duration) {
        let Some(mut q) = self.replay_queue.take() else {
            return;
        };
        let deadline = std::time::Instant::now() + budget;
        self.begin_insert_batch();
        while q.next < q.history.len() {
            let display = crate::tool_fmt::ToolDisplay {
                labels: q.labels.as_ref(),
                previews: q.previews.as_ref(),
            };
            self.replay_entry(
                &q.history[q.next],
                &mut q.tool_calls,
                &mut q.asks,
                &q.cwd,
                display,
            );
            q.next += 1;
            if std::time::Instant::now() >= deadline {
                break;
            }
        }
        let done = q.next >= q.history.len();
        if done {
            let display = crate::tool_fmt::ToolDisplay {
                labels: q.labels.as_ref(),
                previews: q.previews.as_ref(),
            };
            for (_id, (name, args)) in q.tool_calls.drain() {
                let header = crate::tool_fmt::format_tool_card_lines(
                    &name,
                    &args,
                    Some(&q.cwd),
                    display.label(&name),
                    display.preview(&name),
                );
                self.push_tool_box_lines(header, Vec::new(), Vec::new());
            }
            self.seed_estimate_usage(q.estimate);
            let tail = std::mem::take(&mut q.tail);
            let trailer = !tail.is_empty();
            if trailer {
                self.ensure_gap();
            }
            for line in tail {
                self.push_dim(line);
            }
            if trailer {
                self.ensure_gap();
            }
        }
        self.end_insert_batch();
        if !done {
            self.replay_queue = Some(q);
        }
        let _ = self.draw();
    }

    fn replay_entry(
        &mut self,
        msg: &gray_core::Message,
        tool_calls: &mut HashMap<String, (String, serde_json::Value)>,
        asks: &mut HashMap<String, Vec<crate::tool_fmt::ask_card::AskedRow>>,
        cwd: &std::path::Path,
        display: crate::tool_fmt::ToolDisplay<'_>,
    ) {
        {
            match msg.role {
                gray_core::Role::User => {
                    let mut user_text = String::new();
                    let mut boundary = false;
                    let mut attached: Vec<std::path::PathBuf> = Vec::new();
                    let mut recalled_markers = Vec::new();
                    let mut unanchored_markers = Vec::new();
                    let mut add_attachment = |text: &str, path: std::path::PathBuf| {
                        use crate::repl::attachments::{attachment_marker, attachment_markers};
                        let marker = attachment_marker(&path);
                        if let Some((range, _)) = attachment_markers(text).pop()
                            && range.end == text.len()
                            && recalled_markers
                                .last()
                                .is_none_or(|(last, _)| *last != range)
                        {
                            recalled_markers.push((range, marker));
                        } else {
                            unanchored_markers.push(marker);
                        }
                        attached.push(path);
                    };
                    let mut media_stubs: Vec<String> = Vec::new();
                    let has_tool_result = msg
                        .content
                        .iter()
                        .any(|b| matches!(b, gray_core::ContentBlock::ToolResult { .. }));
                    let mut tool_media_stubs: Vec<std::path::PathBuf> = msg
                        .content
                        .iter()
                        .filter_map(|b| match b {
                            gray_core::ContentBlock::Text { text } => {
                                media_stub_saved_path(text).filter(|p| p.is_file())
                            }
                            _ => None,
                        })
                        .collect();
                    for block in &msg.content {
                        match block {
                            gray_core::ContentBlock::Text { text } => {
                                if is_media_stub_text(text) {
                                    if has_tool_result {
                                        continue;
                                    }
                                    match media_stub_saved_path(text).filter(|p| p.is_file()) {
                                        Some(saved) => add_attachment(&user_text, saved),
                                        None => media_stubs.push(text.trim().to_string()),
                                    }
                                    boundary =
                                        !crate::repl::attachments::attachment_markers(&user_text)
                                            .last()
                                            .is_some_and(|(range, _)| range.end == user_text.len());
                                    continue;
                                }
                                if boundary {
                                    user_text.push('\n');
                                    boundary = false;
                                }
                                user_text.push_str(text);
                            }
                            gray_core::ContentBlock::StructuredInput { kind, .. } => {
                                if !user_text.is_empty() {
                                    user_text.push('\n');
                                }
                                user_text.push_str("[component event: ");
                                user_text.push_str(kind);
                                user_text.push(']');
                            }
                            gray_core::ContentBlock::Image { media_type, data }
                            | gray_core::ContentBlock::Media {
                                media_type, data, ..
                            } => {
                                if has_tool_result {
                                    continue;
                                }
                                if let Some(p) =
                                    gray_core::paths::materialize_media(media_type, data)
                                {
                                    add_attachment(&user_text, p);
                                }
                            }
                            gray_core::ContentBlock::ToolResult {
                                id,
                                content,
                                is_error,
                                elapsed_ms,
                            } => replay_tool_result(
                                self,
                                tool_calls,
                                asks,
                                ReplayResult {
                                    id,
                                    content,
                                    is_error: *is_error,
                                    elapsed_ms: *elapsed_ms,
                                },
                                cwd,
                                display,
                                &mut tool_media_stubs,
                            ),
                            _ => {}
                        }
                    }
                    let typed = !msg.injected
                        && msg
                            .content
                            .iter()
                            .any(|b| matches!(b, gray_core::ContentBlock::Text { .. }));
                    if !user_text.is_empty() || !attached.is_empty() || !media_stubs.is_empty() {
                        let (visible, notices) = super::split_synthetic_prompt(&user_text);
                        let show_prompt = !msg.injected
                            || visible.starts_with(crate::session_send::SEND_FROM_PREFIX);
                        if show_prompt && (!visible.is_empty() || !attached.is_empty()) {
                            let shown = crate::session_send::display_prompt(&visible);
                            self.push_user_prompt(&shown, &attached, true);
                        }
                        for notice in notices {
                            match notice {
                                super::SyntheticNotice::Dim(line) => {
                                    self.push_dim(format!("\u{2b22} {line}"));
                                }
                                super::SyntheticNotice::Job(card) => {
                                    let (header, body) = crate::repl::notice::job_card_lines(&card);
                                    self.push_tool_box(header, body);
                                }
                                super::SyntheticNotice::Monitor(card) => {
                                    let (header, body) =
                                        crate::repl::notice::monitor_card_lines(&card);
                                    self.push_tool_box(header, body);
                                }
                                super::SyntheticNotice::Subagent(card) => {
                                    let (header, body) =
                                        crate::repl::notice::cron_card_lines(&card, self.width());
                                    self.push_tool_box(header, body);
                                }
                            }
                        }
                        for stub in &media_stubs {
                            self.push_dim(format!("\u{2b22} {stub}"));
                        }
                        if !msg.injected && ((typed && !visible.is_empty()) || !attached.is_empty())
                        {
                            for (range, marker) in recalled_markers.into_iter().rev() {
                                user_text.replace_range(range, &marker);
                            }
                            let shown = crate::session_send::display_prompt(&user_text);
                            let (mut text, _) = super::split_synthetic_prompt(&shown);
                            for marker in unanchored_markers {
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(&marker);
                            }
                            self.history.push(crate::prompt_history::Entry {
                                text,
                                attachments: attached,
                            });
                            if self.history.len() > 100 {
                                self.history.remove(0);
                            }
                            self.history_idx = None;
                        }
                    }
                }
                gray_core::Role::Assistant => {
                    for block in &msg.content {
                        match block {
                            gray_core::ContentBlock::Thinking { text, .. } => {
                                if !text.trim().is_empty() {
                                    self.ensure_gap();
                                    let rows = thinking_block_rows(
                                        text,
                                        prose_width(self.width()),
                                        false,
                                        self.hide_thinking,
                                    );
                                    self.push_styled_lines_with_hyperlinks(rows, &[], 0);
                                }
                            }
                            gray_core::ContentBlock::Text { text } => {
                                let clean = strip_ansi(text);
                                if clean.trim() == "(empty)" {
                                    continue;
                                }
                                if !clean.trim().is_empty() {
                                    self.ensure_gap();

                                    let tw = prose_width(self.width().max(10));
                                    let mut buffers = gray_markdown::MarkdownBuffers::new();
                                    let (output, _) =
                                        gray_markdown::render_markdown_ratatui_with_buffers_width(
                                            &clean,
                                            gray_markdown::gray_markdown_style(),
                                            true,
                                            &mut buffers,
                                            Some(gray_markdown::get_syntect()),
                                            Some(tw),
                                        );
                                    self.push_markdown_lines(
                                        output.lines,
                                        &output.hyperlinks,
                                        0,
                                        &clean,
                                    );
                                }
                            }
                            gray_core::ContentBlock::ToolUse { id, name, args, .. } => {
                                tool_calls.insert(id.clone(), (name.clone(), args.clone()));
                            }
                            _ => {}
                        }
                    }
                }
                gray_core::Role::System => {
                    for block in &msg.content {
                        if let gray_core::ContentBlock::ToolResult {
                            id,
                            content,
                            is_error,
                            elapsed_ms,
                        } = block
                        {
                            replay_tool_result(
                                self,
                                tool_calls,
                                asks,
                                ReplayResult {
                                    id,
                                    content,
                                    is_error: *is_error,
                                    elapsed_ms: *elapsed_ms,
                                },
                                cwd,
                                display,
                                &mut Vec::new(),
                            );
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn media_stub_saved_path(text: &str) -> Option<std::path::PathBuf> {
    let t = text.trim();
    if !is_media_stub_text(t) {
        return None;
    }
    let rest = t.split("Saved to ").nth(1)?;
    let path = rest.split("; read it to re-view]").next()?.trim();
    (!path.is_empty()).then(|| std::path::PathBuf::from(path))
}

pub(crate) fn is_media_stub_text(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('[') && t.ends_with(']') && t.contains(" elided from context (")
}

struct ReplayResult<'a> {
    id: &'a str,
    content: &'a str,
    is_error: bool,
    elapsed_ms: Option<u64>,
}

fn replay_tool_result(
    tui: &mut Tui,
    tool_calls: &mut HashMap<String, (String, serde_json::Value)>,
    asks: &mut HashMap<String, Vec<crate::tool_fmt::ask_card::AskedRow>>,
    result: ReplayResult<'_>,
    cwd: &std::path::Path,
    display: crate::tool_fmt::ToolDisplay<'_>,
    stub_images: &mut Vec<std::path::PathBuf>,
) {
    let ReplayResult {
        id,
        content,
        is_error,
        elapsed_ms,
    } = result;
    if let Some(rows) = asks.remove(id) {
        tui.push_tool_box(
            crate::tool_fmt::ask_card::asked_header(rows.len()),
            crate::tool_fmt::ask_card::asked_lines(&rows, "skipped"),
        );
    }
    let (name, args) = tool_calls
        .remove(id)
        .map(|(n, a)| (n, Some(a)))
        .unwrap_or_else(|| ("tool".to_string(), None));
    let (name, args) = if gray_core::kit::is_kit_name(&name)
        && let Some((target, inner_args)) = args.as_ref().and_then(gray_core::kit::run_request)
        && !(is_error && content == gray_core::kit::unknown_tool_message(&target))
    {
        (target, Some(inner_args))
    } else {
        (name, args)
    };
    let mut header = match args.as_ref() {
        Some(a) => crate::tool_fmt::format_tool_card_lines(
            &name,
            a,
            Some(cwd),
            display.label(&name),
            display.preview(&name),
        ),
        None => crate::tool_fmt::format_live_tool_header(
            &name,
            "",
            Some(cwd),
            display.label(&name),
            display.preview(&name),
        ),
    };
    if crate::tool_fmt::shows_as_error(&name, content, is_error) {
        header.truncate(1);
    }
    if name == "bash" && !crate::tool_fmt::is_background_bash(&name, args.as_ref()) {
        if let Some(ms) = elapsed_ms {
            crate::tool_fmt::append_tool_duration(
                &mut header,
                std::time::Duration::from_millis(ms),
            );
        } else if let Some(dur) = crate::tool_fmt::bash_output_elapsed(content) {
            crate::tool_fmt::append_tool_duration_str(&mut header, dur);
        }
    }
    crate::tool_fmt::append_bash_exit(&mut header, &name, content);
    let mut lines = crate::tool_fmt::format_tool_result_lines_with_context(
        &name,
        args.as_ref(),
        content,
        is_error,
        Some(cwd),
    );
    let mut links = Vec::new();
    if !is_error && !content.contains("\n[not run: `") {
        let images = crate::composer::transcript::rows::viewed_image_lines(
            &name,
            args.as_ref(),
            cwd,
            tui.width(),
        )
        .or_else(|| {
            let images =
                crate::composer::transcript::rows::attached_image_lines(stub_images, tui.width());
            if images.is_some() {
                stub_images.clear();
            }
            images
        });
        if let Some(images) = images {
            crate::composer::transcript::rows::append_preview(&mut lines, &mut links, images);
        }
    }
    tui.push_tool_box_lines(header, lines, links);
}

pub(crate) fn rebase_hyperlinks_for_slice(
    hyperlinks: &[HyperlinkTarget],
    line_offset: usize,
    len: usize,
) -> Vec<HyperlinkTarget> {
    hyperlinks
        .iter()
        .filter_map(|h| {
            if h.line_index < line_offset || h.line_index >= line_offset.saturating_add(len) {
                return None;
            }
            let mut hc = h.clone();
            hc.line_index -= line_offset;
            Some(hc)
        })
        .collect()
}

pub(crate) fn home_receipt_indent(home: bool, width: usize) -> usize {
    if !home {
        return 0;
    }
    crate::composer::home_column(width).0.saturating_sub(GUTTER)
}

pub(crate) fn error_lines(msg: &str) -> Vec<Line<'static>> {
    let theme = crate::theme::theme();
    msg.trim_end()
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            let style = if i == 0 {
                Style::default().fg(theme.error)
            } else {
                Style::default().fg(theme.text_muted)
            };
            Line::from(Span::styled(l.to_string(), style))
        })
        .collect()
}

fn has_table(source: &str) -> bool {
    source.lines().any(|line| {
        line.contains('|')
            && line.contains('-')
            && line
                .chars()
                .all(|c| matches!(c, '|' | '-' | ':' | '>') || c.is_whitespace())
    })
}

pub(crate) fn redraw_tables(
    source: &str,
    drawn: &[Line<'static>],
    width: usize,
) -> (Vec<Line<'static>>, Vec<HyperlinkTarget>) {
    let blank = |line: &&Line<'static>| line.spans.iter().all(|s| s.content.trim().is_empty());
    let above = drawn.iter().take_while(blank).count();
    let below = drawn.iter().rev().take_while(blank).count();
    let (body, mut links) = render_markdown_lines(source, Some(width));
    let skipped = body.iter().take_while(blank).count();
    let kept = body.len() - body.iter().rev().take_while(blank).count();
    for link in &mut links {
        link.line_index = (link.line_index + above).saturating_sub(skipped);
    }
    let lines = std::iter::repeat_n(Line::default(), above)
        .chain(body.into_iter().take(kept).skip(skipped))
        .chain(std::iter::repeat_n(Line::default(), below))
        .collect();
    (lines, links)
}

pub(crate) fn render_markdown_lines(
    text: &str,
    width: Option<usize>,
) -> (Vec<Line<'static>>, Vec<HyperlinkTarget>) {
    let clean = strip_ansi(text);
    if clean.trim().is_empty() {
        return (Vec::new(), Vec::new());
    }
    let tw = prose_width(width.unwrap_or(80).max(10));
    let mut buffers = gray_markdown::MarkdownBuffers::new();
    let (output, _) = gray_markdown::render_markdown_ratatui_with_buffers_width(
        &clean,
        gray_markdown::gray_markdown_style(),
        true,
        &mut buffers,
        Some(gray_markdown::get_syntect()),
        Some(tw),
    );
    (output.lines, output.hyperlinks)
}

fn extract_tool_hyperlinks(lines: &[Line<'static>]) -> Vec<HyperlinkTarget> {
    use unicode_width::UnicodeWidthStr;
    let mut out = Vec::new();
    let mut next_id = 1u32;
    let mut probe = super::linkify::PathProbe::default();
    for (line_index, line) in lines.iter().enumerate() {
        let content: String = line
            .spans
            .iter()
            .skip(1)
            .map(|s| s.content.as_ref())
            .collect();
        let mut i = 0usize;
        let bytes = content.as_bytes();
        while i < bytes.len() {
            let is_delim = |b: u8| {
                matches!(
                    b,
                    b' ' | b'\t' | b',' | b'"' | b'\'' | b'(' | b')' | b'[' | b']' | b'<' | b'>'
                )
            };
            if is_delim(bytes[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && !is_delim(bytes[i]) {
                i += 1;
            }
            let tok = &content[start..i];
            let tok = tok.trim_end_matches(['.', ':', ';']);
            if tok.is_empty() {
                continue;
            }
            let url = if tok.starts_with("http://")
                || tok.starts_with("https://")
                || tok.starts_with("file://")
            {
                Some(tok.to_string())
            } else if tok.len() > 1 && (tok.contains('/') || tok.contains('.')) {
                probe
                    .existing(tok)
                    .map(|path| super::linkify::file_url(&path))
            } else {
                None
            };
            if let Some(url) = url {
                let col_start = content[..start].width();
                let col_end = col_start + tok.width();
                out.push(HyperlinkTarget {
                    line_index,
                    column_range: col_start..col_end,
                    url,
                    id: next_id,
                });
                next_id += 1;
            }
        }
    }
    out
}

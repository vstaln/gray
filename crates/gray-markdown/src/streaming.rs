use std::ops::Range;

use crate::buffers::CodeBefore;
use crate::{
    HyperlinkTarget, MarkdownBuffers, MarkdownRenderOutput, MarkdownStyle, Syntect,
    render_markdown_ratatui_with_link_id,
};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FrozenState {
    pub(crate) lines_len: usize,

    pub(crate) source_bytes: usize,

    pub(crate) next_link_id: u32,
}

/// Code lines drawn again on every chunk. The rest of an open block is done.
const REDRAWN_CODE_LINES: usize = 2;

/// A top-level code block that is still being written. Only its last lines can
/// change, so only those are drawn again until the block closes.
struct OpenCode {
    fence: Range<usize>,

    fence_lines: usize,

    done: CodeBefore,

    output_lines: usize,

    next_link_id: u32,

    syntect: Option<u64>,
}

pub struct StreamingMarkdownRenderer {
    source: String,

    output: MarkdownRenderOutput,

    pub(crate) frozen: FrozenState,

    buffers: MarkdownBuffers,

    style: MarkdownStyle,

    pretty: bool,

    max_table_width: Option<usize>,

    highlighted: bool,

    open_code: Option<OpenCode>,
}

impl StreamingMarkdownRenderer {
    pub fn new(style: MarkdownStyle, pretty: bool) -> Self {
        Self {
            source: String::new(),
            output: MarkdownRenderOutput::default(),
            frozen: FrozenState::default(),
            buffers: MarkdownBuffers::new(),
            style,
            pretty,
            max_table_width: None,
            highlighted: false,
            open_code: None,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn frozen_source_len(&self) -> usize {
        self.frozen.source_bytes
    }

    pub fn frozen_lines_len(&self) -> usize {
        self.frozen.lines_len
    }

    pub fn set_max_table_width(&mut self, width: Option<usize>) {
        self.max_table_width = width;
    }

    pub fn render(&mut self, syntect: Option<&Syntect>) {
        self.rerender_tail(syntect);
    }

    pub fn push_and_render(&mut self, chunk: &str, syntect: Option<&Syntect>) {
        self.source.push_str(chunk);
        match self.open_code.take() {
            Some(open)
                if open.syntect == syntect.map(Syntect::id)
                    && self.is_open(&open.fence, open.done.bytes) =>
            {
                self.rerender_open(open, syntect)
            }
            _ => {
                let tail_start = self.rerender_tail(syntect);
                self.open_code = self.find_open_code(tail_start, syntect);
            }
        }
    }

    fn is_open(&self, fence: &Range<usize>, done: usize) -> bool {
        let code = &self.source[fence.end + done..];
        let fence = &self.source[fence.clone()];
        !code.contains('\r') && !code.lines().any(|line| closes(fence, line))
    }

    fn find_open_code(&mut self, tail_start: usize, syntect: Option<&Syntect>) -> Option<OpenCode> {
        let start = tail_start + self.buffers.last_fence?;
        let line = self.source[start..].split_inclusive('\n').next()?;
        let fence = start..start + line.len();
        let code = &self.source[fence.end..];
        let at_line_start = start == 0 || self.source.as_bytes()[start - 1] == b'\n';
        if tail_start != self.tail_start()
            || !at_line_start
            || code.lines().count() <= REDRAWN_CODE_LINES + 1
            || starts_blank(code)
            || self.follows_quote(start)
            || !self.is_open(&fence, 0)
        {
            return None;
        }
        let mut open = OpenCode {
            fence,
            fence_lines: 0,
            done: CodeBefore::default(),
            output_lines: 0,
            next_link_id: self.frozen.next_link_id,
            syntect: syntect.map(Syntect::id),
        };
        let probe = format!("{line}x");
        let block = self.buffers.open_block.take();
        open.fence_lines = self.render_code(&probe, 0, syntect).lines.len() - 1;
        self.buffers.open_block = block;
        let text = self.source[open.fence.start..].to_string();
        let drawn = self.render_code(&text, 0, syntect).lines.len();
        open.output_lines = self.output.lines.len().checked_sub(drawn)? + open.fence_lines;
        open.next_link_id = self.next_id_at(&open);
        self.settle(&mut open);
        Some(open)
    }

    /// A block right under a quote shares the bar of the quote on its first line.
    fn follows_quote(&self, start: usize) -> bool {
        let above = self.source[..start].lines().next_back();
        above.is_some_and(|line| line.trim_start().starts_with('>'))
    }

    fn next_id_at(&self, open: &OpenCode) -> u32 {
        let links = self.output.hyperlinks.iter();
        links
            .filter(|h| h.line_index < open.output_lines)
            .map(|h| h.id + 1)
            .fold(open.next_link_id, u32::max)
    }

    fn render_code(
        &mut self,
        text: &str,
        next_link_id: u32,
        syntect: Option<&Syntect>,
    ) -> MarkdownRenderOutput {
        render_markdown_ratatui_with_link_id(
            text,
            self.style,
            self.pretty,
            &mut self.buffers,
            syntect,
            self.max_table_width,
            next_link_id,
        )
        .0
    }

    fn rerender_open(&mut self, mut open: OpenCode, syntect: Option<&Syntect>) {
        let from = open.output_lines;
        self.output.lines.truncate(from);
        self.output.line_source_map.truncate(from);
        self.output.hyperlinks.retain(|h| h.line_index < from);

        let mut text = self.source[open.fence.clone()].to_string();
        text.push_str(&self.source[open.fence.end + open.done.bytes..]);
        self.buffers.code_before = open.done;
        let drawn = self.render_code(&text, open.next_link_id, syntect);
        self.buffers.code_before = CodeBefore::default();

        self.output
            .lines
            .extend(drawn.lines.into_iter().skip(open.fence_lines));
        self.attach_links(from, open.next_link_id);
        self.settle(&mut open);
        self.open_code = Some(open);
    }

    fn settle(&self, open: &mut OpenCode) {
        let rest = &self.source[open.fence.end + open.done.bytes..];
        let starts: Vec<usize> = rest.match_indices('\n').map(|(at, _)| at + 1).collect();
        // A blank line right after the fence would be dropped, so none may lead.
        let leads = |at: usize| !starts_blank(&rest[at..]);
        let done = starts.len().saturating_sub(REDRAWN_CODE_LINES);
        let Some(last) = starts[..done].iter().rposition(|at| leads(*at)) else {
            return;
        };
        open.done.bytes += starts[last];
        open.done.lines += last + 1;
        open.output_lines += last + 1;
        open.next_link_id = self.next_id_at(open);
    }

    fn rerender_tail(&mut self, syntect: Option<&Syntect>) -> usize {
        self.highlighted = syntect.is_some();

        self.output.lines.truncate(self.frozen.lines_len);
        self.output.line_source_map.truncate(self.frozen.lines_len);

        self.output
            .hyperlinks
            .retain(|h| h.line_index < self.frozen.lines_len);

        let tail_start = self.tail_start();
        let tail = &self.source[tail_start..];

        let (tail_output, checkpoint, tail_next_link_id) = render_markdown_ratatui_with_link_id(
            tail,
            self.style,
            self.pretty,
            &mut self.buffers,
            syntect,
            self.max_table_width,
            self.frozen.next_link_id,
        );

        self.output.lines.extend(tail_output.lines);
        self.output
            .line_source_map
            .extend(tail_output.line_source_map);

        let frozen_lines = self.frozen.lines_len;
        self.output
            .hyperlinks
            .extend(tail_output.hyperlinks.into_iter().map(|mut h| {
                h.line_index += frozen_lines;
                h
            }));

        let post_scan_next_id = self.attach_links(frozen_lines, tail_next_link_id);

        if let Some(cp) = checkpoint {
            self.frozen = FrozenState {
                lines_len: self.frozen.lines_len + cp.output_lines,
                source_bytes: tail_start + cp.source_bytes,
                next_link_id: post_scan_next_id,
            };
        }
        tail_start
    }

    fn tail_start(&self) -> usize {
        let start = self.frozen.source_bytes;
        let bytes = self.source.as_bytes();
        let before_newline =
            start > 0 && bytes.get(start - 1) != Some(&b'\n') && bytes.get(start) == Some(&b'\n');
        start + usize::from(before_newline)
    }

    fn attach_links(&mut self, from: usize, next_id: u32) -> u32 {
        let lines = &self.output.lines[from..];
        let (urls, next_id) = crate::url_scan::detect_plain_urls_with_offset(
            lines,
            from,
            &self.output.hyperlinks,
            next_id,
        );
        self.output.hyperlinks.extend(urls);
        let (paths, next_id) = crate::url_scan::detect_file_paths_with_offset(
            lines,
            from,
            &self.output.hyperlinks,
            next_id,
        );
        self.output.hyperlinks.extend(paths);

        let links = &mut self.output.hyperlinks;
        let first = links.partition_point(|h| h.line_index < from);
        links[first..].sort_by_key(|h| (h.line_index, h.column_range.start));
        let styled: Vec<HyperlinkTarget> = links[first..]
            .iter()
            .map(|h| HyperlinkTarget {
                line_index: h.line_index - from,
                column_range: h.column_range.clone(),
                url: String::new(),
                id: h.id,
            })
            .collect();
        crate::url_scan::apply_link_styling(&mut self.output.lines[from..], &styled);
        next_id
    }

    pub fn view(&self) -> &MarkdownRenderOutput {
        &self.output
    }

    pub fn finish(&mut self, syntect: Option<&Syntect>) -> &MarkdownRenderOutput {
        self.highlighted = syntect.is_some();

        let mut buffers = MarkdownBuffers::new();
        let (full_output, _, full_next_link_id) = render_markdown_ratatui_with_link_id(
            &self.source,
            self.style,
            self.pretty,
            &mut buffers,
            syntect,
            self.max_table_width,
            0,
        );

        self.output = full_output;

        let post_scan_next_id = crate::url_scan::attach_links(&mut self.output, full_next_link_id);

        self.frozen = FrozenState {
            lines_len: self.output.lines.len(),
            source_bytes: self.source.len(),
            next_link_id: post_scan_next_id,
        };

        &self.output
    }

    pub fn finish_tail_into_output(mut self, syntect: Option<&Syntect>) -> MarkdownRenderOutput {
        self.rerender_tail(syntect);
        self.frozen = FrozenState {
            lines_len: self.output.lines.len(),
            source_bytes: self.source.len(),
            next_link_id: self.frozen.next_link_id,
        };
        self.output
    }
}

fn starts_blank(code: &str) -> bool {
    code.lines()
        .next()
        .is_none_or(|line| line.trim().is_empty())
}

fn closes(fence: &str, line: &str) -> bool {
    let marker = &fence[..1];
    let len = fence.len() - fence.trim_start_matches(marker).len();
    let body = line.trim_start_matches(' ');
    let rest = body.trim_start_matches(marker);
    line.len() - body.len() < 4 && body.len() - rest.len() >= len && rest.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_drawn_in_pieces_looks_like_one_drawn_at_once() {
        let code = "/* one\n\n two */\nlet a = \"/usr/lib\"; // https://a.b/c\n\n\n    foo();\n";
        for fence in ["```rust\n", "```\n", "~~~~py\n"] {
            let end = &fence[..fence.len() - fence.trim_start_matches(['`', '~']).len()];
            let text = format!("Look:\n{fence}{}{end}\n\nok", code.repeat(4));
            let draw = |size: usize| {
                let mut out = Vec::new();
                let mut r = StreamingMarkdownRenderer::new(crate::gray_markdown_style(), true);
                for (at, _) in text.char_indices() {
                    if (at + 1) % size == 0 || at + 1 == text.len() {
                        let from = r.source.len();
                        r.push_and_render(&text[from..=at], Some(crate::get_syntect()));
                        out.push((at, r.view().lines.clone()));
                    }
                }
                out
            };
            let pieces = draw(1);
            for (at, lines) in draw(97) {
                assert_eq!(pieces[at].1, lines, "{fence} at {at}");
            }
        }
    }
}

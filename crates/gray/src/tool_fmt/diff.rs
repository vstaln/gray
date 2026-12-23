use super::*;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffTag {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub text: String,
    pub lo: usize,
    pub ln: usize,
    pub tag: DiffTag,
}

pub type DiffHunk = Vec<DiffLine>;

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let parts: Vec<&str> = line.split("@@").collect();
    if parts.len() < 2 {
        return None;
    }
    let middle = parts[1].trim();
    let mut old_start = 1;
    let mut new_start = 1;
    for token in middle.split_whitespace() {
        if let Some(s) = token.strip_prefix('-') {
            if let Some(num) = s.split(',').next().and_then(|n| n.parse::<usize>().ok()) {
                old_start = num;
            }
        } else if let Some(s) = token.strip_prefix('+')
            && let Some(num) = s.split(',').next().and_then(|n| n.parse::<usize>().ok())
        {
            new_start = num;
        }
    }
    Some((old_start, new_start))
}

pub fn parse_diff_hunks(diff_text: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current_hunk = Vec::new();
    let mut old_line = 1usize;
    let mut new_line = 1usize;
    let mut in_hunk = false;

    for line in diff_text.lines() {
        if line.starts_with("@@ ") {
            if !current_hunk.is_empty() {
                hunks.push(std::mem::take(&mut current_hunk));
            }
            in_hunk = true;
            if let Some((o, n)) = parse_hunk_header(line) {
                old_line = o;
                new_line = n;
            }
            continue;
        }

        if !in_hunk {
            if line.starts_with("--- ") || line.starts_with("+++ ") {
                continue;
            }

            if line.starts_with('+') || line.starts_with('-') || line.starts_with(' ') {
                in_hunk = true;
            } else {
                continue;
            }
        }

        if line.starts_with('+') && !line.starts_with("+++") {
            let text = line[1..].to_string();
            current_hunk.push(DiffLine {
                text,
                lo: old_line,
                ln: new_line,
                tag: DiffTag::Insert,
            });
            new_line += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            let text = line[1..].to_string();
            current_hunk.push(DiffLine {
                text,
                lo: old_line,
                ln: new_line,
                tag: DiffTag::Delete,
            });
            old_line += 1;
        } else if let Some(stripped) = line.strip_prefix(' ') {
            let text = stripped.to_string();
            current_hunk.push(DiffLine {
                text,
                lo: old_line,
                ln: new_line,
                tag: DiffTag::Equal,
            });
            old_line += 1;
            new_line += 1;
        }
    }

    if !current_hunk.is_empty() {
        hunks.push(current_hunk);
    }
    hunks
}

pub(crate) fn highlight_line_spans(
    line: &str,
    highlighter: &mut Option<gray_markdown::syntect::easy::HighlightLines<'_>>,
    syntect: &gray_markdown::Syntect,
    bg: Option<Color>,
) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    if let Some(hl) = highlighter.as_mut()
        && let Ok(ranges) = hl.highlight_line(&format!("{line}\n"), syntect.syntax_set)
    {
        let mut wrote = false;
        for (style, segment) in ranges {
            let mut text = segment.to_string();
            while text.ends_with('\n') || text.ends_with('\r') {
                text.pop();
            }
            if text.is_empty() {
                continue;
            }

            let mut st = gray_markdown::syntect_to_ratatui_fg(style);
            if let Some(bg_c) = bg {
                st = st.bg(bg_c);
            }
            spans.push(Span::styled(text, st));
            wrote = true;
        }
        if wrote {
            return spans;
        }
    }

    let mut st = Style::default().fg(crate::theme::theme().text_body);
    if let Some(bg_c) = bg {
        st = st.bg(bg_c);
    }
    let text = if line.is_empty() { " " } else { line };
    spans.push(Span::styled(text.to_string(), st));
    spans
}

fn gutter_spans(line: &Line<'_>) -> Option<usize> {
    let text = |i: usize| line.spans.get(i).map_or("", |s| s.content.as_ref());
    let is_number = |t: &str| {
        let t = t.trim();
        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
    };
    if text(0) != "  " {
        None
    } else if text(1).strip_suffix(" | ").is_some_and(is_number) {
        Some(2)
    } else if is_number(text(1)) && text(2) == "| " {
        Some(4)
    } else {
        None
    }
}

pub(crate) fn wrap_body_line(line: Line<'static>, max_w: usize) -> Vec<Line<'static>> {
    let Some(gutter_len) = gutter_spans(&line).filter(|_| line.width() > max_w) else {
        return crate::composer::transcript::rows::wrap_styled_line(line, max_w);
    };
    let style = line.style;
    let mut gutter = line.spans;
    let content = gutter.split_off(gutter_len);
    let gutter_w: usize = gutter.iter().map(|s| s.width()).sum();
    let content_w = max_w.saturating_sub(gutter_w).max(10);
    let indent = content
        .iter()
        .flat_map(|s| s.content.chars())
        .take_while(|c| *c == ' ')
        .count()
        .min(content_w / 2);
    let mut hang: Vec<Span<'static>> = gutter
        .iter()
        .map(|s| {
            let blank: String = s
                .content
                .chars()
                .map(|c| if c == '|' { c } else { ' ' })
                .collect();
            Span::styled(blank, s.style)
        })
        .collect();
    if indent > 0 {
        hang.push(Span::styled(" ".repeat(indent), gutter[0].style));
    }
    wrap_styled_spans(content, content_w, indent)
        .into_iter()
        .enumerate()
        .map(|(row, chunk)| {
            let lead = if row == 0 { &gutter } else { &hang };
            Line::from([lead.clone(), chunk].concat()).style(style)
        })
        .collect()
}

fn wrap_styled_spans(
    spans: Vec<Span<'static>>,
    max_w: usize,
    cont_indent_len: usize,
) -> Vec<Vec<Span<'static>>> {
    if spans.is_empty() {
        return vec![Vec::new()];
    }
    let total_width: usize = spans.iter().map(|s| s.width()).sum();
    if total_width <= max_w {
        return vec![spans];
    }

    let mut result: Vec<Vec<Span<'static>>> = Vec::new();
    let mut cur_line: Vec<Span<'static>> = Vec::new();
    let mut cur_w: usize = 0;
    let mut is_first_line = true;

    let get_avail = |is_first: bool| -> usize {
        if is_first {
            max_w
        } else {
            max_w.saturating_sub(cont_indent_len).max(10)
        }
    };

    for span in spans {
        let style = span.style;
        let text = span.content;
        let mut chars = text.chars().peekable();

        while chars.peek().is_some() {
            let is_space = chars.peek().map(|&c| c == ' ').unwrap_or(false);
            let mut word = String::new();
            if is_space {
                while let Some(&c) = chars.peek() {
                    if c == ' ' {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c != ' ' {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
            }

            let word_w = word.width();
            let avail = get_avail(is_first_line);

            if cur_w + word_w <= avail {
                cur_line.push(Span::styled(word, style));
                cur_w += word_w;
            } else if is_space && cur_line.is_empty() {
                continue;
            } else if word_w > avail.min(get_avail(false)) {
                let only_indent =
                    cur_w <= max_w / 2 && cur_line.iter().all(|s| s.content.trim().is_empty());
                if cur_w > 0 && !only_indent {
                    result.push(std::mem::take(&mut cur_line));
                    is_first_line = false;
                    cur_w = 0;
                }
                let line_cap = get_avail(is_first_line).saturating_sub(cur_w).max(1);
                let mut chunks: Vec<String> = Vec::new();
                let mut chunk = String::new();
                for c in word.chars() {
                    if !chunk.is_empty() && chunk.width() + c.width().unwrap_or(0) > line_cap {
                        chunks.push(std::mem::take(&mut chunk));
                    }
                    chunk.push(c);
                }
                chunks.push(chunk);
                for chunk_str in chunks {
                    let chunk_len = chunk_str.width();
                    if cur_w + chunk_len > get_avail(is_first_line) && cur_w > 0 {
                        result.push(std::mem::take(&mut cur_line));
                        is_first_line = false;
                        cur_w = 0;
                    }
                    cur_line.push(Span::styled(chunk_str, style));
                    cur_w += chunk_len;
                    if cur_w >= get_avail(is_first_line) {
                        result.push(std::mem::take(&mut cur_line));
                        is_first_line = false;
                        cur_w = 0;
                    }
                }
            } else {
                if !cur_line.is_empty() {
                    result.push(std::mem::take(&mut cur_line));
                    is_first_line = false;
                    cur_w = 0;
                }
                if !is_space {
                    cur_line.push(Span::styled(word, style));
                    cur_w += word_w;
                }
            }
        }
    }

    if !cur_line.is_empty() || result.is_empty() {
        result.push(cur_line);
    }
    result
}

pub fn render_diff_hunks(
    hunks: &[DiffHunk],
    path: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<Line<'static>> {
    let syntect = gray_markdown::get_syntect();
    let mut lines = Vec::new();

    let mut additions = 0usize;
    let mut deletions = 0usize;
    for hunk in hunks {
        for line in hunk {
            match line.tag {
                DiffTag::Insert => additions += 1,
                DiffTag::Delete => deletions += 1,
                DiffTag::Equal => {}
            }
        }
    }

    if let Some(p) = path {
        let p_display = shorten_path(&p.display().to_string(), cwd);
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                "Updated ",
                Style::default().fg(crate::theme::theme().text_soft),
            ),
            Span::styled(
                p_display,
                Style::default()
                    .fg(crate::theme::theme().text_bright)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    " with {additions} {} and {deletions} {}",
                    if additions == 1 {
                        "addition"
                    } else {
                        "additions"
                    },
                    if deletions == 1 {
                        "removal"
                    } else {
                        "removals"
                    },
                ),
                Style::default().fg(crate::theme::theme().text_soft),
            ),
        ]));
    }

    let mut max_num = 1usize;
    for hunk in hunks {
        for line in hunk {
            max_num = max_num.max(line.lo).max(line.ln);
        }
    }
    let gutter_width = max_num.to_string().len().max(3);

    for (i, hunk) in hunks.iter().enumerate() {
        if i > 0 && !lines.is_empty() {
            let prev_last = hunks[i - 1]
                .iter()
                .rev()
                .find(|l| l.tag != DiffTag::Delete)
                .map(|l| l.ln);
            let next_first = hunk.iter().find(|l| l.tag != DiffTag::Delete).map(|l| l.ln);

            let gap_text = if let (Some(p), Some(n)) = (prev_last, next_first) {
                if n > p + 1 {
                    let count = n - p - 1;
                    if count == 1 {
                        "… 1 unchanged line".to_string()
                    } else {
                        format!("… {count} unchanged lines")
                    }
                } else {
                    "…".to_string()
                }
            } else {
                "…".to_string()
            };

            let gutter_pad = " ".repeat(gutter_width + 5);
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::raw(gutter_pad),
                Span::styled(
                    gap_text,
                    Style::default().fg(crate::theme::theme().diff_gutter),
                ),
            ]));
        }

        if hunk.is_empty() {
            continue;
        }

        let mut old_highlighter = path.and_then(|p| syntect.highlight_lines_by_file_path(p));
        let mut new_highlighter = path.and_then(|p| syntect.highlight_lines_by_file_path(p));

        for line in hunk {
            let bg_color = match line.tag {
                DiffTag::Equal => None,
                DiffTag::Delete => Some(crate::theme::theme().diff_del_bg),
                DiffTag::Insert => Some(crate::theme::theme().diff_add_bg),
            };
            let prefix_style = if let Some(bg) = bg_color {
                Style::default().bg(bg)
            } else {
                Style::default()
            };
            let num = match line.tag {
                DiffTag::Equal => line.ln,
                DiffTag::Delete => line.lo,
                DiffTag::Insert => line.ln,
            };
            let sign = match line.tag {
                DiffTag::Equal => " ",
                DiffTag::Delete => "-",
                DiffTag::Insert => "+",
            };

            let gutter_num_style = if let Some(bg) = bg_color {
                Style::default()
                    .fg(crate::theme::theme().diff_gutter)
                    .bg(bg)
            } else {
                Style::default().fg(crate::theme::theme().diff_gutter)
            };
            let gutter_pipe_style = gutter_num_style;
            let gutter_sign_style = match line.tag {
                DiffTag::Equal => gutter_num_style,
                DiffTag::Delete => Style::default()
                    .fg(crate::theme::theme().diff_del_fg)
                    .bg(crate::theme::theme().diff_del_bg)
                    .add_modifier(Modifier::BOLD),
                DiffTag::Insert => Style::default()
                    .fg(crate::theme::theme().diff_add_fg)
                    .bg(crate::theme::theme().diff_add_bg)
                    .add_modifier(Modifier::BOLD),
            };

            let num_str = format!("{:>width$} ", num, width = gutter_width);
            let pipe_str = "| ";
            let sign_str = format!("{sign} ");

            let expanded = expand_tabs(&line.text);

            let row_spans = match line.tag {
                DiffTag::Delete => {
                    highlight_line_spans(&expanded, &mut old_highlighter, syntect, bg_color)
                }
                DiffTag::Insert => {
                    highlight_line_spans(&expanded, &mut new_highlighter, syntect, bg_color)
                }
                DiffTag::Equal => {
                    let s = highlight_line_spans(&expanded, &mut new_highlighter, syntect, None);
                    if let Some(hl) = old_highlighter.as_mut() {
                        let _ = hl.highlight_line(&format!("{expanded}\n"), syntect.syntax_set);
                    }
                    s
                }
            };

            let mut spans = vec![
                Span::styled("  ", prefix_style),
                Span::styled(num_str, gutter_num_style),
                Span::styled(pipe_str, gutter_pipe_style),
                Span::styled(sign_str, gutter_sign_style),
            ];
            spans.extend(row_spans);
            let base_line = Line::from(spans);
            lines.push(match bg_color {
                Some(bg) => base_line.style(Style::default().bg(bg)),
                None => base_line,
            });
        }
    }

    lines
}

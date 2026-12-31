use super::*;

pub(crate) fn format_tool_box_lines(
    header: Line<'static>,
    body: &[Line<'static>],
    width: usize,
) -> Vec<Line<'static>> {
    format_tool_box_lines_multi(std::slice::from_ref(&header), body, &[], width).0
}

pub(crate) fn format_tool_box_lines_multi(
    headers: &[Line<'static>],
    body: &[Line<'static>],
    links: &[HyperlinkTarget],
    width: usize,
) -> (Vec<Line<'static>>, Vec<HyperlinkTarget>) {
    let bg_color = crate::theme::theme().surface_bg;
    let bg_style = Style::default().bg(bg_color);
    let max_w = width.saturating_sub(4).max(1);

    let body_w = width.saturating_sub(2).max(1);

    let margin_row = || -> Line<'static> {
        Line::from(Span::styled(" ".repeat(width.max(1)), bg_style)).style(bg_style)
    };

    let mut box_lines: Vec<Line<'static>> = Vec::new();
    box_lines.push(margin_row());

    let wrapped_header: Vec<Line<'static>> = headers
        .iter()
        .enumerate()
        .flat_map(|(i, h)| {
            if i == 0 {
                header_rows(h.clone(), max_w)
            } else {
                wrap_styled_line(h.clone(), max_w)
            }
        })
        .collect();
    for mut l in wrapped_header {
        l.style = l.style.patch(bg_style);
        l.spans
            .insert(0, Span::styled(" ".repeat(GUTTER), bg_style));
        for span in l.spans.iter_mut() {
            span.style = span.style.bg(bg_color);
        }
        box_lines.push(l);
    }

    if body.len() > 1 {
        box_lines.push(Line::from("").style(bg_style));
    }

    let mut starts = Vec::with_capacity(body.len());
    for line in body {
        starts.push(box_lines.len());
        let mut line = line.clone();
        for span in line.spans.iter_mut() {
            if span.content.contains('\t') {
                let expanded = crate::tool_fmt::expand_tabs(&span.content);
                *span = Span::styled(expanded, span.style);
            }
        }
        let wrapped_body = crate::tool_fmt::wrap_body_line(line, body_w);
        for mut l in wrapped_body {
            let line_bg = l
                .style
                .bg
                .or_else(|| l.spans.iter().find_map(|s| s.style.bg))
                .unwrap_or(bg_color);

            l.style = l.style.bg(line_bg);
            for span in l.spans.iter_mut() {
                if span.style.bg.is_none() {
                    span.style = span.style.bg(line_bg);
                }
            }
            l.spans.insert(
                0,
                Span::styled(" ".repeat(GUTTER), Style::default().bg(line_bg)),
            );
            if line_bg != bg_color {
                let current_w: usize = l.spans.iter().map(|s| s.width()).sum();
                if current_w < width {
                    l.spans.push(Span::styled(
                        " ".repeat(width - current_w),
                        Style::default().bg(line_bg),
                    ));
                }
            }
            box_lines.push(l);
        }
    }
    box_lines.push(margin_row());
    let links = links
        .iter()
        .filter_map(|h| {
            let s = *starts.get(h.line_index)?;
            let e = starts
                .get(h.line_index + 1)
                .copied()
                .unwrap_or(box_lines.len() - 1);
            (e == s + 1).then(|| HyperlinkTarget {
                line_index: s,
                ..h.clone()
            })
        })
        .collect();
    (box_lines, links)
}

pub(crate) fn header_rows(header: Line<'static>, max_w: usize) -> Vec<Line<'static>> {
    const SEP: &str = " \u{00b7} ";
    let in_detail = header
        .spans
        .iter()
        .position(|s| s.content.starts_with(" \u{00b7} in "))
        .filter(|&i| i > 0);
    let cut = match in_detail {
        Some(i) => Some(i),
        None if header.width() <= max_w => return vec![header],
        None => header
            .spans
            .iter()
            .position(|s| s.content.starts_with(SEP))
            .filter(|&i| i > 0),
    };
    let Some(cut) = cut else {
        return wrap_styled_line(header, max_w);
    };
    let shortened = header.spans[cut - 1].content.ends_with('\u{2026}');
    if in_detail.is_none() && shortened {
        return vec![one_row_title(header, max_w)];
    }
    let mut head = header.clone();
    let mut tail_spans = head.spans.split_off(cut);

    let indent = "  ";
    let first = &tail_spans[0];
    tail_spans[0] = Span::styled(
        first.content.trim_start_matches(SEP).to_string(),
        first.style,
    );
    let mut rows = wrap_styled_line(head, max_w);

    let tail_w = max_w.saturating_sub(indent.len()).max(1);
    let tail = Line::from(tail_spans).style(header.style);
    for mut row in wrap_styled_line(tail, tail_w) {
        row.spans.insert(0, Span::raw(indent));
        rows.push(row);
    }
    rows
}

pub(crate) fn one_row_title(mut title: Line<'static>, max_w: usize) -> Line<'static> {
    if title.width() <= max_w {
        return title;
    }
    let details = title
        .spans
        .iter()
        .position(|s| s.content.starts_with(" \u{00b7} "))
        .filter(|&i| i > 0)
        .unwrap_or(title.spans.len());
    let mut tail = title.spans.split_off(details);
    let width = |spans: &[Span]| -> usize { spans.iter().map(Span::width).sum() };
    if width(&tail) > max_w / 2 {
        tail.drain(..tail.len() - 1);
    }
    let mut room = max_w.saturating_sub(width(&tail));
    let mut kept = Vec::new();
    for span in title.spans {
        let wide = span.width();
        if wide >= room {
            let text = span.content.trim_end_matches('\u{2026}');
            let short = crate::text_width::fit_chars(&format!("{text}  "), room);
            kept.push(Span::styled(short, span.style));
            break;
        }
        room -= wide;
        kept.push(span);
    }
    title.spans = kept;
    title.spans.extend(tail);
    title
}

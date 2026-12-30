#[derive(Debug, Clone, Default)]
pub struct BackgroundSnapshot {
    pub transcript: Vec<ratatui::text::Line<'static>>,
    pub history_entries: Vec<crate::composer::TranscriptEntry>,
    pub model_name: String,
    pub thinking_effort: String,
    pub prompt_text: String,
    pub used_tokens: usize,
    pub cache_hit_rate: Option<f64>,
    pub attachments: Vec<std::path::PathBuf>,
    pub hide_thinking: bool,
    #[allow(clippy::type_complexity)]
    pub transcript_cache: std::rc::Rc<
        std::cell::RefCell<
            Option<(
                usize,
                u16,
                bool,
                std::rc::Rc<Vec<ratatui::text::Line<'static>>>,
            )>,
        >,
    >,
    pub backdrop_cache: std::rc::Rc<
        std::cell::RefCell<
            Option<(
                ratatui::layout::Rect,
                crate::theme::UiTheme,
                ratatui::buffer::Buffer,
            )>,
        >,
    >,
}

impl BackgroundSnapshot {
    pub fn default_initial() -> Self {
        let (cols, _) = crossterm::terminal::size().unwrap_or((80, 24));
        let welcome_lines = crate::composer::build_welcome_lines(cols as usize);

        Self {
            transcript: welcome_lines,
            history_entries: vec![crate::composer::TranscriptEntry::Welcome],
            model_name: String::new(),
            thinking_effort: "high".to_string(),
            prompt_text: String::new(),
            used_tokens: 0,
            cache_hit_rate: None,
            attachments: Vec::new(),
            hide_thinking: false,
            transcript_cache: Default::default(),
            backdrop_cache: Default::default(),
        }
    }

    pub fn rebuild_transcript(&self, w: usize) -> std::rc::Rc<Vec<ratatui::text::Line<'static>>> {
        static IS_TTY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let rows = if *IS_TTY.get_or_init(|| std::io::IsTerminal::is_terminal(&std::io::stdout())) {
            crossterm::terminal::size().map(|(_, r)| r).unwrap_or(24)
        } else {
            24
        };
        if let Some((cw, cr, ch, cached)) = &*self.transcript_cache.borrow()
            && *cw == w
            && *cr == rows
            && *ch == self.hide_thinking
        {
            return cached.clone();
        }
        let lines = if self.history_entries.is_empty() {
            self.transcript.clone()
        } else {
            crate::composer::transcript::layout_history_tail(
                &self.history_entries,
                w,
                rows,
                usize::from(rows),
                self.hide_thinking,
            )
        };
        let rc = std::rc::Rc::new(lines);
        *self.transcript_cache.borrow_mut() = Some((w, rows, self.hide_thinking, rc.clone()));
        rc
    }
}

pub fn dim_color(c: ratatui::style::Color) -> ratatui::style::Color {
    use ratatui::style::Color;
    match c {
        Color::Rgb(r, g, b) => {
            let k = 0.38f32;
            let r2 = ((r as f32) * k).round() as u8;
            let g2 = ((g as f32) * k).round() as u8;
            let b2 = ((b as f32) * k).round() as u8;
            Color::Rgb(r2, g2, b2)
        }

        Color::White => Color::Rgb(85, 85, 85),
        Color::Gray => Color::Rgb(60, 60, 60),
        Color::DarkGray => crate::theme::theme().text_faint,
        Color::Black => Color::Rgb(8, 8, 8),
        Color::Green => Color::Rgb(30, 90, 50),
        Color::Yellow => Color::Rgb(95, 80, 30),
        Color::Blue => Color::Rgb(35, 50, 90),
        Color::Magenta => Color::Rgb(70, 35, 70),
        Color::Cyan => Color::Rgb(35, 70, 70),
        Color::Red => Color::Rgb(90, 35, 35),
        Color::Reset => crate::theme::theme().text_faint,
        other => other,
    }
}

pub(crate) fn backdrop_bg() -> ratatui::style::Color {
    let w = crate::theme::theme().window_bg;
    if w == ratatui::style::Color::Reset {
        w
    } else {
        dim_color(w)
    }
}

pub fn dim_style(style: ratatui::style::Style) -> ratatui::style::Style {
    use ratatui::style::{Modifier, Style};
    let mut s = Style::default().add_modifier(Modifier::DIM);
    if let Some(fg) = style.fg {
        s = s.fg(dim_color(fg));
    } else {
        s = s.fg(crate::theme::theme().text_faint);
    }
    if let Some(bg) = style.bg {
        s = s.bg(dim_color(bg));
    }
    s
}

pub fn dim_line(line: &ratatui::text::Line<'_>) -> ratatui::text::Line<'static> {
    use ratatui::text::{Line, Span};
    let spans: Vec<Span<'static>> = line
        .spans
        .iter()
        .map(|span| Span::styled(span.content.to_string(), dim_style(span.style)))
        .collect();
    let mut new_line = Line::from(spans);
    let mut st = dim_style(line.style);
    if st.bg.is_none() {
        st = st.bg(backdrop_bg());
    }
    new_line.style = st;
    new_line
}

fn pad_backdrop_line(
    mut line: ratatui::text::Line<'static>,
    w: usize,
) -> ratatui::text::Line<'static> {
    use ratatui::style::Style;
    use ratatui::text::Span;
    let bg = line.style.bg.unwrap_or(backdrop_bg());
    let used = line.width();
    if used < w {
        line.spans
            .push(Span::styled(" ".repeat(w - used), Style::default().bg(bg)));
    }
    line.style = line.style.bg(bg);
    line
}

pub fn render_dimmed_background(frame: &mut ratatui::Frame, bg: &BackgroundSnapshot) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let theme = crate::theme::theme();
    let mut cache = bg.backdrop_cache.borrow_mut();
    if !matches!(&*cache, Some((a, t, _)) if *a == area && *t == theme) {
        let mut buf = ratatui::buffer::Buffer::empty(area);
        paint_dimmed_background(&mut buf, area, bg);
        *cache = Some((area, theme, buf));
    }
    if let Some((_, _, painted)) = &*cache {
        let target = frame.buffer_mut();
        if target.area == painted.area {
            target.content.clone_from_slice(&painted.content);
        } else {
            target.merge(painted);
        }
    }
}

pub(crate) fn centered_modal(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    w: u16,
    h: u16,
    bg: ratatui::style::Color,
) -> ratatui::layout::Rect {
    use ratatui::widgets::{Block, Clear};

    let rect = ratatui::layout::Rect::new(
        area.width.saturating_sub(w) / 2,
        area.height.saturating_sub(h) / 3,
        w,
        h,
    );
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Block::default().style(ratatui::style::Style::default().bg(bg)),
        rect,
    );
    rect
}

fn paint_dimmed_background(
    buf: &mut ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
    bg: &BackgroundSnapshot,
) {
    use ratatui::layout::Rect;
    use ratatui::style::Style;
    use ratatui::widgets::{Block, Clear, Paragraph, Widget};

    let w = area.width as usize;
    let h = area.height as usize;
    if w == 0 || h == 0 {
        return;
    }

    Clear.render(area, buf);
    Block::default()
        .style(Style::default().bg(backdrop_bg()))
        .render(area, buf);

    let transcript = bg.rebuild_transcript(w);
    let tail: &[ratatui::text::Line<'static>] = if transcript.len() <= h {
        &transcript
    } else {
        &transcript[transcript.len() - h..]
    };
    let top = h - tail.len();
    for (i, line) in tail.iter().enumerate() {
        let y = area.y + (top + i) as u16;
        if y >= area.y + area.height {
            break;
        }
        Paragraph::new(pad_backdrop_line(dim_line(line), w))
            .render(Rect::new(area.x, y, area.width, 1), buf);
    }
}

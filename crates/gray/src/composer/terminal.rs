use std::io::{self, Write};

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Rect, Size};
use ratatui::widgets::Widget;

pub struct Frame<'a> {
    pub(crate) cursor_position: Option<Position>,
    pub(crate) viewport_area: Rect,
    pub(crate) buffer: &'a mut Buffer,
}

impl Frame<'_> {
    pub const fn area(&self) -> Rect {
        self.viewport_area
    }

    pub fn render_widget<W: Widget>(&mut self, widget: W, area: Rect) {
        widget.render(area, self.buffer);
    }

    pub fn set_cursor_position<P: Into<Position>>(&mut self, position: P) {
        self.cursor_position = Some(position.into());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scrollback {
    Regions,

    FullScreen,
}

impl Scrollback {
    pub(crate) fn detect() -> Self {
        if std::env::var_os("WT_SESSION").is_some() {
            Self::FullScreen
        } else {
            Self::Regions
        }
    }
}

pub struct CustomTerminal<B>
where
    B: Backend + Write,
{
    backend: B,
    buffers: [Buffer; 2],
    current: usize,
    pub hidden_cursor: bool,
    pub viewport_area: Rect,
    pub last_known_screen_size: Size,
    scrollback: Scrollback,
    below_bg: Option<ratatui::style::Color>,
    area_dirty: bool,
}

impl<B> Drop for CustomTerminal<B>
where
    B: Backend + Write,
{
    fn drop(&mut self) {
        if self.hidden_cursor {
            let _ = self.backend.show_cursor();
        }
        let _ = Backend::flush(&mut self.backend);
    }
}

impl<B> CustomTerminal<B>
where
    B: Backend + Write,
{
    pub fn with_options(mut backend: B) -> io::Result<Self> {
        let screen_size = backend.size()?;
        let cursor_pos = backend
            .get_cursor_position()
            .unwrap_or(Position { x: 0, y: 0 });
        Ok(Self::at_row(
            backend,
            screen_size,
            cursor_pos.y,
            Scrollback::detect(),
        ))
    }

    pub(crate) fn at_row(backend: B, screen_size: Size, y: u16, scrollback: Scrollback) -> Self {
        let y = y.min(screen_size.height.saturating_sub(1));
        let viewport_area = Rect::new(0, y, screen_size.width, 0);
        let mut term = Self {
            backend,
            buffers: [Buffer::empty(Rect::ZERO), Buffer::empty(Rect::ZERO)],
            current: 0,
            hidden_cursor: false,
            viewport_area,
            last_known_screen_size: screen_size,
            scrollback,
            below_bg: None,
            area_dirty: false,
        };
        term.set_viewport_area(viewport_area);
        term
    }

    pub fn set_viewport_area(&mut self, area: Rect) {
        if area != self.viewport_area {
            self.area_dirty = true;
        }
        self.buffers[self.current].resize(area);
        self.buffers[1 - self.current].resize(area);
        self.viewport_area = area;
    }

    pub fn set_viewport_height(&mut self, height: u16, screen_size: Size) -> io::Result<()> {
        let screen_shrank = screen_size.height < self.last_known_screen_size.height;
        self.last_known_screen_size = screen_size;
        let old = self.viewport_area;
        let mut area = old;
        area.height = height.min(screen_size.height);
        area.width = screen_size.width;
        let bottom = screen_size.height.saturating_sub(area.height);
        area.y = old.y.min(bottom);
        let rise = old.y.saturating_sub(area.y);
        if rise > 0 && !screen_shrank {
            self.scroll_history_up(old.y, rise)?;
        }

        if area != self.viewport_area {
            let from = if self.viewport_area.is_empty() {
                area.y
            } else {
                area.y.min(self.viewport_area.y)
            };
            self.set_viewport_area(area);
            self.clear_after_position(Position::new(0, from))?;
        }
        Ok(())
    }

    pub fn clear_after_position(&mut self, position: Position) -> io::Result<()> {
        if position.y < self.last_known_screen_size.height {
            self.backend.set_cursor_position(position)?;
            let bg = crate::theme::theme().window_bg;
            write!(self.backend, "{}", crate::tui::sgr_bg(bg))?;
            self.backend.clear_region(ClearType::AfterCursor)?;
            write!(self.backend, "\x1b[0m")?;
        }

        self.buffers[1 - self.current].reset();
        Ok(())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        if self.viewport_area.is_empty() {
            return Ok(());
        }
        self.clear_after_position(self.viewport_area.as_position())
    }

    pub(crate) fn clear_scrollback_and_screen(&mut self, screen_size: Size) -> io::Result<()> {
        write!(self.backend, "\x1b[r\x1b[0m\x1b[H\x1b[2J\x1b[3J\x1b[H")?;
        crate::composer::kitty::reset_transmitted();
        Backend::flush(&mut self.backend)?;
        self.last_known_screen_size = screen_size;
        self.set_viewport_area(Rect::new(0, 0, screen_size.width, 0));
        self.buffers[1 - self.current].reset();
        Ok(())
    }

    pub fn hide_cursor(&mut self) -> io::Result<()> {
        self.backend.hide_cursor()?;
        self.hidden_cursor = true;
        Ok(())
    }

    pub fn show_cursor(&mut self) -> io::Result<()> {
        self.backend.show_cursor()?;
        self.hidden_cursor = false;
        Ok(())
    }

    pub fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        self.backend.set_cursor_position(position)?;
        Ok(())
    }

    pub fn swap_buffers(&mut self) {
        self.buffers[1 - self.current].reset();
        self.current = 1 - self.current;
    }

    pub fn flush(&mut self) -> io::Result<()> {
        let updates = {
            let previous_buffer = &self.buffers[1 - self.current];
            let current_buffer = &self.buffers[self.current];
            previous_buffer.diff(current_buffer)
        };
        if crate::tui::unicode_safe() {
            return self.backend.draw(updates.into_iter());
        }
        let owned: Vec<(u16, u16, Cell)> = updates
            .into_iter()
            .map(|(x, y, cell)| (x, y, ascii_cell(cell)))
            .collect();
        self.backend.draw(owned.iter().map(|(x, y, c)| (*x, *y, c)))
    }

    pub fn get_frame(&mut self) -> Frame<'_> {
        Frame {
            cursor_position: None,
            viewport_area: self.viewport_area,
            buffer: &mut self.buffers[self.current],
        }
    }

    pub fn draw<F>(&mut self, render_callback: F) -> io::Result<()>
    where
        F: FnOnce(&mut Frame),
    {
        if self.viewport_area.is_empty() {
            return Ok(());
        }
        let bg = crate::theme::theme().window_bg;
        if self.below_bg != Some(bg) {
            self.below_bg = Some(bg);
            let below = self.viewport_area.bottom();
            if below < self.last_known_screen_size.height {
                self.backend.set_cursor_position(Position::new(0, below))?;
                write!(self.backend, "{}", crate::tui::sgr_bg(bg))?;
                self.backend.clear_region(ClearType::AfterCursor)?;
                write!(self.backend, "\x1b[0m")?;
            }
        }
        if self.area_dirty {
            self.area_dirty = false;
            self.clear_after_position(Position::new(0, self.viewport_area.top()))?;
        }
        let mut frame = self.get_frame();
        render_callback(&mut frame);
        crate::composer::kitty::flush_transmits();

        let cursor_position = frame.cursor_position;

        self.flush()?;

        match cursor_position {
            None => self.hide_cursor()?,
            Some(position) => {
                self.set_cursor_position(position)?;
                self.show_cursor()?;
            }
        }

        self.swap_buffers();
        Backend::flush(&mut self.backend)?;
        Ok(())
    }

    pub fn insert_before<F>(&mut self, height: u16, draw_fn: F) -> io::Result<()>
    where
        F: FnOnce(&mut Buffer),
    {
        let width = self.viewport_area.width.max(1);
        if height == 0 || self.last_known_screen_size.height == 0 {
            return Ok(());
        }
        let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
        draw_fn(&mut buffer);
        crate::composer::kitty::flush_transmits();
        let all_rows: Vec<&[Cell]> = buffer.content.chunks(width as usize).collect();
        let mut rows = all_rows.as_slice();

        if self.scrollback == Scrollback::Regions {
            let screen_h = self.last_known_screen_size.height;
            let mut area = self.viewport_area;
            if area.bottom() < screen_h {
                let shift = rows.len().min(usize::from(screen_h - area.bottom()));
                if !area.is_empty() {
                    write!(self.backend, "\x1b[{};{}r", area.top() + 1, screen_h)?;
                    self.backend
                        .set_cursor_position(Position::new(0, area.top()))?;
                    for _ in 0..shift {
                        write!(self.backend, "\x1bM")?;
                    }
                    write!(self.backend, "\x1b[r")?;
                }
                self.draw_rows(area.top(), &rows[..shift])?;
                rows = &rows[shift..];
                area.y += shift as u16;
                self.set_viewport_area(area);
            }
            let top = area.top();
            if !rows.is_empty() && top > 1 {
                for chunk in rows.chunks(usize::from(top)) {
                    let n = chunk.len() as u16;
                    self.scroll_region_up(top, n)?;
                    self.draw_rows(top - n, chunk)?;
                }
                rows = &[];
            }
        }
        if !rows.is_empty() {
            self.insert_full_screen(rows)?;
        }
        Backend::flush(&mut self.backend)?;
        crate::composer::kitty::flush_transmits();
        Ok(())
    }

    fn insert_full_screen(&mut self, mut rows: &[&[Cell]]) -> io::Result<()> {
        let screen_h = self.last_known_screen_size.height;
        let mut area = self.viewport_area;
        self.clear_after_position(Position::new(0, area.top()))?;
        let mut y = area.top();
        while !rows.is_empty() {
            if y >= screen_h {
                let k = (rows.len() as u16).min(screen_h);
                self.scroll_screen_up(k)?;
                y = screen_h - k;
            }
            let k = rows.len().min(usize::from(screen_h - y));
            self.draw_rows(y, &rows[..k])?;
            y += k as u16;
            rows = &rows[k..];
        }
        let overflow = (y + area.height).saturating_sub(screen_h);
        self.scroll_screen_up(overflow)?;
        area.y = y - overflow;
        self.set_viewport_area(area);
        Ok(())
    }

    fn scroll_history_up(&mut self, top: u16, n: u16) -> io::Result<()> {
        if n == 0 || top == 0 {
            return Ok(());
        }
        if self.scrollback == Scrollback::Regions && top > 1 {
            return self.scroll_region_up(top, n);
        }

        self.clear_after_position(Position::new(0, top))?;
        self.scroll_screen_up(n)
    }

    fn scroll_region_up(&mut self, top: u16, n: u16) -> io::Result<()> {
        write!(self.backend, "\x1b[1;{top}r")?;
        self.backend
            .set_cursor_position(Position::new(0, top - 1))?;
        for _ in 0..n {
            write!(self.backend, "\r\n")?;
        }
        write!(self.backend, "\x1b[r")?;
        Ok(())
    }

    fn scroll_screen_up(&mut self, n: u16) -> io::Result<()> {
        if n == 0 {
            return Ok(());
        }
        let last_row = self.last_known_screen_size.height.saturating_sub(1);
        self.backend
            .set_cursor_position(Position::new(0, last_row))?;
        for _ in 0..n {
            write!(self.backend, "\r\n")?;
        }
        Ok(())
    }

    fn draw_rows(&mut self, y: u16, rows: &[&[Cell]]) -> io::Result<()> {
        let safe = crate::tui::unicode_safe();
        let mut cells = Vec::new();
        let mut owned: Vec<(u16, u16, Cell)> = Vec::new();
        for (dy, row) in rows.iter().enumerate() {
            let mut covered = 0usize;
            for (x, cell) in row.iter().enumerate() {
                if covered > 0 {
                    covered -= 1;
                    continue;
                }
                if safe {
                    covered = glyph_width(cell.symbol()).saturating_sub(1);
                    cells.push((x as u16, y + dy as u16, cell));
                } else {
                    let cell = ascii_cell(cell);
                    covered = glyph_width(cell.symbol()).saturating_sub(1);
                    owned.push((x as u16, y + dy as u16, cell));
                }
            }
        }
        if safe {
            self.backend.draw(cells.into_iter())
        } else {
            self.backend.draw(owned.iter().map(|(x, y, c)| (*x, *y, c)))
        }
    }
}

fn ascii_cell(cell: &Cell) -> Cell {
    let mut cell = cell.clone();
    if let Some(symbol) = crate::tui::ascii_symbol(cell.symbol()) {
        cell.set_symbol(&symbol);
    }
    cell
}

fn glyph_width(symbol: &str) -> usize {
    let glyph = symbol
        .strip_prefix("\x1b]8;")
        .and_then(|rest| rest.split_once('\x07'))
        .map(|(_, rest)| rest.split('\x1b').next().unwrap_or(rest))
        .unwrap_or(symbol);
    crate::text_width::display_width(glyph)
}

pub(crate) struct LeveledBackend<B> {
    inner: B,
}

impl<B> LeveledBackend<B> {
    pub(crate) fn new(inner: B) -> Self {
        Self { inner }
    }
}

impl<B: Write> Write for LeveledBackend<B> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Write::flush(&mut self.inner)
    }
}

impl<B: Backend> Backend for LeveledBackend<B> {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        if gray_markdown::detect_color_level() == gray_markdown::ColorLevel::TrueColor {
            return self.inner.draw(content);
        }
        let owned: Vec<(u16, u16, Cell)> = content
            .map(|(x, y, cell)| (x, y, leveled_cell(cell)))
            .collect();
        self.inner.draw(owned.iter().map(|(x, y, c)| (*x, *y, c)))
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.inner)
    }
}

fn leveled_cell(cell: &Cell) -> Cell {
    let fg = gray_markdown::adapt_ratatui_color(cell.fg);
    let bg = gray_markdown::adapt_ratatui_color(cell.bg);
    let underline = gray_markdown::adapt_ratatui_color(cell.underline_color);
    let mut out = cell.clone();
    out.set_fg(fg);
    out.set_bg(bg);
    out.underline_color = underline;
    out
}

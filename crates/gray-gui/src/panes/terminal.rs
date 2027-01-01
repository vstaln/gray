use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event as Told, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point as Spot, Side as Half};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{
    ClearMode, Color, CursorShape, Handler, NamedColor, Processor, Rgb,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::app::{Act, Conv, Gray, Run, TIGHT};
use crate::art::icons::GIcon;
use crate::look::theme::{ink, px, scale};
use crate::system::remote;

const PAD: f32 = 12.;
const DARK: [u32; 16] = [
    0x3b3f46, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xc8ccd4, 0x6b7280,
    0xff8a92, 0xb5e890, 0xffd68a, 0x82c7ff, 0xe09cf5, 0x7fd9e4, 0xffffff,
];
const LIGHT: [u32; 16] = [
    0x24292f, 0xc0262d, 0x1a7f37, 0x8a5a00, 0x0550ae, 0x8250df, 0x1b7c83, 0x6e7781, 0x57606a,
    0xa40e26, 0x116329, 0x633c01, 0x0a69da, 0xa475f9, 0x3192aa, 0x424a53,
];

pub struct TermEdge;

pub enum Said {
    Ended,
    Exited(bool),
    Quote(String),
}

#[derive(Clone)]
struct Reply {
    input: Sender<Vec<u8>>,
    shades: Arc<Mutex<[Rgb; 2]>>,
}

impl EventListener for Reply {
    fn send_event(&self, event: Told) {
        let text = match event {
            Told::PtyWrite(text) => text,
            Told::ColorRequest(index, format) => {
                let Ok(shades) = self.shades.lock() else {
                    return;
                };
                match index {
                    i if i == NamedColor::Background as usize => format(shades[1]),
                    i if i == NamedColor::Foreground as usize => format(shades[0]),
                    _ => return,
                }
            }
            _ => return,
        };
        let _ = self.input.send(text.into_bytes());
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<Size> for PtySize {
    fn from(size: Size) -> Self {
        PtySize {
            rows: size.lines as u16,
            cols: size.columns as u16,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

struct Shell {
    master: Box<dyn MasterPty + Send>,
    input: Sender<Vec<u8>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

fn url_in(text: &str) -> Option<String> {
    let at = text.rfind("https://").or_else(|| text.rfind("http://"))?;
    let rest = &text[at..];
    let end = rest
        .char_indices()
        .find(|(_, c)| c.is_whitespace() || c.is_control() || "\"'<>()[]`".contains(*c))
        .map(|(at, _)| at)
        .unwrap_or(rest.len());
    let url = rest[..end].trim_end_matches(['.', ',', ';', ':']);
    (!url.is_empty()).then(|| url.to_string())
}

pub struct Terminal {
    cwd: PathBuf,
    pub focus: FocusHandle,
    term: Arc<FairMutex<Term<Reply>>>,
    shell: Option<Shell>,
    shades: Arc<Mutex<[Rgb; 2]>>,
    size: Size,
    area: Bounds<Pixels>,
    cell: gpui_kit::Size<Pixels>,
    dragging: bool,
    rest: f32,
    first: Option<String>,
    run: Option<Vec<String>>,
    seen: Arc<Mutex<String>>,
    _heard: Option<Task<()>>,
}

impl EventEmitter<Said> for Terminal {}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(mut shell) = self.shell.take() {
            std::thread::spawn(move || {
                drop(shell.master);
                let _ = shell.killer.kill();
            });
        }
    }
}

struct Cells {
    backs: Vec<(Bounds<Pixels>, Hsla)>,
    texts: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<PaintQuad>,
}

struct Batch {
    at: Point<Pixels>,
    next: usize,
    text: String,
    ink: Hsla,
    flags: Flags,
}

impl Terminal {
    pub fn new(cwd: PathBuf, cx: &mut Context<Self>) -> Self {
        let (input, _) = channel();
        let shades = Arc::new(Mutex::new([Rgb::default(); 2]));
        let size = Size {
            columns: 80,
            lines: 24,
        };
        let reply = Reply {
            input,
            shades: shades.clone(),
        };
        Self {
            cwd,
            focus: cx.focus_handle(),
            term: Arc::new(FairMutex::new(Term::new(Config::default(), &size, reply))),
            shell: None,
            shades,
            size,
            area: Bounds::default(),
            cell: gpui_kit::Size::default(),
            dragging: false,
            rest: 0.,
            first: None,
            run: None,
            seen: Arc::new(Mutex::new(String::new())),
            _heard: None,
        }
    }

    pub fn running(cwd: PathBuf, run: Vec<String>, cx: &mut Context<Self>) -> Result<Self, String> {
        let mut made = Self::new(cwd, cx);
        made.size = Size {
            columns: 1000,
            lines: 40,
        };
        if remote::shell(&made.cwd).is_some() {
            let words = run.iter().map(|w| remote::quote(w)).collect::<Vec<_>>();
            made.first = Some(format!("exec {}\r", words.join(" ")));
        } else {
            made.run = Some(run);
        }
        made.start(cx).map_err(|e| e.to_string())?;
        Ok(made)
    }

    pub fn text(&self) -> String {
        let term = self.term.lock();
        let start = Spot::new(term.topmost_line(), Column(0));
        let end = Spot::new(term.bottommost_line(), term.last_column());
        term.bounds_to_string(start, end)
    }

    pub fn link(&self) -> Option<String> {
        let text = self.seen.lock().ok()?;
        url_in(&text)
    }

    fn start(&mut self, cx: &mut Context<Self>) -> Result<(), Box<dyn std::error::Error>> {
        let pair = native_pty_system().openpty(self.size.into())?;
        let mut command = match remote::shell(&self.cwd) {
            Some(args) => {
                let mut ssh = CommandBuilder::new("ssh");
                ssh.args(args);
                ssh.cwd(crate::app::home());
                ssh
            }
            None => {
                let mut shell = match self.run.as_deref() {
                    Some([program, args @ ..]) => {
                        let mut run = CommandBuilder::new(program);
                        run.args(args);
                        run
                    }
                    _ => CommandBuilder::new_default_prog(),
                };
                shell.cwd(&self.cwd);
                if let Some(path) = crate::models::signin::path_with_tools() {
                    shell.env("PATH", path);
                }
                shell
            }
        };
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let (input, typed) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in typed {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        let reply = Reply {
            input: input.clone(),
            shades: self.shades.clone(),
        };
        self.term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &self.size,
            reply,
        )));
        let term = self.term.clone();
        let (wake, woken) = async_channel::bounded(1);
        let mut first = self.first.take();
        let typing = input.clone();
        let seen = self.seen.clone();
        std::thread::spawn(move || {
            let mut parser: Processor = Processor::new();
            let mut bytes = [0; 16 * 1024];
            while let Ok(count) = reader.read(&mut bytes) {
                if count == 0 {
                    break;
                }
                if let Ok(mut text) = seen.lock() {
                    text.push_str(&String::from_utf8_lossy(&bytes[..count]));
                    if text.len() > 65_536 {
                        let cut = text.len() - 65_536;
                        let cut = text
                            .char_indices()
                            .map(|(at, _)| at)
                            .find(|&at| at >= cut)
                            .unwrap_or(text.len());
                        text.drain(..cut);
                    }
                }
                parser.advance(&mut *term.lock(), &bytes[..count]);
                if let Some(first) = first.take() {
                    let _ = typing.send(first.into_bytes());
                }
                let _ = wake.try_send(());
            }
        });
        let (gone, exit) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let well = child.wait().is_ok_and(|status| status.success());
            let _ = gone.try_send(well);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(well) = exit.recv().await {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let _ = this.update(cx, |_, cx| cx.emit(Said::Exited(well)));
            }
        })
        .detach();
        self._heard = Some(cx.spawn(async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |_, cx| cx.emit(Said::Ended));
        }));
        self.shell = Some(Shell {
            master: pair.master,
            input,
            killer,
        });
        Ok(())
    }

    fn fit(&mut self, area: Bounds<Pixels>, cell: gpui_kit::Size<Pixels>, cx: &mut Context<Self>) {
        self.area = area;
        self.cell = cell;
        let size = Size {
            columns: ((area.size.width / cell.width) as usize).max(2),
            lines: ((area.size.height / cell.height) as usize).max(1),
        };
        if self._heard.is_none() {
            self.size = size;
            if let Err(e) = self.start(cx) {
                self._heard = Some(Task::ready(()));
                let said = format!("The shell could not start: {e}");
                Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
                    .advance(&mut *self.term.lock(), said.as_bytes());
            }
        } else if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            if let Some(shell) = &self.shell {
                let _ = shell.master.resize(size.into());
            }
        }
    }

    pub fn type_in(&mut self, text: String) {
        match &self.shell {
            Some(_) => self.send(text),
            None => self.first = Some(text),
        }
    }

    fn send(&self, bytes: impl Into<Vec<u8>>) {
        if let Some(shell) = &self.shell {
            let _ = shell.input.send(bytes.into());
        }
    }

    fn enter(&self, bytes: impl Into<Vec<u8>>, cx: &mut Context<Self>) {
        {
            let mut term = self.term.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        self.send(bytes);
        cx.notify();
    }

    fn selected(&self) -> Option<String> {
        let text = self.term.lock().selection_to_string()?;
        (!text.trim().is_empty()).then_some(text)
    }

    fn spot(&self, at: Point<Pixels>, term: &Term<Reply>) -> (Spot, Half) {
        let x = ((at.x - self.area.left()) / self.cell.width).max(0.);
        let y = ((at.y - self.area.top()) / self.cell.height).max(0.);
        let column = (x as usize).min(self.size.columns - 1);
        let line = (y as usize).min(self.size.lines - 1);
        let half = if x - column as f32 > 0.5 {
            Half::Right
        } else {
            Half::Left
        };
        let spot = Spot::new(line, Column(column));
        (viewport_to_point(term.grid().display_offset(), spot), half)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let kind = match event.click_count {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let mut term = self.term.lock();
        let (spot, half) = self.spot(event.position, &term);
        match &mut term.selection {
            Some(selection) if event.modifiers.shift => selection.update(spot, half),
            selection => *selection = Some(Selection::new(kind, spot, half)),
        }
        drop(term);
        self.dragging = true;
        cx.notify();
    }

    fn drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        if at.y < self.area.top() {
            term.scroll_display(Scroll::Delta(1));
        } else if at.y > self.area.bottom() {
            term.scroll_display(Scroll::Delta(-1));
        }
        let (spot, half) = self.spot(at, &term);
        if let Some(selection) = &mut term.selection {
            selection.update(spot, half);
        }
        drop(term);
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        self.rest += event.delta.pixel_delta(self.cell.height).y / self.cell.height;
        let lines = self.rest.trunc() as i32;
        self.rest -= lines as f32;
        if lines == 0 {
            return;
        }
        let mut term = self.term.lock();
        let mode = *term.mode();
        let times = lines.unsigned_abs() as usize;
        let sent = if mode.contains(TermMode::SGR_MOUSE) && mode.intersects(TermMode::MOUSE_MODE) {
            let (spot, _) = self.spot(event.position, &term);
            let button = if lines > 0 { 64 } else { 65 };
            format!("\x1b[<{button};{};{}M", spot.column.0 + 1, spot.line.0 + 1)
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            arrow(if lines > 0 { 'A' } else { 'B' }, mode)
        } else {
            term.scroll_display(Scroll::Delta(lines));
            String::new()
        };
        drop(term);
        self.send(sent.repeat(times));
        cx.notify();
    }

    fn paste(&self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.enter(
            if bracketed {
                format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
            } else {
                text
            },
            cx,
        );
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        {
            let mut term = self.term.lock();
            if !term.mode().contains(TermMode::ALT_SCREEN) {
                let above = term.grid().cursor.point.line.0.max(0) as usize;
                if above > 0 {
                    term.scroll_up(above);
                    term.move_up(above);
                }
                term.clear_screen(ClearMode::Saved);
            }
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let pressed = &event.keystroke;
        let held = pressed.modifiers;
        let own = if cfg!(target_os = "macos") {
            held.platform && !held.control
        } else {
            held.control && held.shift
        };
        let scroll = match pressed.key.as_str() {
            "c" if own => {
                if let Some(text) = self.selected() {
                    crate::chat::flash::copy(text, cx);
                }
                return cx.stop_propagation();
            }
            "v" if own => {
                self.paste(cx);
                return cx.stop_propagation();
            }
            "k" if own => {
                self.clear(cx);
                return cx.stop_propagation();
            }
            "insert" if held.shift => {
                self.paste(cx);
                return cx.stop_propagation();
            }
            "pageup" if held.shift => Some(Scroll::PageUp),
            "pagedown" if held.shift => Some(Scroll::PageDown),
            "home" if held.shift => Some(Scroll::Top),
            "end" if held.shift => Some(Scroll::Bottom),
            _ => None,
        };
        let mode = *self.term.lock().mode();
        if let Some(scroll) = scroll
            && !mode.contains(TermMode::ALT_SCREEN)
        {
            self.term.lock().scroll_display(scroll);
            cx.notify();
            return cx.stop_propagation();
        }
        if let Some(bytes) = encode(pressed, mode) {
            self.enter(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn cells(&self, area: Bounds<Pixels>, window: &mut Window, cx: &App) -> Cells {
        let ink = ink(cx);
        let dark = cx.theme().is_dark();
        let marked = cx.theme().selection;
        let size = ink.mono_size;
        let base = font(ink.mono.clone());
        let mut out = Cells {
            backs: Vec::new(),
            texts: Vec::new(),
            cursor: None,
        };
        let term = self.term.lock();
        let content = term.renderable_content();
        let place = |line: i32, column: usize| {
            point(
                area.left() + self.cell.width * column as f32,
                area.top() + self.cell.height * line as f32,
            )
        };
        let shade = |color: Color, dim: bool| {
            let found = match color {
                Color::Spec(rgb) => Some(rgb),
                Color::Named(name) => content.colors[name],
                Color::Indexed(i) => content.colors[i as usize],
            };
            let index = match color {
                Color::Named(name) => name as usize,
                Color::Indexed(i) => i as usize,
                Color::Spec(_) => 0,
            };
            let color: Hsla = match found {
                Some(c) => hex(c),
                None if index < 16 => rgb(if dark { DARK } else { LIGHT }[index]).into(),
                None if index < 256 => hex(indexed(index as u8)),
                None if index == NamedColor::Background as usize => ink.page,
                None if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                    .contains(&index) =>
                {
                    let index = index - NamedColor::DimBlack as usize;
                    rgb(if dark { DARK } else { LIGHT }[index]).into()
                }
                None => ink.text,
            };
            if dim { color.opacity(0.65) } else { color }
        };
        let mut batch: Option<Batch> = None;
        let mut flush = |batch: &mut Option<Batch>| {
            let Some(batch) = batch.take() else { return };
            let mut font = base.clone();
            if batch.flags.contains(Flags::BOLD) {
                font.weight = FontWeight::BOLD;
            }
            if batch.flags.contains(Flags::ITALIC) {
                font.style = FontStyle::Italic;
            }
            let run =
                TextRun {
                    len: batch.text.len(),
                    font,
                    color: batch.ink,
                    background_color: None,
                    underline: batch.flags.intersects(Flags::ALL_UNDERLINES).then(|| {
                        UnderlineStyle {
                            thickness: gpui_kit::px(1.),
                            color: Some(batch.ink),
                            wavy: batch.flags.contains(Flags::UNDERCURL),
                        }
                    }),
                    strikethrough: batch.flags.contains(Flags::STRIKEOUT).then(|| {
                        StrikethroughStyle {
                            thickness: gpui_kit::px(1.),
                            color: Some(batch.ink),
                        }
                    }),
                };
            let line = window.text_system().shape_line(
                batch.text.into(),
                size,
                &[run],
                Some(self.cell.width),
            );
            out.texts.push((batch.at, line));
        };
        let style =
            Flags::BOLD | Flags::ITALIC | Flags::DIM | Flags::STRIKEOUT | Flags::ALL_UNDERLINES;
        let focused = self.focus.is_focused(window);
        let cursor = content.cursor;
        let mut under = None;
        for cell in content.display_iter {
            let line = cell.point.line.0 + content.display_offset as i32;
            let column = cell.point.column.0;
            let at = place(line, column);
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let wide = if cell.flags.contains(Flags::WIDE_CHAR) {
                2.
            } else {
                1.
            };
            let (mut fore, mut back) = (cell.fg, cell.bg);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fore, &mut back);
            }
            let block = gpui_kit::Size {
                width: self.cell.width * wide,
                height: self.cell.height,
            };
            let mut fill = |color: Hsla| match out.backs.last_mut() {
                Some((bounds, last))
                    if *last == color
                        && bounds.top() == at.y
                        && (bounds.right() - at.x).abs() < gpui_kit::px(0.1) =>
                {
                    bounds.size.width += block.width;
                }
                _ => out.backs.push((Bounds::new(at, block), color)),
            };
            if back != Color::Named(NamedColor::Background) {
                fill(shade(back, false));
            }
            if content
                .selection
                .is_some_and(|s| s.contains_cell(&cell, cursor.point, cursor.shape))
            {
                fill(marked);
            }
            let solid = cell.point == cursor.point
                && cursor.shape != CursorShape::Hidden
                && focused
                && cursor.shape == CursorShape::Block;
            if cell.point == cursor.point {
                under = Some((at, block));
            }
            let flags = cell.flags & style;
            let blank = cell.c == ' ' || cell.c == '\t' || cell.flags.contains(Flags::HIDDEN);
            if blank && flags.is_empty() {
                if let Some(batch) = &mut batch
                    && batch.at.y == at.y
                    && batch.next == column
                {
                    batch.text.push(' ');
                    batch.next += 1;
                }
                continue;
            }
            let color = if solid {
                ink.page
            } else {
                shade(fore, cell.flags.contains(Flags::DIM))
            };
            let simple = cell.c.is_ascii();
            let joins = batch.as_ref().is_some_and(|b| {
                simple
                    && b.text.is_ascii()
                    && b.at.y == at.y
                    && b.next == column
                    && b.ink == color
                    && b.flags == flags
            });
            if !joins {
                flush(&mut batch);
                batch = Some(Batch {
                    at,
                    next: column,
                    text: String::new(),
                    ink: color,
                    flags,
                });
            }
            if let Some(batch) = &mut batch {
                batch.text.push(if blank { ' ' } else { cell.c });
                batch.text.extend(cell.zerowidth().into_iter().flatten());
                batch.next += 1;
            }
        }
        flush(&mut batch);
        out.cursor = under.and_then(|(at, block)| {
            let bounds = Bounds::new(at, block);
            let line = |bounds| fill(bounds, ink.text);
            match cursor.shape {
                CursorShape::Hidden => None,
                _ if !focused => Some(outline(bounds, ink.mute, BorderStyle::Solid)),
                CursorShape::Beam => Some(line(Bounds::new(
                    at,
                    size_of(gpui_kit::px(2.), block.height),
                ))),
                CursorShape::Underline => Some(line(Bounds::new(
                    at + point(gpui_kit::px(0.), block.height - gpui_kit::px(2.)),
                    size_of(block.width, gpui_kit::px(2.)),
                ))),
                _ => Some(line(bounds)),
            }
        });
        out
    }
}

fn size_of(width: Pixels, height: Pixels) -> gpui_kit::Size<Pixels> {
    gpui_kit::Size { width, height }
}

fn hex(color: Rgb) -> Hsla {
    rgb(u32::from_be_bytes([0, color.r, color.g, color.b])).into()
}

fn indexed(index: u8) -> Rgb {
    if index >= 232 {
        let gray = (index - 232) * 10 + 8;
        return Rgb {
            r: gray,
            g: gray,
            b: gray,
        };
    }
    let step = |n: u8| if n == 0 { 0 } else { n * 40 + 55 };
    let index = index - 16;
    Rgb {
        r: step(index / 36),
        g: step(index / 6 % 6),
        b: step(index % 6),
    }
}

fn plain(color: Hsla) -> Rgb {
    let color = Rgba::from(color);
    let part = |v: f32| (v * 255.).round() as u8;
    Rgb {
        r: part(color.r),
        g: part(color.g),
        b: part(color.b),
    }
}

fn arrow(letter: char, mode: TermMode) -> String {
    let lead = if mode.contains(TermMode::APP_CURSOR) {
        "O"
    } else {
        "["
    };
    format!("\x1b{lead}{letter}")
}

fn encode(pressed: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let held = pressed.modifiers;
    if held.platform {
        return None;
    }
    let code = 1 + held.shift as u8 + 2 * held.alt as u8 + 4 * held.control as u8;
    let moved = |letter: char| match code {
        1 => arrow(letter, mode),
        _ => format!("\x1b[1;{code}{letter}"),
    };
    let tilde = |number: u8| match code {
        1 => format!("\x1b[{number}~"),
        _ => format!("\x1b[{number};{code}~"),
    };
    let alt = if held.alt { "\x1b" } else { "" };
    let text = match pressed.key.as_str() {
        "enter" => format!("{alt}\r"),
        "tab" if held.shift => "\x1b[Z".into(),
        "tab" => format!("{alt}\t"),
        "escape" => format!("{alt}\x1b"),
        "backspace" if held.control => format!("{alt}\x08"),
        "backspace" => format!("{alt}\x7f"),
        "up" => moved('A'),
        "down" => moved('B'),
        "right" => moved('C'),
        "left" => moved('D'),
        "home" => moved('H'),
        "end" => moved('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        key @ ("f1" | "f2" | "f3" | "f4") => {
            let letter = (b'O' + key.as_bytes()[1] - b'0') as char;
            match code {
                1 => format!("\x1bO{letter}"),
                _ => format!("\x1b[1;{code}{letter}"),
            }
        }
        "space" if held.control => format!("{alt}\0"),
        "space" => format!("{alt} "),
        key if held.control => {
            let byte = match key.as_bytes() {
                [c @ (b'a'..=b'z' | b'[' | b'\\' | b']')] => c & 0x1f,
                b"@" | b"2" => 0,
                b"/" | b"-" | b"_" => 0x1f,
                b"^" | b"6" => 0x1e,
                _ => return None,
            };
            format!("{alt}{}", byte as char)
        }
        key => {
            let typed = pressed.key_char.as_deref();
            let typed = typed.or((key.chars().count() == 1).then_some(key))?;
            format!("{alt}{typed}")
        }
    };
    Some(text.into_bytes())
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        if let Ok(mut shades) = self.shades.lock() {
            *shades = [plain(ink.text), plain(ink.page)];
        }
        let system = window.text_system();
        let id = system.resolve_font(&font(ink.mono.clone()));
        let width = system
            .advance(id, ink.mono_size, 'm')
            .map_or(ink.mono_size * 0.6, |a| a.width);
        let cell = size_of(width, (ink.mono_size * 1.5).round());
        let (sized, drawn) = (cx.entity(), cx.entity());
        let quote = !self.dragging && self.selected().is_some();
        let me = cx.weak_entity();
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .p(px(PAD))
            .cursor_text()
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .capture_action(cx.listener(|this, run: &Run, window, cx| {
                let held = window.modifiers();
                if cfg!(target_os = "macos") && run.0 == "search" && held.platform && !held.control
                {
                    this.clear(cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.press(event, window, cx)),
            )
            .on_scroll_wheel(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
            .child(
                canvas(
                    move |area, window, cx| {
                        sized.update(cx, |this, cx| this.fit(area, cell, cx));
                        sized.read(cx).cells(area, window, cx)
                    },
                    move |area, cells, window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                            for (bounds, color) in cells.backs {
                                window.paint_quad(fill(bounds, color));
                            }
                            if let Some(cursor) = cells.cursor {
                                window.paint_quad(cursor);
                            }
                            for (at, line) in cells.texts {
                                let _ =
                                    line.paint(at, cell.height, TextAlign::Left, None, window, cx);
                            }
                        });
                        if drawn.read(cx).dragging {
                            let moved = drawn.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                                moved.update(cx, |this, cx| this.drag(event.position, cx));
                            });
                            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                                drawn.update(cx, |this, cx| {
                                    this.dragging = false;
                                    cx.notify();
                                });
                            });
                        }
                    },
                )
                .size_full(),
            )
            .when(quote, |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .right(px(48.))
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new("quote")
                                .ghost()
                                .size(px(28.))
                                .p_0()
                                .child(Icon::new(GIcon::Clip).size(px(17.)))
                                .tooltip("Add to message")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(text) = this.selected() {
                                        this.term.lock().selection = None;
                                        cx.emit(Said::Quote(text));
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .context_menu(move |mut menu, _, cx| {
                if me
                    .upgrade()
                    .is_some_and(|t| t.read(cx).selected().is_some())
                {
                    let me = me.clone();
                    menu = menu.item(PopupMenuItem::new("Copy").on_click(move |_, _, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(text) = this.selected() {
                                crate::chat::flash::copy(text, cx);
                            }
                        });
                    }));
                }
                let (paste, clear) = (me.clone(), me.clone());
                menu.item(PopupMenuItem::new("Paste").on_click(move |_, window, cx| {
                    let _ = paste.update(cx, |this, cx| {
                        this.focus.focus(window, cx);
                        this.paste(cx);
                    });
                }))
                .item(PopupMenuItem::new("Clear").on_click(move |_, window, cx| {
                    let _ = clear.update(cx, |this, cx| {
                        this.focus.focus(window, cx);
                        this.clear(cx);
                    });
                }))
            })
    }
}

pub struct Drawer {
    pub open: bool,
    pub terminal: Entity<Terminal>,
    _heard: Subscription,
}

impl Gray {
    pub fn type_in_terminal(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        if self.home || !self.conv().drawer.as_ref().is_some_and(|d| d.open) {
            self.toggle_terminal(window, cx);
        }
        if let Some(drawer) = &self.conv().drawer {
            let terminal = drawer.terminal.clone();
            terminal.update(cx, |terminal, _| terminal.type_in(text));
            terminal.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let away = std::mem::take(&mut self.home);
        let conv = self.conv();
        let (key, cwd) = (conv.key, conv.cwd.clone());
        let full = f32::from(window.viewport_size().width) / scale();
        let covered = full < TIGHT && self.pane_view.pane.is_some() && !self.choosing();
        if covered {
            self.act(Act::Unpane, window, cx);
        }
        if let Some(drawer) = &mut self.conv_mut().drawer {
            drawer.open = away || covered || !drawer.open;
            if drawer.open {
                let focus = drawer.terminal.read(cx).focus.clone();
                focus.focus(window, cx);
            } else {
                self.refocus(window, cx);
            }
        } else {
            let terminal = cx.new(|cx| Terminal::new(cwd, cx));
            let _heard = cx.subscribe_in(&terminal, window, move |this, _, said, window, cx| {
                let shown = this.conv().key == key;
                match said {
                    Said::Ended => {
                        if let Some(conv) = this.by_key(key) {
                            conv.drawer = None;
                        }
                        if shown {
                            this.refocus(window, cx);
                        }
                    }
                    Said::Quote(text) if shown => this.quote(text, window, cx),
                    Said::Quote(_) | Said::Exited(_) => {}
                }
                cx.notify();
            });
            terminal.read(cx).focus.clone().focus(window, cx);
            self.conv_mut().drawer = Some(Drawer {
                open: true,
                terminal,
                _heard,
            });
        }
        cx.notify();
    }

    pub(crate) fn quote(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed_in(self.at, cx);
        let longest = text
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(longest.max(2) + 1);
        let gap = if typed.trim().is_empty() { "" } else { "\n\n" };
        let text = text.trim_end();
        self.fill(
            &format!("{}{gap}{fence}\n{text}\n{fence}\n", typed.trim_end()),
            window,
            cx,
        );
    }

    pub fn terminal_of(&self, conv: &Conv, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let drawer = conv.drawer.as_ref().filter(|d| d.open)?;
        let key = conv.key;
        Some(
            div()
                .relative()
                .flex_none()
                .h(px(self.pane_view.drawer_height))
                .max_h(relative(0.7))
                .border_t_1()
                .border_color(ink.line)
                .bg(ink.page)
                .child(drawer.terminal.clone())
                .child(
                    div().absolute().top(px(8.)).right(px(12.)).child(
                        Button::new("terminal-close")
                            .ghost()
                            .size(px(28.))
                            .p_0()
                            .child(Icon::new(GIcon::Close).size(px(17.)))
                            .tooltip("Close terminal")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(conv) = this.by_key(key) {
                                    conv.drawer = None;
                                }
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                    ),
                )
                .child(
                    div()
                        .id("terminal-edge")
                        .absolute()
                        .top(px(-3.))
                        .left_0()
                        .right_0()
                        .h(px(7.))
                        .cursor_row_resize()
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_drag(TermEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty)),
                ),
        )
    }
}

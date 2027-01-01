use std::cell::Cell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde_json::json;

use super::*;
use crate::app::Dismiss;
use crate::system::b64;

const ANSWER: Duration = Duration::from_secs(5);
const GOODBYE: Duration = Duration::from_millis(500);
const LONGEST: u64 = 4 << 20;
const FAR: f64 = 100_000.;
const WIDEST: u32 = 4096;

enum Tint {
    Named(String),
    Exact(Hsla),
}

enum Shape {
    Box(Bounds<Pixels>, Tint, Pixels),
    Ring(Bounds<Pixels>, Tint, Pixels),
    Line(Vec<Point<Pixels>>, Tint, Pixels),
    Fill(Vec<Point<Pixels>>, Tint),
    Text(Point<Pixels>, Pixels, Tint, SharedString, f32, bool),
    Image(Bounds<Pixels>, Arc<RenderImage>, Pixels),
}

/// The pictures of the last frame, so that one that stays is read once.
#[derive(Default)]
struct Pictures(HashMap<String, Picture>);

struct Picture {
    stamp: Option<SystemTime>,
    image: Option<Arc<RenderImage>>,
    used: bool,
}

#[derive(Clone, PartialEq)]
struct Look {
    wide: f32,
    tall: f32,
    dark: bool,
    still: bool,
    focused: bool,
    chat: Option<SharedString>,
    turn: usize,
}

enum Told {
    Event(Value),
    Drawn(Look),
}

struct Answer {
    shapes: Vec<Shape>,
    opens: Option<Opens>,
    page: Option<Turns>,
}

struct Turns(Vec<String>);

impl EventEmitter<Turns> for Live {}

struct Opens {
    chat: String,
    beside: Option<f32>,
}

impl EventEmitter<Opens> for Live {}

pub(super) struct Live {
    page: Page,
    argv: Vec<String>,
    files: Vec<PathBuf>,
    stamp: Vec<Option<SystemTime>>,
    tell: Option<Sender<Told>>,
    shapes: Rc<Vec<Shape>>,
    old: Option<Pixels>,
    failed: Option<String>,
    at: Rc<Cell<Bounds<Pixels>>>,
    chat: Option<SharedString>,
    turn: usize,
    next: Option<Vec<Shape>>,
    held: bool,
    fills: bool,
    pub(super) focus: FocusHandle,
    _heard: Task<()>,
}

fn stamp(files: &[PathBuf]) -> Vec<Option<SystemTime>> {
    let changed = |f: &PathBuf| std::fs::metadata(f).and_then(|m| m.modified()).ok();
    files.iter().map(changed).collect()
}

fn opens(answer: &Value, events: &Value) -> Option<Opens> {
    let chat = answer["open"].as_str()?;
    let named = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let beside = answer["beside"].as_f64().map(|wide| wide as f32);
    let known = chat.chars().all(named) && (beside.is_some() || !chat.is_empty());
    (pressed(events) && known).then(|| Opens {
        chat: chat.into(),
        beside,
    })
}

fn pressed(events: &Value) -> bool {
    let mut events = events.as_array().into_iter().flatten();
    events.any(|e| e["mouse"] == "down" || e["down"] == true)
}

fn turns(answer: &Value, events: &Value) -> Option<Turns> {
    let argv = actions::texts(&answer["page"]);
    (pressed(events) && !argv.is_empty()).then_some(Turns(argv))
}

fn num(said: &Value) -> f32 {
    said.as_f64().unwrap_or_default().clamp(-FAR, FAR) as f32
}

fn tint(said: &Value) -> Tint {
    let said = said.as_str().unwrap_or("text");
    let hex = said.strip_prefix('#').filter(|h| matches!(h.len(), 6 | 8));
    match hex.and_then(|h| Some((h.len(), u32::from_str_radix(h, 16).ok()?))) {
        Some((6, n)) => Tint::Exact(rgb(n).into()),
        Some((_, n)) => Tint::Exact(rgba(n).into()),
        None => Tint::Named(said.into()),
    }
}

fn points(said: &Value) -> Vec<Point<Pixels>> {
    let all = said.as_array().map_or(&[][..], Vec::as_slice);
    let (pairs, _) = all.as_chunks::<2>();
    pairs
        .iter()
        .map(|[x, y]| point(gpui_kit::px(num(x)), gpui_kit::px(num(y))))
        .collect()
}

impl Pictures {
    fn get(&mut self, source: &str) -> Option<Arc<RenderImage>> {
        let inline = source.starts_with("data:");
        let stamp = match inline {
            true => None,
            false => std::fs::metadata(source).and_then(|m| m.modified()).ok(),
        };
        if let Some(had) = self.0.get_mut(source).filter(|p| p.stamp == stamp) {
            had.used = true;
            return had.image.clone();
        }
        let bytes = match inline {
            true => source
                .split_once(";base64,")
                .and_then(|(_, d)| b64::decode(d)),
            false => std::fs::read(source).ok(),
        };
        let image = bytes.and_then(|bytes| picture(&bytes));
        let kept = Picture {
            stamp,
            image: image.clone(),
            used: true,
        };
        self.0.insert(source.into(), kept);
        image
    }

    fn forget_unused(&mut self) {
        self.0.retain(|_, p| std::mem::take(&mut p.used));
    }
}

fn picture(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut read = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(WIDEST);
    limits.max_image_height = Some(WIDEST);
    read.limits(limits);
    let mut picture = read.decode().ok()?.into_rgba8();
    for pixel in picture.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

fn images(shapes: &[Shape]) -> impl Iterator<Item = &Arc<RenderImage>> {
    shapes.iter().filter_map(|shape| match shape {
        Shape::Image(_, image, _) => Some(image),
        _ => None,
    })
}

fn shape(said: &Value, pictures: &mut Pictures) -> Option<Shape> {
    let n = |i: usize| gpui_kit::px(num(&said[i]));
    let round = |r: Pixels| {
        let r = r.max(gpui_kit::px(0.));
        Bounds::new(point(n(1) - r, n(2) - r), size(r * 2., r * 2.))
    };
    Some(match said[0].as_str()? {
        "rect" => {
            let area = Bounds::new(point(n(1), n(2)), size(n(3), n(4)));
            Shape::Box(area, tint(&said[5]), n(6))
        }
        "circle" => Shape::Box(round(n(3)), tint(&said[4]), n(3)),
        "ring" => Shape::Ring(round(n(3)), tint(&said[4]), n(5)),
        "line" => Shape::Line(points(&said[3]), tint(&said[1]), n(2)),
        "fill" => Shape::Fill(points(&said[2]), tint(&said[1])),
        "image" => {
            let area = Bounds::new(point(n(1), n(2)), size(n(3), n(4)));
            Shape::Image(area, pictures.get(said[5].as_str()?)?, n(6))
        }
        "text" => {
            let shift = match said[6].as_str() {
                Some("center") => 0.5,
                Some("right") => 1.,
                _ => 0.,
            };
            let text = said[5].as_str()?.replace(['\n', '\r'], " ");
            let tall = gpui_kit::px(num(&said[3]).clamp(4., 400.));
            let mono = said[7] == "mono";
            Shape::Text(
                point(n(1), n(2)),
                tall,
                tint(&said[4]),
                text.into(),
                shift,
                mono,
            )
        }
        _ => return None,
    })
}

impl Tint {
    fn color(&self, ink: &Ink, cx: &App) -> Hsla {
        let named = match self {
            Self::Exact(color) => return *color,
            Self::Named(named) => named.as_str(),
        };
        let (named, seen) = named.split_once(':').unwrap_or((named, "1"));
        let color = match named {
            "mute" => ink.mute,
            "line" => ink.line,
            "page" => ink.page,
            "side" => ink.side,
            "code" => ink.code,
            "hover" => ink.hover,
            "add" => ink.add,
            "del" => ink.del,
            "warn" => ink.warn,
            "accent" => cx.theme().primary,
            _ => ink.text,
        };
        color.opacity(seen.parse().unwrap_or(1_f32).clamp(0., 1.))
    }
}

impl Shape {
    fn paint(&self, from: Point<Pixels>, ink: &Ink, window: &mut Window, cx: &mut App) {
        let moved = |area: &Bounds<Pixels>| Bounds::new(area.origin + from, area.size);
        let moved_all = |all: &[Point<Pixels>]| all.iter().map(|p| *p + from).collect::<Vec<_>>();
        match self {
            Self::Box(area, tint, round) => {
                let color = tint.color(ink, cx);
                window.paint_quad(fill(moved(area), color).corner_radii(*round));
            }
            Self::Ring(area, tint, width) => {
                let color = tint.color(ink, cx);
                window.paint_quad(quad(
                    moved(area),
                    area.size.width / 2.,
                    transparent_black(),
                    *width,
                    color,
                    BorderStyle::Solid,
                ));
            }
            Self::Line(all, tint, width) if all.len() > 1 => {
                let mut path = PathBuilder::stroke(*width);
                path.add_polygon(&moved_all(all), false);
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint.color(ink, cx));
                }
            }
            Self::Fill(all, tint) if all.len() > 2 => {
                let mut path = PathBuilder::fill();
                path.add_polygon(&moved_all(all), true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint.color(ink, cx));
                }
            }
            Self::Image(area, image, round) => {
                let (area, round) = (moved(area), Corners::all(*round));
                let _ = window.paint_image(area, area, round, image.clone(), 0, false);
            }
            Self::Text(at, tall, tint, text, shift, mono) if !text.is_empty() => {
                let family = match mono {
                    true => ink.mono.clone(),
                    false => cx.theme().font_family.clone(),
                };
                let run = TextRun {
                    len: text.len(),
                    font: font(family),
                    color: tint.color(ink, cx),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(text.clone(), *tall, &[run], None);
                let at = *at + from - point(line.width * *shift, gpui_kit::px(0.));
                let _ = line.paint(at, *tall * 1.25, TextAlign::Left, None, window, cx);
            }
            _ => {}
        }
    }
}

fn end(mut child: Child, said: &Mutex<String>) -> String {
    let until = Instant::now() + GOODBYE;
    while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    std::thread::sleep(Duration::from_millis(20));
    let last = said.lock().map(|s| s.clone()).unwrap_or_default();
    match last.is_empty() {
        true => "It did not say why.".into(),
        false => last,
    }
}

fn overhear(from: impl Read + Send + 'static) -> Arc<Mutex<String>> {
    let last = Arc::new(Mutex::new(String::new()));
    let keep = last.clone();
    let heard = lines(from);
    std::thread::spawn(move || {
        for line in heard {
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if let Some(mut keep) = keep.lock().ok().filter(|_| !line.is_empty()) {
                *keep = line;
            }
        }
    });
    last
}

fn lines(from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        loop {
            let mut line = Vec::new();
            let read = from.by_ref().take(LONGEST).read_until(b'\n', &mut line);
            if !matches!(read, Ok(n) if n > 0) || tx.send(line).is_err() {
                return;
            }
        }
    });
    rx
}

fn gather(events: &mut Vec<Value>, event: Value) {
    let moves = |e: &Value| e["mouse"] == "move";
    match events.last_mut() {
        Some(last) if moves(last) && moves(&event) => *last = event,
        _ => events.push(event),
    }
}

fn play(
    mut command: Command,
    told: Receiver<Told>,
    show: async_channel::Sender<Result<Answer, String>>,
) {
    let made = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match made {
        Ok(child) => child,
        Err(e) => {
            let _ = show.send_blocking(Err(e.to_string()));
            return;
        }
    };
    let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(mut stdin), Some(stdout), Some(stderr)) = pipes else {
        return;
    };
    let said = overhear(stderr);
    let answers = lines(stdout);
    let started = Instant::now();
    let mut events = Vec::new();
    let mut pictures = Pictures::default();
    let mut look: Option<Look> = None;
    let mut last: Option<Look> = None;
    let mut drawn = false;
    let mut turn = 0;
    let mut due = Some(started);
    let why = loop {
        let now = Instant::now();
        let changed = look != last || !events.is_empty() || due.is_some_and(|at| at <= now);
        let Some(seen) = look.clone().filter(|_| drawn && changed) else {
            let next = match due.filter(|_| drawn) {
                Some(at) => told.recv_timeout(at.saturating_duration_since(now)),
                None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Told::Event(event)) => gather(&mut events, event),
                Ok(Told::Drawn(now)) if now.turn < turn => {}
                Ok(Told::Drawn(now)) => (look, drawn) = (Some(now), true),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    drop(stdin);
                    end(child, &said);
                    return;
                }
            }
            continue;
        };
        for more in told.try_iter() {
            match more {
                Told::Event(event) => gather(&mut events, event),
                Told::Drawn(now) if now.turn < turn => {}
                Told::Drawn(now) => look = Some(now),
            }
        }
        let ask = json!({
            "width": seen.wide,
            "height": seen.tall,
            "time": started.elapsed().as_secs_f64(),
            "dark": seen.dark,
            "still": seen.still,
            "focused": seen.focused,
            "chat": seen.chat,
            "events": std::mem::take(&mut events),
        });
        (last, drawn) = (Some(seen), false);
        if writeln!(stdin, "{ask}")
            .and_then(|_| stdin.flush())
            .is_err()
        {
            drop(stdin);
            break end(child, &said);
        }
        let answer = match answers.recv_timeout(ANSWER) {
            Ok(line) => line,
            Err(RecvTimeoutError::Disconnected) => {
                drop(stdin);
                break end(child, &said);
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                drop(stdin);
                end(child, &said);
                break "The plugin stopped answering".into();
            }
        };
        let Ok(answer) = serde_json::from_slice::<Value>(&answer) else {
            drop(stdin);
            end(child, &said);
            break "The plugin sent something that is not a drawing".into();
        };
        let fps = answer["fps"].as_f64().unwrap_or(60.).clamp(0., 120.);
        due = (fps > 0.).then(|| now + Duration::from_secs_f64(1. / fps.max(0.01)));
        let shapes = answer["draw"].as_array().into_iter().flatten();
        let answer = Answer {
            shapes: shapes
                .filter_map(|said| shape(said, &mut pictures))
                .collect(),
            opens: opens(&answer, &ask["events"]),
            page: turns(&answer, &ask["events"]),
        };
        pictures.forget_unused();
        if answer.opens.as_ref().is_some_and(|o| o.beside.is_some()) {
            (look, turn) = (None, turn + 1);
        }
        if show.send_blocking(Ok(answer)).is_err() {
            drop(stdin);
            end(child, &said);
            return;
        }
    };
    let _ = show.send_blocking(Err(why));
}

/// The last drawing of a filled page that was left, and how wide it was.
pub(super) struct Left(Rc<Vec<Shape>>, Pixels);

impl Live {
    fn new(page: Page, argv: Vec<String>, left: Option<Left>, cx: &mut Context<Self>) -> Self {
        let (shapes, old) = left.map_or_else(Default::default, |left| (left.0, Some(left.1)));
        let mut live = Self {
            page,
            argv,
            files: Vec::new(),
            stamp: Vec::new(),
            tell: None,
            shapes,
            old,
            failed: None,
            at: Rc::default(),
            chat: None,
            turn: 0,
            next: None,
            held: false,
            fills: false,
            focus: cx.focus_handle(),
            _heard: Task::ready(()),
        };
        cx.on_release(|live, cx| live.show(Vec::new(), cx)).detach();
        live.start(cx);
        live
    }

    /// Takes the drawing down, to be put up again when the page is back.
    fn leave(&mut self) -> Left {
        let wide = self.at.get().size.width;
        Left(std::mem::take(&mut self.shapes), self.old.unwrap_or(wide))
    }

    /// Puts the new frame up and frees the pictures that it no longer has.
    fn show(&mut self, shapes: Vec<Shape>, cx: &mut App) {
        self.old = None;
        let old = std::mem::replace(&mut self.shapes, Rc::new(shapes));
        for image in images(&old) {
            if !images(&self.shapes).any(|new| Arc::ptr_eq(new, image)) {
                cx.drop_image(image.clone(), None);
            }
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let (page, words) = (&self.page, &self.argv);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let made = plugins::start(&page.plugin, &page.cwd, page.session.as_deref(), &words);
        (self.failed, self.next, self.turn) = (None, None, 0);
        cx.notify();
        let command = match made {
            Ok(command) => command,
            Err(e) => {
                self.failed = Some(e);
                return;
            }
        };
        let parts = std::iter::once(command.get_program()).chain(command.get_args());
        let files = parts.map(|p| page.cwd.join(Path::new(p)));
        self.files = files.filter(|f| f.is_file()).collect();
        self.stamp = stamp(&self.files);
        let (tell, told) = mpsc::channel();
        let (show, shown) = async_channel::bounded(1);
        self.tell = Some(tell);
        std::thread::spawn(move || play(command, told, show));
        self._heard = cx.spawn(async move |this, cx| {
            while let Ok(said) = shown.recv().await {
                let kept = this.update(cx, |this, cx| {
                    match said {
                        Ok(answer) => {
                            match answer.opens.as_ref().and_then(|o| o.beside) {
                                Some(_) => this.next = Some(answer.shapes),
                                None => this.show(answer.shapes, cx),
                            }
                            if let Some(opens) = answer.opens {
                                cx.emit(opens);
                            }
                            if let Some(page) = answer.page {
                                cx.emit(page);
                            }
                        }
                        Err(why) => this.failed = Some(why),
                    }
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
        });
    }

    pub(super) fn waits(&self) -> bool {
        self.next.is_some()
    }

    /// Puts up the drawing that came with a change of the page's place, in that place.
    /// Gives back the drawing of the whole page where a chat takes its place.
    pub(super) fn settle(
        &mut self,
        chat: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Option<Left> {
        let shapes = self.next.take()?;
        let left = (self.chat.is_none() && chat.is_some()).then(|| self.leave());
        (self.chat, self.turn) = (chat, self.turn + 1);
        self.show(shapes, cx);
        cx.notify();
        left
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = stamp(&self.files);
        if now != self.stamp && now.iter().all(Option::is_some) {
            self.start(cx);
        }
    }

    fn tell(&self, event: Value) {
        if let Some(tell) = &self.tell {
            let _ = tell.send(Told::Event(event));
        }
    }

    fn mouse(&self, what: &str, at: Point<Pixels>, more: Value) {
        let at = at - self.at.get().origin;
        let mut event = json!({"mouse": what, "x": f32::from(at.x), "y": f32::from(at.y)});
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        self.tell(event);
    }

    fn key(&self, key: &Keystroke, down: bool, held: bool, cx: &mut App) {
        let mods = key.modifiers;
        if down && mods.secondary() && key.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.tell(json!({"paste": text}));
                cx.stop_propagation();
            }
            return;
        }
        if down && (mods.control || mods.alt || mods.platform) {
            return;
        }
        self.tell(json!({
            "key": key.key,
            "down": down,
            "held": held,
            "text": key.key_char,
            "shift": mods.shift,
        }));
        cx.stop_propagation();
    }
}

fn button(button: MouseButton) -> Value {
    let name = match button {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        _ => "middle",
    };
    json!({"button": name})
}

impl Render for Live {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let focused = self.focus.is_focused(window);
        let edge = match focused {
            true => cx.theme().ring,
            false => ink.line,
        };
        let frame = div().size_full().overflow_hidden().when(!self.fills, |s| {
            s.border_1().border_color(edge).rounded(ink.round)
        });
        if let Some(why) = &self.failed {
            return frame
                .p(ink.gap(16.))
                .child(format!("{} stopped.", self.page.title))
                .child(div().text_color(ink.mute).child(why.clone()))
                .child(
                    h_flex().mt(ink.gap(10.)).child(
                        Button::new("live-again")
                            .small()
                            .label("Start again")
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    ),
                )
                .into_any_element();
        }
        let (shapes, at, tell) = (self.shapes.clone(), self.at.clone(), self.tell.clone());
        let old = self.old;
        let look = Look {
            wide: 0.,
            tall: 0.,
            dark: cx.theme().mode.is_dark(),
            still: !ink.moves,
            focused: focused && window.is_window_active(),
            chat: self.chat.clone(),
            turn: self.turn,
        };
        let drawing = canvas(
            move |area, _, _| at.set(area),
            move |area, _, window, cx| {
                let mask = ContentMask { bounds: area };
                window.with_content_mask(Some(mask), |window| {
                    let fits = old.is_none_or(|wide| wide == area.size.width);
                    for shape in shapes.iter().filter(|_| fits) {
                        shape.paint(area.origin, &ink, window, cx);
                    }
                });
                if let Some(tell) = &tell {
                    let _ = tell.send(Told::Drawn(Look {
                        wide: area.size.width.into(),
                        tall: area.size.height.into(),
                        ..look.clone()
                    }));
                }
            },
        );
        frame
            .id("live")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Dismiss, window, cx| {
                window.blur(cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                this.key(&ev.keystroke, true, ev.is_held, cx)
            }))
            .on_key_up(
                cx.listener(|this, ev: &KeyUpEvent, _, cx| {
                    this.key(&ev.keystroke, false, false, cx)
                }),
            )
            .on_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _, _| {
                this.held = true;
                this.mouse("down", ev.position, button(ev.button));
            }))
            .capture_any_mouse_up(cx.listener(|this, ev: &MouseUpEvent, _, _| {
                if std::mem::take(&mut this.held) {
                    this.mouse("up", ev.position, button(ev.button));
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, _| {
                    if std::mem::take(&mut this.held) {
                        this.mouse("up", ev.position, button(ev.button));
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
                this.mouse("move", ev.position, json!({"held": this.held}));
            }))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, window, cx| {
                if this.fills || this.focus.is_focused(window) {
                    let by = ev.delta.pixel_delta(gpui_kit::px(20.));
                    let by = json!({"dx": f32::from(by.x), "dy": f32::from(by.y)});
                    this.mouse("wheel", ev.position, by);
                    cx.stop_propagation();
                }
            }))
            .child(drawing.size_full())
            .into_any_element()
    }
}

impl Gray {
    fn live_argv(&self, page: &Page) -> Option<Vec<String>> {
        let said = self.pages.said.get(&page.id)?.as_ref().ok()?;
        let argv = actions::texts(&said["live"]["argv"]);
        (!page.plugin.is_empty() && !argv.is_empty()).then_some(argv)
    }

    pub(super) fn keep_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pages = self.known_pages();
        let shown = pages.into_iter().filter(|p| self.page_shown(p));
        let wanted: BTreeMap<String, (Page, Vec<String>)> = shown
            .filter_map(|p| Some((p.id.clone(), (p.clone(), self.live_argv(&p)?))))
            .collect();
        let before = self.pages.live.len();
        let (known, left) = (&self.pages.said, &mut self.pages.left);
        self.pages.live.retain(|id, kept| {
            let live = kept.read(cx);
            let same = |(page, argv): &(Page, Vec<String>)| {
                *argv == live.argv && page.session == live.page.session && page.cwd == live.page.cwd
            };
            let stays = wanted.get(id).is_some_and(same);
            if !stays && live.fills && live.chat.is_none() && known.contains_key(id) {
                left.insert(id.clone(), kept.update(cx, |live, _| live.leave()));
            }
            stays
        });
        let mut changed = before != self.pages.live.len();
        for (id, (page, argv)) in wanted {
            if let Some(live) = self.pages.live.get(&id) {
                let (chat, fills) = (self.hosted_chat(&id), self.live_fills(&id));
                live.update(cx, |live, cx| {
                    live.refresh(cx);
                    live.fills = fills;
                    if live.chat != chat && !live.waits() {
                        live.chat = chat;
                        cx.notify();
                    }
                });
                continue;
            }
            let whole = page.place.is_empty();
            let left = self.pages.left.remove(&id);
            let live = cx.new(|cx| Live::new(page, argv, left, cx));
            let page = id.clone();
            cx.subscribe_in(&live, window, move |this, _, Turns(argv), window, cx| {
                this.act(Act::PageSub(page.clone(), argv.clone()), window, cx)
            })
            .detach();
            let (from, fills) = (id.clone(), self.live_fills(&id));
            live.update(cx, |live, _| live.fills = fills);
            cx.subscribe_in(&live, window, move |this, _, opens: &Opens, window, cx| {
                let chat = opens.chat.clone();
                match opens.beside {
                    Some(wide) => this.open_beside(from.clone(), chat, wide, window, cx),
                    None => this.act(Act::Open(chat), window, cx),
                }
            })
            .detach();
            if whole && !self.searching() && self.picking.picker.is_none() {
                live.read(cx).focus.clone().focus(window, cx);
            }
            self.pages.live.insert(id, live);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    pub fn focus_page(&self, window: &mut Window, cx: &mut App) {
        let open = self.pages.open.as_ref();
        let live = open.and_then(|id| self.pages.live.get(id));
        let focus = live.map_or(&self.home_focus, |live| &live.read(cx).focus);
        focus.clone().focus(window, cx);
    }

    pub(super) fn page_live(&self, id: &str, ink: &Ink) -> Option<Div> {
        let live = self.pages.live.get(id)?.clone();
        let said = self.pages.said.get(id)?.as_ref().ok()?;
        let tall = said["live"]["height"].as_f64().unwrap_or(320.);
        let tall = gpui_kit::px(tall.clamp(40., 2000.) as f32);
        Some(div().w_full().h(tall).my(ink.gap(8.)).child(live))
    }

    pub fn live_fills(&self, id: &str) -> bool {
        let said = self.pages.said.get(id).and_then(|said| said.as_ref().ok());
        said.is_some_and(|said| said["live"]["fill"] == true)
    }

    pub(super) fn page_filled(&self, id: &str) -> Option<Entity<Live>> {
        let live = self.pages.live.get(id).filter(|_| self.live_fills(id));
        live.cloned()
    }
}

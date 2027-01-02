mod dye;
mod plate;

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::*;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, resize};
use image::metadata::Orientation;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage};

use crate::look::film::{self, Film};
use crate::look::theme::ink;
use crate::look::wallpaper::{Bytes, Source};
pub use plate::tints;

const SETTLE: Duration = Duration::from_millis(120);
const LARGEST: u32 = 2880;
const SCREEN: u32 = 1920;
const BLOCK: usize = 12;

#[derive(Clone, PartialEq)]
struct Want {
    source: Source,
    wide: u32,
    high: u32,
    exact: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Light {
    pub bar: [u32; 2],
    pub middle: [u32; 2],
    pub all: [u32; 2],
}

struct Shown {
    want: Want,
    image: Arc<RenderImage>,
    light: Light,
}

#[derive(Default)]
struct Shelf {
    want: Option<Want>,
    shown: Option<Shown>,
    work: Option<Task<()>>,
    seen: Weak<async_channel::Sender<()>>,
}

#[derive(Default)]
struct Shelves(HashMap<usize, Shelf>);

impl Global for Shelves {}

struct Screen {
    window: Option<WindowId>,
    whole: EntityId,
    inside: EntityId,
}

impl Global for Screen {}

pub struct Framed<V>(Entity<V>);

impl<V: Render> Framed<V> {
    pub fn new(inside: Entity<V>, cx: &mut Context<Self>) -> Self {
        cx.set_global(Screen {
            window: None,
            whole: cx.entity_id(),
            inside: inside.entity_id(),
        });
        Self(inside)
    }
}

impl<V: Render> Render for Framed<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.global_mut::<Screen>().window = Some(window.window_handle().window_id());
        div()
            .size_full()
            .child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    |_, _, window, cx| {
                        keep_playing(window, cx);
                        if window.is_live() {
                            crate::art::motion::beat(window, cx);
                        }
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

pub fn around(window: &Window, cx: &App) -> Option<(EntityId, EntityId)> {
    let screen = cx.try_global::<Screen>()?;
    (screen.window == Some(window.window_handle().window_id()))
        .then_some((screen.whole, screen.inside))
}

fn keep_playing(window: &Window, cx: &App) {
    if !ink(cx).moves || !window.is_window_active() {
        return;
    }
    let shelves = cx.try_global::<Shelves>();
    for shelf in shelves.iter().flat_map(|shelves| shelves.0.values()) {
        if let Some(seen) = shelf.seen.upgrade() {
            let _ = seen.try_send(());
        }
    }
}

pub fn redraw_with<T: 'static>(cx: &App) {
    cx.observe_new::<T>(|_, _, cx| {
        cx.observe_self(|_, cx| {
            if let Some(inside) = cx.try_global::<Screen>().map(|screen| screen.inside) {
                App::notify(cx, inside);
            }
        })
        .detach();
    })
    .detach();
}

type Opened = Option<(Bytes, Arc<DynamicImage>)>;
static OPENED: Mutex<Opened> = Mutex::new(None);

pub fn slot(name: &str) -> usize {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish() as usize | 1 << 20
}

pub fn picture(slot: usize, source: Source) -> impl IntoElement {
    placed(slot, source, false)
}

pub fn preview(slot: usize, source: Source) -> impl IntoElement {
    placed(slot, source, true)
}

fn placed(slot: usize, source: Source, exact: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| paint(slot, source, exact, bounds, window, cx),
    )
    .size_full()
}

pub fn light(slot: usize, cx: &App) -> Option<Light> {
    let shelf = cx.try_global::<Shelves>()?.0.get(&slot)?;
    shelf.shown.as_ref().map(|shown| shown.light)
}

fn paint(
    slot: usize,
    source: Source,
    exact: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let scale = window.scale_factor();
    let snap = |v: Pixels| (f32::from(v) * scale).round();
    let (left, top) = (snap(bounds.left()), snap(bounds.top()));
    let (wide, high) = (snap(bounds.right()) - left, snap(bounds.bottom()) - top);
    if wide < 1. || high < 1. {
        return;
    }
    let want = Want {
        source,
        wide: wide as u32,
        high: high as u32,
        exact,
    };
    let seen = ask(slot, &want, window, cx);
    let shelves = cx.global::<Shelves>();
    window.with_global_id(("hexart", slot).into(), |id, window| {
        window.with_element_state(id, |_: Option<Rc<_>>, _| ((), seen))
    });
    let own = shelves.0.get(&slot).and_then(|shelf| shelf.shown.as_ref());
    let Some(shown) = own.or_else(|| {
        let mut shown = shelves.0.values().filter_map(|shelf| shelf.shown.as_ref());
        shown.find(|shown| shown.want.source == want.source)
    }) else {
        return;
    };
    let had = &shown.want;
    let place = |left: f32, top: f32, wide: f32, high: f32| {
        Bounds::new(
            point(px(left / scale), px(top / scale)),
            size(px(wide / scale), px(high / scale)),
        )
    };
    let area = place(left, top, wide, high);
    let whole = if (had.wide, had.high) == (want.wide, want.high) {
        area
    } else {
        let grow = (wide / had.wide as f32).max(high / had.high as f32);
        let (w, h) = (had.wide as f32 * grow, had.high as f32 * grow);
        place(left - (w - wide) / 2., top - (h - high) / 2., w, h)
    };
    let image = shown.image.clone();
    let _ = window.paint_image(area, whole, Corners::default(), image, 0, false);
}

fn ask(
    slot: usize,
    want: &Want,
    window: &mut Window,
    cx: &mut App,
) -> Rc<async_channel::Sender<()>> {
    let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
    if let Some(seen) = shelf.seen.upgrade()
        && shelf.want.as_ref() == Some(want)
    {
        return seen;
    }
    let (seen, sight) = async_channel::bounded(1);
    let seen = Rc::new(seen);
    shelf.want = Some(want.clone());
    shelf.work = None;
    shelf.seen = Rc::downgrade(&seen);
    let film = want.film().filter(|_| !want.exact);
    let had = shelf.shown.as_ref().map(|shown| &shown.want);
    let ready = had == Some(want);
    if ready && film.is_none() {
        return seen;
    }
    let resized = had.is_some_and(|had| had.source == want.source);
    let want = want.clone();
    let (screen, view) = ((want.wide, want.high), window.current_view());
    let work = window.spawn(cx, async move |cx| {
        if !ready {
            if resized {
                cx.background_executor().timer(SETTLE).await;
            }
            let asked = want.clone();
            let drawn = cx.background_spawn(async move { draw(&asked) }).await;
            let _ = cx.update(|window, cx| {
                let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
                let new = drawn.map(|(frame, light)| Shown {
                    want,
                    image: Arc::new(RenderImage::new(vec![frame])),
                    light,
                });
                if let Some(old) = std::mem::replace(&mut shelf.shown, new) {
                    cx.drop_image(old.image, Some(window));
                }
                window.refresh();
            });
        }
        if let Some((from, at)) = film {
            play(slot, from, at, screen, view, sight, cx).await;
        }
    });
    let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
    shelf.work = Some(work);
    seen
}

impl Want {
    fn film(&self) -> Option<(Bytes, (f32, f32))> {
        match &self.source {
            Source::Picture {
                bytes: bytes @ Bytes::File(path, _),
                at,
                ..
            } if film::is(path) => Some((bytes.clone(), *at)),
            _ => None,
        }
    }
}

fn start(from: &Bytes, screen: (u32, u32), at: (f32, f32), fps: f32) -> Option<Film> {
    let Bytes::File(path, _) = from else {
        return None;
    };
    let still = open(from)?;
    Film::open(path, (still.width(), still.height()), screen, at, fps)
}

async fn play(
    slot: usize,
    from: Bytes,
    at: (f32, f32),
    screen: (u32, u32),
    view: EntityId,
    sight: async_channel::Receiver<()>,
    cx: &mut AsyncWindowContext,
) {
    let Ok(fps) = cx.update(|_, cx| ink(cx).fps) else {
        return;
    };
    let gap = Duration::from_secs_f32(1. / fps);
    let mut film = None;
    while sight.recv().await.is_ok() {
        let (held, from) = (film.take(), from.clone());
        let read = cx.background_spawn(async move {
            let mut film = match held {
                Some(film) => film,
                None => start(&from, screen, at, fps)?,
            };
            let frame = film.next()?;
            Some((film, frame))
        });
        let Some((held, frame)) = read.await else {
            return;
        };
        film = Some(held);
        cx.background_executor()
            .timer(crate::art::motion::until_next(gap))
            .await;
        let _ = cx.update(|window, cx| {
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            let whole = cx.try_global::<Screen>().map(|screen| screen.whole);
            let shelf = cx.default_global::<Shelves>().0.entry(slot).or_default();
            if let Some(shown) = &mut shelf.shown {
                #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                {
                    let size = shown.image.size(0);
                    if (size.width.0 as u32, size.height.0 as u32) == frame.dimensions() {
                        gpui_wgpu::replace_image(shown.image.id, frame.into_raw());
                        return cx.notify(whole.unwrap_or(view));
                    }
                }
                let new = Arc::new(RenderImage::new(vec![Frame::new(frame)]));
                let old = std::mem::replace(&mut shown.image, new);
                cx.drop_image(old, Some(window));
                cx.notify(view);
            }
        });
    }
}

fn draw(want: &Want) -> Option<(Frame, Light)> {
    let plain = matches!(
        want.source,
        Source::Picture {
            dithered: false,
            ..
        }
    );
    if want.exact && want.wide < SCREEN && !plain {
        let grow = SCREEN.div_ceil(want.wide);
        let whole = Want {
            source: want.source.clone(),
            wide: want.wide * grow,
            high: want.high * grow,
            exact: false,
        };
        let (frame, light) = draw(&whole)?;
        let small = resize(frame.buffer(), want.wide, want.high, FilterType::Triangle);
        return Some((Frame::new(small), light));
    }
    let (wide, high) = (want.wide, want.high);
    let drawn = match &want.source {
        Source::BuiltIn { name, colors, dark } => {
            let mut out = RgbaImage::from_raw(wide, high, plate::draw(name, *colors, wide, high)?)?;
            if !dark {
                dye::on_paper(&mut out);
            }
            out
        }
        Source::Picture {
            bytes,
            dithered,
            at,
        } => {
            let image = open(bytes)?;
            if *dithered {
                let (_, across, down) = plate::grid(wide, high);
                let raw = fill(&image, across, down, *at).into_rgb8().into_raw();
                let apart: Vec<u8> = (0..3)
                    .flat_map(|i| raw[i..].iter().step_by(3).copied())
                    .collect();
                RgbaImage::from_raw(wide, high, plate::dither(&apart, wide, high)?)?
            } else {
                let mut out = fill(&image, wide, high, *at).into_rgba8();
                for pixel in out.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                out
            }
        }
        Source::Drawing(_) => return None,
    };
    let light = measure(&drawn);
    Some((Frame::new(drawn), light))
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(turned);
    Some(if image.width().max(image.height()) > LARGEST {
        image.resize(LARGEST, LARGEST, FilterType::Lanczos3)
    } else {
        image
    })
}

pub fn open(bytes: &Bytes) -> Option<Arc<DynamicImage>> {
    let held = OPENED.lock().ok().and_then(|held| held.clone());
    if let Some((_, image)) = held.filter(|(from, _)| from == bytes) {
        return Some(image);
    }
    let moving = match bytes {
        Bytes::File(path, _) if film::is(path) => film::still(path),
        _ => None,
    };
    let image = Arc::new(match moving {
        Some(image) => image,
        None => decode(&bytes.read()?)?,
    });
    if let Ok(mut held) = OPENED.lock() {
        *held = Some((bytes.clone(), image.clone()));
    }
    Some(image)
}

pub fn shrunk(bytes: &[u8], quality: u8) -> Option<Vec<u8>> {
    jpeg(decode(bytes)?, quality)
}

pub fn jpeg(image: DynamicImage, quality: u8) -> Option<Vec<u8>> {
    let image = DynamicImage::from(image.into_rgb8());
    let mut out = Cursor::new(Vec::new());
    let encoder = JpegEncoder::new_with_quality(&mut out, quality);
    image.write_with_encoder(encoder).ok()?;
    Some(out.into_inner())
}

pub fn sketch(source: &Source, wide: u32, high: u32) -> Option<Vec<u32>> {
    let color = |p: [u8; 3]| p.iter().fold(0, |all, c| all << 8 | u32::from(*c));
    Some(match source {
        Source::BuiltIn { name, colors, .. } => {
            let raw = plate::draw(name, *colors, wide, high)?;
            raw.chunks(4).map(|p| color([p[2], p[1], p[0]])).collect()
        }
        Source::Picture { bytes, .. } => {
            let small = open(bytes)?.thumbnail(wide, high).into_rgb8();
            small.pixels().map(|p| color(p.0)).collect()
        }
        Source::Drawing(_) => return None,
    })
}

fn fill(image: &DynamicImage, wide: u32, high: u32, at: (f32, f32)) -> DynamicImage {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let grow = (wide as f32 / w).max(high as f32 / h);
    let across = (wide as f32 / grow).round().clamp(1., w);
    let down = (high as f32 / grow).round().clamp(1., h);
    let part = image.crop_imm(
        ((w - across) * at.0) as u32,
        ((h - down) * at.1) as u32,
        across as u32,
        down as u32,
    );
    part.resize_exact(wide, high, FilterType::Lanczos3)
}

fn measure(drawn: &RgbaImage) -> Light {
    let (wide, high) = (drawn.width() as usize, drawn.height() as usize);
    let raw = drawn.as_raw();
    let mut blocks: Vec<(f32, u8)> = Vec::new();
    for top in (0..high).step_by(BLOCK) {
        for left in (0..wide).step_by(BLOCK) {
            let (mut sum, mut count) = (0., 0.);
            for y in (top..(top + BLOCK).min(high)).step_by(2) {
                for x in (left..(left + BLOCK).min(wide)).step_by(2) {
                    let p = &raw[(y * wide + x) * 4..];
                    let lit = 0.0722 * f32::from(p[0])
                        + 0.7152 * f32::from(p[1])
                        + 0.2126 * f32::from(p[2]);
                    let solid = f32::from(p[3]) / 255.;
                    sum += lit * solid + 255. * (1. - solid);
                    count += 1.;
                }
            }
            blocks.push((top as f32 / high as f32, (sum / count) as u8));
        }
    }
    let ends = |from: f32, to: f32| {
        let inside = blocks.iter().filter(|b| (from..=to).contains(&b.0));
        let mut all: Vec<u8> = inside.map(|b| b.1).collect();
        all.sort_unstable();
        let pick = |i: usize| all.get(i).map_or(0, |v| u32::from(*v) * 0x010101);
        [
            pick(all.len() * 2 / 100),
            pick((all.len() * 98 / 100).min(all.len().saturating_sub(1))),
        ]
    };
    Light {
        bar: ends(0., 0.06),
        middle: ends(0.4, 0.65),
        all: ends(0., 1.),
    }
}

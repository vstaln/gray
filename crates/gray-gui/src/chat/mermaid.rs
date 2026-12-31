use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use mermaid_rs_renderer::{LayoutConfig, RenderOptions, Theme, render_with_options};

use crate::look::theme::{Ink, ink, px, rgb_of, scale};

const LONGEST: usize = 50 * 1024;
const KEPT: usize = 64;
const WIDEST: f32 = 4096.;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: SharedString,
    colors: [u32; 6],
    dark: bool,
    scale: u32,
}

enum Drawing {
    Pending,
    Drawn(Arc<RenderImage>),
    Failed,
}

#[derive(Default)]
struct Drawings {
    made: HashMap<Key, Drawing>,
    order: VecDeque<Key>,
    open: HashSet<SharedString>,
}

impl Global for Drawings {}

pub struct Part<'a> {
    pub text: &'a str,
    pub diagram: Option<&'a str>,
}

pub fn run(line: &str) -> Option<(&str, &str)> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let run = &line[..line.len() - rest.len()];
    (run.len() >= 3).then_some((run, rest.trim()))
}

pub fn split(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut fence: Option<(&str, usize, usize, bool)> = None;
    let (mut done, mut at) = (0, 0);
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let Some((open, from, body, drawn)) = fence else {
            if let Some((mark, info)) = run(line)
                && !(mark.starts_with('`') && info.contains('`'))
            {
                let drawn = info.split_whitespace().next() == Some("mermaid");
                fence = Some((mark, start, at, drawn));
            }
            continue;
        };
        let bare = line.trim_start_matches(' ');
        let closes = line.len() - bare.len() <= 3
            && run(bare).is_some_and(|(mark, rest)| mark.starts_with(open) && rest.is_empty());
        if !closes {
            continue;
        }
        fence = None;
        if drawn && !text[body..start].trim().is_empty() {
            if !text[done..from].trim().is_empty() {
                parts.push(Part {
                    text: &text[done..from],
                    diagram: None,
                });
            }
            parts.push(Part {
                text: &text[from..at],
                diagram: Some(&text[body..start]),
            });
            done = at;
        }
    }
    if done == 0 || !text[done..].trim().is_empty() {
        parts.push(Part {
            text: &text[done..],
            diagram: None,
        });
    }
    parts
}

fn key(source: &str, ink: &Ink, cx: &App) -> Key {
    let colors = [ink.page, ink.text, ink.mute, ink.code, ink.side, ink.frame];
    Key {
        source: source.to_string().into(),
        colors: colors.map(rgb_of),
        dark: cx.theme().mode.is_dark(),
        scale: scale().to_bits(),
    }
}

fn theme(key: &Key) -> Theme {
    let [page, text, line, raised, side, frame] = key.colors.map(|c| format!("#{c:06x}"));
    let base = match key.dark {
        true => Theme::dark(),
        false => Theme::modern(),
    };
    Theme {
        font_family: "system-ui, sans-serif".into(),
        background: page.clone(),
        primary_color: raised.clone(),
        primary_text_color: text.clone(),
        primary_border_color: line.clone(),
        line_color: line.clone(),
        secondary_color: side.clone(),
        tertiary_color: frame,
        edge_label_background: page,
        cluster_background: side.clone(),
        cluster_border: line.clone(),
        sequence_actor_fill: raised.clone(),
        sequence_actor_border: line.clone(),
        sequence_actor_line: line.clone(),
        sequence_note_fill: raised.clone(),
        sequence_note_border: line.clone(),
        sequence_activation_fill: side,
        sequence_activation_border: line,
        text_color: text.clone(),
        pie_title_text_color: text.clone(),
        pie_legend_text_color: text,
        ..base
    }
}

fn side_of(svg: &str, name: &str) -> Option<f32> {
    let tag = &svg[svg.find("<svg")?..];
    let tag = &tag[..tag.find('>')?];
    let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
    rest.split('"').next()?.parse().ok()
}

fn unbalanced(source: &str) -> bool {
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("%%"));
    let header = lines.next().and_then(|line| line.split_whitespace().next());
    if !matches!(header, Some("flowchart" | "graph")) {
        return false;
    }
    let mut open = Vec::new();
    let (mut quoted, mut labelled, mut last) = (false, false, ' ');
    for c in lines.flat_map(|line| line.chars().chain(['\n'])) {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '|' => labelled = !labelled,
            _ if labelled => {}
            '[' | '(' | '{' => open.push(c),
            '>' if open.is_empty() && (last.is_alphanumeric() || last == '_') => open.push('['),
            ']' | ')' | '}' => {
                let pair = match c {
                    ']' => '[',
                    ')' => '(',
                    _ => '{',
                };
                if open.pop() != Some(pair) {
                    return true;
                }
            }
            _ => {}
        }
        last = c;
    }
    quoted || !open.is_empty()
}

fn draw(key: &Key, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    if unbalanced(&key.source) {
        return None;
    }
    let options = RenderOptions {
        theme: theme(key),
        layout: LayoutConfig::default(),
    };
    let svg = render_with_options(&key.source, options).ok()?;
    let wide = side_of(&svg, "width")?.max(side_of(&svg, "height")?);
    let at = f32::from_bits(key.scale).min(WIDEST / (2. * wide.max(1.)));
    renderer.render_single_frame(svg.as_bytes(), at).ok()
}

fn start(key: Key, cx: &mut App) {
    cx.default_global::<Drawings>()
        .made
        .insert(key.clone(), Drawing::Pending);
    let renderer = cx.svg_renderer();
    let task = cx.background_executor().spawn({
        let key = key.clone();
        async move {
            catch_unwind(AssertUnwindSafe(|| draw(&key, &renderer)))
                .ok()
                .flatten()
        }
    });
    cx.spawn(async move |cx| {
        let image = task.await;
        cx.update(|cx| {
            let drawings = cx.default_global::<Drawings>();
            let drawing = image.map_or(Drawing::Failed, Drawing::Drawn);
            drawings.made.insert(key.clone(), drawing);
            drawings.order.push_back(key);
            let old = (drawings.order.len() > KEPT)
                .then(|| drawings.order.pop_front())
                .flatten()
                .and_then(|old| drawings.made.remove(&old));
            if let Some(Drawing::Drawn(image)) = old {
                cx.drop_image(image, None);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

#[derive(IntoElement)]
pub struct Diagram {
    pub id: SharedString,
    pub source: String,
    pub code: AnyElement,
}

impl RenderOnce for Diagram {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(cx);
        let whole = v_flex().w_full().min_w_0().gap(px(6.));
        if self.source.len() > LONGEST {
            return whole.child(self.code);
        }
        let key = key(&self.source, &ink, cx);
        let drawings = cx.default_global::<Drawings>();
        let open = drawings.open.contains(&self.id);
        let image = match drawings.made.get(&key) {
            Some(Drawing::Drawn(image)) => image.clone(),
            Some(_) => return whole.child(self.code),
            None => {
                start(key, cx);
                return whole.child(self.code);
            }
        };
        let size = image.size(0);
        let across = size.width.0 as f32 / 2.;
        let shape = size.width.0 as f32 / size.height.0 as f32;
        let id = self.id;
        let toggle = div()
            .id(id.clone())
            .flex_none()
            .self_start()
            .cursor_pointer()
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .hover(|s| s.text_color(ink.text))
            .child(match open {
                true => "Hide source",
                false => "Source",
            })
            .on_click(move |_, _, cx| {
                let shown = &mut cx.default_global::<Drawings>().open;
                if !shown.remove(&id) {
                    shown.insert(id.clone());
                }
                cx.refresh_windows();
            });
        let mut frame = div()
            .w_full()
            .max_w(gpui_kit::px(across))
            .max_h(gpui_kit::px(across / shape))
            .child(img(image).size_full());
        frame.style().aspect_ratio = Some(shape);
        let whole = whole.child(frame).child(toggle);
        match open {
            true => whole.child(self.code),
            false => whole,
        }
    }
}

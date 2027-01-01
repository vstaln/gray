use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::base::{SelectableText, TextViewMotion, TextViewStyle};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::{Diff, DiffChangeIndicator};
use gpui_kit::component::input::{Input, MoveDown, MoveLeft, MoveRight, MoveUp, Textarea};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconNamed, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::leaves::SEARCH;
use crate::motion::{self, risen};
use crate::remote;
use crate::snooze;
use crate::theme::{px, scale};
use crate::worktree;
use serde_json::{Value, json};

use crate::actions;
use crate::app::{
    self, Act, Conv, Gray, Kinds, MIXED, NARROW, NO_MODEL, PANE, Prompt, RECENT, ROWS_SHOWN,
    Resend, SIDEBAR, Side, TIGHT, effort_name, folder_name, home, sidebar_width,
};
use crate::aside;
use crate::brands;
use crate::browser;
use crate::connect::OFFERS;
use crate::dither::{Dial, Paint, between, dial};
use crate::files::Shown;
use crate::find;
use crate::flash;
use crate::follow::Relay;
use crate::grid::Way;
use crate::icons::GIcon;
use crate::lens;
use crate::math;
use crate::mermaid;
use crate::model::{
    self, Item, Kind, Level, Offer, Picture, READS, Report, Row, SEARCHES, Tally, Tool, ago,
    text_of, took,
};
use crate::named;
use crate::pages;
use crate::plugins::{self, Owner};
use crate::prefs::{self, AROUND, GAP, MESSAGE_BOX, PANE as TABS};
use crate::shell::Verb;
use crate::studio::WIDE;
use crate::subagents::Subagent;
use crate::terminal::TermEdge;
use crate::theme::{Ink, hex, ink};
use crate::usage::tokens;
use crate::views::{self, Place};

fn follow_link(
    url: &SharedString,
    base: &Path,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let picture = url.strip_prefix("picture:").map(SharedString::from);
    let url = picture.as_ref().unwrap_or(url);
    let file = named::link(url, base);
    if event.is_right_click() {
        return named::ask(file.as_ref().unwrap_or(url), window, cx);
    }
    let web = url.starts_with("https://") || url.starts_with("http://");
    if picture.is_some() && !web {
        let large = format!("enlarge:{}", local(url, base).display());
        return window.dispatch_action(Box::new(app::Run(large.into())), cx);
    }
    if let Some(order) = file {
        return window.dispatch_action(Box::new(app::Run(order)), cx);
    }
    match web || browser::local(url) {
        true => window.dispatch_action(Box::new(app::Run(format!("visit:{url}").into())), cx),
        false => cx.open_url(url),
    }
}

fn located(url: &str, base: &Path) -> ImageSource {
    if url.starts_with("http://") || url.starts_with("https://") {
        return SharedUri::from(url.to_string()).into();
    }
    local(url, base).into()
}

fn local(url: &str, base: &Path) -> PathBuf {
    let plain = url.strip_prefix("file://").unwrap_or(url);
    let mut bytes = Vec::with_capacity(plain.len());
    let mut rest = plain.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        match code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    base.join(String::from_utf8_lossy(&bytes).as_ref())
}

pub fn markdown(id: impl Into<ElementId>, text: &str, cx: &App) -> Div {
    prose(id, text, ink(cx).text, None, cx)
}

pub fn reply(id: impl Into<ElementId>, text: &str, cwd: &Path, cx: &App) -> Div {
    prose(id, text, ink(cx).text, Some(cwd), cx)
}

fn reading(ink: &Ink, cx: &App) -> TextViewStyle {
    let theme = cx.theme();
    TextViewStyle::default()
        .with_foreground(ink.text)
        .with_muted_foreground(ink.mute)
        .with_link(theme.link)
        .with_selection(theme.selection)
        .with_code_background(ink.code)
        .with_border(ink.rule)
        .with_table_head(
            StyleRefinement::default()
                .bg(theme.table_head)
                .text_color(theme.table_head_foreground),
        )
        .with_inline_code(HighlightStyle {
            background_color: Some(theme.accent),
            ..Default::default()
        })
        .with_dark(theme.mode.is_dark())
}

fn settling(moves: bool) -> TextViewMotion {
    match moves {
        true => TextViewMotion::default()
            .with_stream_fade(Duration::from_millis(360))
            .with_stream_fade_stagger(Duration::from_millis(24)),
        false => TextViewMotion::default(),
    }
}

fn prose(id: impl Into<ElementId>, text: &str, color: Hsla, cwd: Option<&Path>, cx: &App) -> Div {
    let drawn = cwd.is_some();
    let base = cwd.unwrap_or(Path::new("")).to_path_buf();
    let ink = ink(cx);
    let heads = [20., 18., 16., 15.].map(|size| ink.size(size));
    let code = StyleRefinement::default()
        .bg(ink.code)
        .border(ink.edge)
        .border_color(ink.line)
        .rounded(ink.round)
        .p(px(14.))
        .text_size(ink.mono_size)
        .line_height(ink.mono_size * 1.6);
    let table = StyleRefinement::default()
        .bg(ink.page)
        .rounded(ink.round)
        .border(ink.edge);
    let head = StyleRefinement::default()
        .bg(ink.page)
        .text_color(ink.mute)
        .text_size(ink.size(12.5));
    let mut cell = StyleRefinement::default().py(ink.gap(5.));
    if ink.edge.is_zero() {
        cell = cell.border_color(transparent_black());
    }
    let style = reading(&ink, cx)
        .with_paragraph_gap(rems(1.))
        .with_image_room(gpui_kit::size(px(ink.pictures.0), px(ink.pictures.1)))
        .with_heading(move |level| {
            let size = heads[usize::from(level.clamp(1, 4)) - 1];
            StyleRefinement::default().text_size(size)
        })
        .with_code_block(code)
        .with_table_head(head)
        .with_table_cell(cell);
    let text_size = ink.size(14.);
    let (mute, small) = (ink.mute, ink.size(12.));
    let id = id.into();
    let spaced = match drawn {
        true => apart(text),
        false => text.into(),
    };
    let maths = math::marked(&spaced);
    let text = match drawn {
        true => named::marked(&maths, &base),
        false => maths.as_ref().into(),
    };
    let views = pieces(&text, true)
        .into_iter()
        .flat_map(|piece| match drawn {
            true => mermaid::split(piece),
            false => vec![mermaid::Part {
                text: piece,
                diagram: None,
            }],
        })
        .enumerate()
        .map(|(n, part)| {
            let piece = part.text;
            let table = match table_width(piece, text_size, cx) {
                Some(width) => table.clone().max_w(width),
                None => table.clone(),
            };
            let code = find::text(&id, n, piece.to_string(), cx)
                .motion(settling(ink.moves))
                .style(style.clone().with_table(table))
                .on_link_click({
                    let base = base.clone();
                    move |url, event, window, cx| follow_link(url, &base, event, window, cx)
                })
                .markdown_extensions(named::extensions(drawn.then_some(base.as_path())))
                .image_source({
                    let base = base.clone();
                    move |url| located(url, &base)
                })
                .code_block_actions(move |block, _, _| {
                    let code = block.code();
                    h_flex()
                        .gap(px(4.))
                        .text_size(small)
                        .text_color(mute)
                        .children(block.lang())
                        .child(
                            div()
                                .invisible()
                                .group_hover("prose", |s| s.visible())
                                .child(
                                    Button::new("copy")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(GIcon::Copy).text_color(mute))
                                        .tooltip("Copy")
                                        .on_click(move |_, _, cx| {
                                            flash::copy(code.to_string(), cx)
                                        }),
                                ),
                        )
                })
                .text_color(color)
                .selectable(true);
            match part.diagram.filter(|_| !find::sought(piece, cx)) {
                Some(source) => mermaid::Diagram {
                    id: format!("{id}/{n}").into(),
                    source: source.to_string(),
                    code: code.into_any_element(),
                }
                .into_any_element(),
                None => code.into_any_element(),
            }
        });
    v_flex().group("prose").w_full().min_w_0().child(
        v_flex()
            .id(id.clone())
            .w_full()
            .gap(rems(1.))
            .children(views),
    )
}

fn cells(row: &str) -> Vec<String> {
    let row = row.trim();
    let row = row.strip_prefix('|').unwrap_or(row);
    let row = row.strip_suffix('|').unwrap_or(row);
    let mut out = vec![String::new()];
    let mut letters = row.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '\\' if letters.peek() == Some(&'|') => {
                letters.next();
                out.last_mut().unwrap().push('|');
            }
            '|' => out.push(String::new()),
            '*' | '`' => {}
            ']' if letters.peek() == Some(&'(') => {
                letters.by_ref().find(|c| *c == ')');
            }
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}

fn table_width(text: &str, size: Pixels, cx: &App) -> Option<Pixels> {
    thread_local! {
        static WIDTHS: RefCell<HashMap<(u64, usize, u32), Option<Pixels>>> = Default::default();
    }
    if !text.contains('|') {
        return None;
    }
    let family = &cx.theme().font_family;
    let mut hasher = DefaultHasher::new();
    (text, family).hash(&mut hasher);
    let key = (hasher.finish(), text.len(), f32::from(size).to_bits());
    if let Some(width) = WIDTHS.with_borrow(|widths| widths.get(&key).copied()) {
        return width;
    }
    let width = measured_table(text, size, cx);
    WIDTHS.with_borrow_mut(|widths| {
        if widths.len() > 512 {
            widths.clear();
        }
        widths.insert(key, width);
    });
    width
}

fn measured_table(text: &str, size: Pixels, cx: &App) -> Option<Pixels> {
    let ruled = |line: &str| {
        line.contains('|') && line.contains('-') && line.trim().chars().all(|c| "|:- ".contains(c))
    };
    let lines: Vec<&str> = text.lines().collect();
    let system = cx.text_system();
    let face = system.resolve_font(&font(cx.theme().font_family.clone()));
    let wide = |cell: &String| -> f32 {
        let letter = |c: char| match system.advance(face, size, c) {
            Ok(step) if f32::from(step.width) > 0. => f32::from(step.width),
            _ => f32::from(size) * 1.4,
        };
        cell.trim().chars().map(letter).sum()
    };
    let mut widest: Option<f32> = None;
    for at in (1..lines.len()).filter(|at| ruled(lines[*at]) && lines[at - 1].contains('|')) {
        let rows = lines[at + 1..].iter().take_while(|l| l.contains('|'));
        let mut columns: Vec<f32> = Vec::new();
        for row in [&lines[at - 1]].into_iter().chain(rows) {
            for (i, cell) in cells(row).iter().enumerate() {
                if i == columns.len() {
                    columns.push(0.);
                }
                columns[i] = columns[i].max(wide(cell));
            }
        }
        let room = columns
            .iter()
            .map(|w| w * 1.06 + f32::from(px(48.)))
            .sum::<f32>();
        widest = Some(widest.unwrap_or_default().max(room));
    }
    widest.map(gpui_kit::px)
}

const SPARE: f32 = 48.;
const PIECE: usize = 3500;

fn fenced<'a>(fence: Option<&'a str>, bare: &'a str) -> Option<&'a str> {
    let mark = ['`', '~'].into_iter().find_map(|c| {
        let run = bare.len() - bare.trim_start_matches(c).len();
        (run >= 3).then(|| &bare[..run])
    });
    match (fence, mark) {
        (None, mark) => mark,
        (Some(open), Some(mark)) if mark.starts_with(open) && mark == bare => None,
        (open, _) => open,
    }
}

fn apart(text: &str) -> Cow<'_, str> {
    if !text.contains("![") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut fence: Option<&str> = None;
    let (mut blank, mut pictured) = (true, false);
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        let picture = fence.is_none() && bare.starts_with("![") && bare.ends_with(')');
        if !blank && !bare.is_empty() && (picture || pictured) {
            out.push('\n');
        }
        out.push_str(line);
        fence = fenced(fence, bare);
        (blank, pictured) = (bare.is_empty(), picture);
    }
    out.into()
}

fn pieces(text: &str, markdown: bool) -> Vec<&str> {
    let (mut out, mut start, mut safe, mut at) = (vec![], 0, 0, 0);
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        if at + line.len() - start > PIECE && safe > start {
            out.push(&text[start..safe]);
            start = safe;
        }
        let bare = line.trim();
        at += line.len();
        if markdown {
            fence = fenced(fence, bare);
        }
        if !markdown || fence.is_none() && bare.is_empty() {
            safe = at;
        }
    }
    out.push(&text[start..]);
    out
}

const CARD: &str = "\u{203b} ";

fn card(id: ElementId, text: &str, ink: &Ink, cx: &App) -> Div {
    let said = &text[CARD.len()..];
    let (title, body) = said.split_once('\n').unwrap_or((said, ""));
    let body: Vec<&str> = body
        .lines()
        .map(|l| l.strip_prefix("  ").unwrap_or(l))
        .collect();
    v_flex()
        .gap(ink.gap(4.))
        .text_size(ink.size(14.))
        .line_height(ink.size(22.))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_string()),
        )
        .child(prose(id, &body.join("\n"), ink.mute, None, cx))
}

fn diff_view(text: &str, ink: &Ink) -> Div {
    let rows = text.lines().map(|line| {
        let (fg, bg) = if line.starts_with('+') && !line.starts_with("+++") {
            (ink.add, Some(ink.add.opacity(0.10)))
        } else if line.starts_with('-') && !line.starts_with("---") {
            (ink.del, Some(ink.del.opacity(0.10)))
        } else if line.starts_with("@@") {
            (ink.mute, None)
        } else {
            (ink.text, None)
        };
        div()
            .w_full()
            .px(px(14.))
            .font_family(ink.mono.clone())
            .text_size(ink.mono_size)
            .line_height(ink.mono_size * 1.55)
            .text_color(fg)
            .when_some(bg, |s, bg| s.bg(bg))
            .child(if line.is_empty() {
                " ".to_string()
            } else {
                line.to_string()
            })
    });
    v_flex().w_full().py(px(6.)).children(rows)
}

pub(crate) fn verbatim(
    id: impl Into<ElementId>,
    language: &str,
    text: &str,
    cx: &App,
) -> Stateful<Div> {
    let ink = ink(cx);
    let longest = text
        .lines()
        .map(|l| l.trim_start())
        .map(|l| l.len() - l.trim_start_matches('`').len())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let plain = StyleRefinement::default()
        .bg(transparent_black())
        .border_0()
        .p_0()
        .text_size(ink.mono_size)
        .line_height(ink.mono_size * 1.6);
    let style = reading(&ink, cx)
        .with_paragraph_gap(rems(0.))
        .with_code_block(plain);
    let id = id.into();
    let views = pieces(text.trim_end(), false)
        .into_iter()
        .enumerate()
        .map(|(n, piece)| {
            let piece = piece.strip_suffix('\n').unwrap_or(piece);
            let fenced = format!("{fence}{language}\n{piece}\n{fence}");
            find::text(&id, n, fenced, cx)
                .style(style.clone())
                .code_block_actions(|_, _, _| Empty)
                .selectable(true)
        });
    v_flex().id(id.clone()).w_full().children(views)
}

const INPUT_ROWS: usize = 8;
const OUTPUT_ROWS: usize = 16;
const ROW_CHARS: usize = 110;
pub const TITLED: usize = 80;

fn rows_of(line: &str) -> usize {
    line.chars().count().div_ceil(ROW_CHARS).max(1)
}

pub(crate) fn shown(tool: &Tool) -> &str {
    match tool.patched() {
        true => starting(tool.said(), OUTPUT_ROWS),
        false => ending(tool.said()),
    }
}

pub(crate) fn opening(text: &str) -> &str {
    starting(text, INPUT_ROWS)
}

fn starting(text: &str, rows: usize) -> &str {
    let (mut end, mut left) = (0, rows);
    for line in text.split_inclusive('\n') {
        let rows = rows_of(line.trim_end());
        if rows > left {
            if end == 0 {
                let cut = line.char_indices().nth(left * ROW_CHARS);
                end = cut.map_or(line.len(), |(at, _)| at);
            }
            break;
        }
        end += line.len();
        left -= rows;
    }
    &text[..end]
}

pub(crate) fn ending(text: &str) -> &str {
    let (mut start, mut left) = (text.len(), OUTPUT_ROWS);
    for line in text.split_inclusive('\n').rev() {
        let rows = rows_of(line.trim_end());
        if rows > left {
            if start == text.len() {
                let cut = line.char_indices().nth_back(left * ROW_CHARS - 1);
                start -= cut.map_or(line.len(), |(at, _)| line.len() - at);
            }
            break;
        }
        start -= line.len();
        left -= rows;
    }
    &text[start..]
}

pub fn first_line(text: &str) -> String {
    text.lines()
        .map(|l| l.trim().trim_matches(['*', '#', '`']).trim())
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .chars()
        .take(240)
        .collect()
}

pub(crate) fn faulted(said: String, ink: &Ink) -> Div {
    div().flex_none().text_color(ink.del).child(said)
}

fn timed(said: String, ink: &Ink) -> Div {
    div()
        .flex_none()
        .text_color(ink.mute.opacity(0.7))
        .child(said)
}

fn ruled(said: impl Into<SharedString>, ink: &Ink) -> AnyElement {
    let line = || div().flex_1().h(px(1.)).bg(ink.line);
    h_flex()
        .w_full()
        .py(px(8.))
        .gap(px(12.))
        .text_size(ink.size(13.))
        .text_color(ink.mute)
        .child(line())
        .child(div().flex_none().child(said.into()))
        .child(line())
        .into_any_element()
}

fn stop(stop: &model::Stop, ink: &Ink) -> Div {
    let brand = brands::serving(&stop.model, &stop.name, &stop.provider);
    h_flex()
        .flex_none()
        .gap(px(6.))
        .child(brands::logo(brand, 13., ink))
        .child(stop.name.clone())
}

fn paced(at: &model::Stop, ink: &Ink) -> Div {
    let level = Some(at.level.clone()).filter(|level| !level.is_empty());
    stop(at, ink).children(level.map(|level| div().text_color(ink.mute).child(level)))
}

fn word(text: &str, size: Pixels, cx: &App) -> f32 {
    thread_local! {
        static WIDTHS: RefCell<HashMap<(u64, u32), f32>> = Default::default();
    }
    let family = &cx.theme().font_family;
    let mut hasher = DefaultHasher::new();
    (text, family).hash(&mut hasher);
    let key = (hasher.finish(), f32::from(size).to_bits());
    if let Some(width) = WIDTHS.with_borrow(|widths| widths.get(&key).copied()) {
        return width;
    }
    let system = cx.text_system();
    let face = system.resolve_font(&font(cx.theme().font_family.clone()));
    let width: f32 = text
        .chars()
        .map(|c| match system.advance(face, size, c) {
            Ok(step) if f32::from(step.width) > 0. => f32::from(step.width),
            _ => f32::from(size) * 1.4,
        })
        .sum();
    WIDTHS.with_borrow_mut(|widths| {
        if widths.len() > 512 {
            widths.clear();
        }
        widths.insert(key, width);
    });
    width
}

fn spanned(at: &model::Stop, size: Pixels, cx: &App) -> f32 {
    let level = match at.level.is_empty() {
        true => 0.,
        false => 6. + word(&at.level, size, cx),
    };
    13. + 6. + word(&at.name, size, cx) + level
}

fn switched(moved: &model::Moved, room: f32, ink: &Ink, cx: &App) -> AnyElement {
    let line = || div().flex_1().min_w(px(12.)).h(px(1.)).bg(ink.line);
    let size = ink.size(13.);
    let arrow = word("→", size, cx);
    let sides = match moved.path.split_last() {
        Some((now, [.., was])) if was.tuned(now) => {
            let width = 13.
                + 6.
                + word(&now.name, size, cx)
                + 10.
                + word(was.pace(), size, cx)
                + 10.
                + arrow
                + 10.
                + word(now.pace(), size, cx);
            let from = h_flex()
                .gap(px(10.))
                .child(stop(now, ink))
                .child(was.pace().to_string())
                .into_any_element();
            let to = div()
                .text_color(ink.text)
                .child(now.pace().to_string())
                .into_any_element();
            Some((from, to, width))
        }
        Some((now, from)) if !from.is_empty() => {
            let shown = &from[from.len().saturating_sub(3)..];
            let width = shown.iter().map(|s| spanned(s, size, cx)).sum::<f32>()
                + 10. * (shown.len() - 1) as f32
                + 10.
                + arrow
                + 10.
                + spanned(now, size, cx);
            let from = h_flex()
                .flex_wrap()
                .gap(px(10.))
                .children(shown.iter().map(|s| paced(s, ink)))
                .into_any_element();
            let to = paced(now, ink).text_color(ink.text).into_any_element();
            Some((from, to, width))
        }
        _ => None,
    };
    let moved_row = match sides {
        Some((from, to, width)) if width > room => v_flex()
            .items_center()
            .gap(px(6.))
            .child(from)
            .child("↓")
            .child(to)
            .into_any_element(),
        Some((from, to, _)) => h_flex()
            .flex_wrap()
            .justify_center()
            .gap(px(10.))
            .child(from)
            .child("→")
            .child(to)
            .into_any_element(),
        None => moved.said.clone().into_any_element(),
    };
    h_flex()
        .w_full()
        .pt(px(4.))
        .pb(px(18.))
        .gap(px(12.))
        .text_size(ink.size(13.))
        .text_color(ink.mute)
        .child(line())
        .child(
            v_flex()
                .min_w_0()
                .items_center()
                .text_center()
                .child(moved_row)
                .when(moved.cold > 0., |s| {
                    s.child(div().text_color(ink.warn).child(format!(
                        "Up to {} tokens may need to be sent again",
                        tokens(moved.cold)
                    )))
                }),
        )
        .child(line())
        .into_any_element()
}

fn verb_icon(verb: Verb) -> GIcon {
    match verb {
        Verb::View => GIcon::File,
        Verb::List => GIcon::Folder,
        Verb::Search => GIcon::Search,
        Verb::Edit | Verb::Write => GIcon::Compose,
        Verb::Delete => GIcon::Minus,
        Verb::Fetch => GIcon::ExternalLink,
        Verb::Commit => GIcon::Check,
        Verb::Wait => GIcon::Clock,
        Verb::Run => GIcon::SquareTerminal,
        Verb::Named(SEARCHES) => GIcon::Search,
        Verb::Named(READS) => GIcon::ExternalLink,
        Verb::Named(_) => GIcon::Plug,
    }
}

fn file_badge(about: &str, ink: &Ink) -> Option<AnyElement> {
    let name = about.split_whitespace().next()?;
    let name = name.trim_matches(['\'', '"', ',', ';', ':', '(', ')']);
    let (brand, color) = brands::file(name)?;
    let drawn = brands::mark(brands::path(brand), 14., ink).text_color(color);
    Some(drawn.into_any_element())
}

fn mentioned_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            let raw = &text[start..end];
            let clean = raw.trim_end_matches([',', ';', ')', ']', ':', '.']);
            if !clean.is_empty()
                && (clean.contains('/') || clean.contains('.'))
                && !clean.starts_with("http")
                && !out.iter().any(|s| s == clean)
            {
                out.push(clean.to_string());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn tool_brand(tool: &Tool) -> Option<&'static str> {
    if let Some(rest) = tool.name.strip_prefix("mcp__") {
        return brands::server(rest.split("__").next()?).or(Some("mcp"));
    }
    if !tool.shell() {
        return None;
    }
    let command = tool.subject();
    command
        .split(['\n', ';', '&', '|'])
        .filter_map(|part| part.trim().strip_prefix("kit "))
        .find_map(|rest| brands::connected(rest.split_whitespace().next()?))
}

pub(crate) fn line_glyph(verb: Option<Verb>, title: &str, about: &str, ink: &Ink) -> AnyElement {
    let plain = |icon: GIcon| Icon::new(icon).size(px(14.)).into_any_element();
    let Some(verb) = verb else {
        return plain(GIcon::Plug);
    };
    if matches!(verb, Verb::View | Verb::Edit | Verb::Write | Verb::Delete) {
        return file_badge(about, ink).unwrap_or_else(|| plain(verb_icon(verb)));
    }
    if !matches!(verb, Verb::Named(_)) {
        return plain(verb_icon(verb));
    }
    let named = title.split(' ').next().unwrap_or_default().to_lowercase();
    let logo = |brand| {
        brands::mark(brands::path(brand), 14., ink)
            .text_color(ink.mute)
            .into_any_element()
    };
    if let Some(brand) = brands::server(&named) {
        return logo(brand);
    }
    let known = title.split(' ').find_map(|word| {
        Some(match word.to_lowercase().as_str() {
            "browser" | "web" => GIcon::Globe,
            "chat" | "chats" | "comms" | "session" | "sessions" => GIcon::Message,
            "db" => GIcon::Database,
            "desktop" | "device" => GIcon::Eye,
            "goal" => GIcon::Target,
            "life" => GIcon::Tasks,
            "loop" => GIcon::Refresh,
            "memory" | "skill" | "skills" => GIcon::Book,
            "monitor" | "schedule" => GIcon::Clock,
            "sidekick" | "subagent" | "subagents" => GIcon::Subagents,
            "plugin" | "plugins" | "tool" | "tools" => GIcon::Plug,
            "output" => GIcon::Search,
            "voice" => GIcon::Voice,
            _ => return None,
        })
    });
    if let Some(icon) = known {
        return plain(icon);
    }
    plain(match named.as_str() {
        "mcp" => return logo("mcp"),
        "gray" => return logo("gray"),
        name => match brands::connected(name) {
            Some(brand) => return logo(brand),
            None => verb_icon(verb),
        },
    })
}

pub(crate) fn tool_icon(tool: &Tool) -> GIcon {
    if let Some(verb) = tool.verb() {
        return verb_icon(verb);
    }
    let name = tool.name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["bash", "shell", "exec"]) {
        GIcon::SquareTerminal
    } else if has(&["edit", "write", "patch"]) {
        GIcon::FileText
    } else if has(&["search", "grep", "glob", "find"]) {
        GIcon::Search
    } else if has(&["fetch", "web", "browser", "url"]) {
        GIcon::ExternalLink
    } else if has(&["read", "file", "view"]) {
        GIcon::File
    } else if has(&["agent", "task"]) {
        GIcon::Bot
    } else {
        GIcon::Plug
    }
}

pub fn spinner(color: Hsla) -> impl IntoElement {
    let at = ease_in_out(motion::phase(Duration::from_millis(800)));
    div().child(motion::beating()).child(
        Icon::new(GIcon::Working)
            .with_size(px(14.))
            .text_color(color)
            .transform(Transformation::rotate(percentage(at))),
    )
}

fn swept(said: String, ink: &Ink) -> AnyElement {
    let long = said.chars().count().max(1) as f32;
    let light = (motion::phase(Duration::from_millis(2400)) / 0.7).min(1.) * 1.6 - 0.3;
    let runs = said.char_indices().enumerate().map(|(i, (from, letter))| {
        let away = ((i as f32 + 0.5) / long - light).abs();
        let lit = (1. - away / 0.28).max(0.);
        let style = HighlightStyle {
            color: Some(between(ink.mute, ink.text, lit)),
            ..Default::default()
        };
        (from..from + letter.len_utf8(), style)
    });
    div()
        .child(motion::beating())
        .child(StyledText::new(said.clone()).with_highlights(runs))
        .into_any_element()
}

fn fade(color: Hsla) -> Background {
    linear_gradient(
        90.,
        linear_color_stop(color.opacity(0.), 0.),
        linear_color_stop(color, 0.9),
    )
}

fn faded(text: AnyElement, rest: Hsla, hover: Hsla, group: &'static str) -> Div {
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(text)
        .child(
            div()
                .absolute()
                .top_0()
                .right(px(-2.))
                .h_full()
                .w(px(34.))
                .bg(fade(rest))
                .group_hover(group, move |s| s.bg(fade(hover))),
        )
}

pub fn whole_only(high: Pixels) -> Div {
    h_flex()
        .min_w_0()
        .h(high)
        .flex_wrap()
        .content_start()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(div().w_0().h_full())
}

fn pressable(icon: GIcon, on: bool, ink: &Ink) -> Div {
    let (ground, mark) = match on {
        true => (ink.text, ink.page),
        false => (ink.pick, ink.mute),
    };
    div()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(ink.round)
        .bg(ground)
        .when(on, |s| s.hover(|s| s.bg(ground.opacity(0.85))))
        .child(Icon::new(icon).size(px(17.)).text_color(mark))
}

pub fn address(url: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    if cx.has_global::<named::Asking>() {
        return cx.new(|_| EmptyView).into();
    }
    whole(url.to_string())(window, cx)
}

pub fn whole(title: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| {
        let title = title.clone();
        Tooltip::element(move |_, _| div().max_w(px(480.)).child(title.clone())).build(window, cx)
    }
}

#[derive(Clone)]
struct SidebarEdge;

#[derive(Clone)]
struct PaneEdge;

#[derive(Clone)]
pub struct Carried {
    pub key: Option<usize>,
    pub session: Option<String>,
    pub title: String,
}

pub struct Ghost(String);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        div()
            .max_w(px(220.))
            .px(px(12.))
            .py(px(6.))
            .truncate()
            .rounded(ink.round)
            .bg(ink.pick)
            .text_color(ink.text)
            .text_size(ink.size(14.))
            .font_family(cx.theme().font_family.clone())
            .child(self.0.clone())
    }
}

pub fn lift(
    me: WeakEntity<Gray>,
) -> impl Fn(&Carried, Point<Pixels>, &mut Window, &mut App) -> Entity<Ghost> {
    move |carried, _, _, cx| {
        me.update(cx, |this, cx| {
            this.carrying = true;
            cx.notify();
        })
        .ok();
        let title = carried.title.clone();
        cx.new(|_| Ghost(title))
    }
}

pub fn lane_row(
    id: impl Into<ElementId>,
    here: bool,
    logo: AnyElement,
    name: String,
    ink: &Ink,
) -> Stateful<Div> {
    h_flex()
        .gap(px(9.))
        .id(id)
        .flex_none()
        .h(ink.row(34.))
        .px(px(10.))
        .rounded(ink.round)
        .cursor_pointer()
        .text_color(if here { ink.text } else { ink.mute })
        .when(here, |s| s.bg(ink.pick))
        .when(!here, |s| s.hover(|s| s.bg(ink.hover)))
        .child(logo)
        .child(div().flex_1().min_w_0().truncate().child(name))
}

pub fn lanes_column(ink: &Ink) -> Stateful<Div> {
    v_flex()
        .id("lanes")
        .flex_none()
        .w(px(170.))
        .h_full()
        .p(px(8.))
        .overflow_y_scroll()
        .bg(ink.code)
}

const HEADS_UP: &str = "Heads up";
const CACHE_MISS: &str = "Cache miss";

fn counted(id: ElementId, tally: &Tally, ink: &Ink) -> Stateful<Div> {
    let said = tally.said();
    h_flex()
        .id(id)
        .min_w_0()
        .overflow_hidden()
        .gap(px(12.))
        .text_size(ink.size(13.))
        .children(tally.parts().into_iter().map(|(icon, n, _)| {
            h_flex()
                .flex_none()
                .gap(px(5.))
                .child(Icon::new(icon).size(px(13.)))
                .child(n.to_string())
        }))
        .tooltip(whole(said))
}

impl Gray {
    fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.arrange();
        let ink = ink(cx);
        let left = self.prefs.sidebar_left();
        let mut nav = v_flex()
            .flex_none()
            .px(px(8.))
            .pb(ink.gap(8.))
            .gap(ink.gap(1.));
        let items = self.prefs.items();
        for item in items.clone() {
            let from = pages::find(&item)
                .map(|p| p.plugin)
                .filter(|p| !p.is_empty());
            let less: Vec<String> = items.iter().filter(|i| **i != item).cloned().collect();
            let hide = Act::Set(vec!["sidebar", "items"], Some(json!(less)));
            let remove = hide.clone();
            let minus = SharedString::from(format!("remove-{item}"));
            let row = match views::find(&item, Place::Sidebar) {
                Some(view) => {
                    let on = self.settings.is_none();
                    let on = match view.id {
                        "inbox" => on && self.home && self.pages.open.is_none(),
                        "main" => on && !self.home && self.main_at(0),
                        "new" => on && !self.home && self.conv_at(0).blank() && !self.main_at(0),
                        "plugins" => self.settings == Some(app::Tab::Plugins),
                        "search" => self.searching(),
                        _ => false,
                    };
                    self.nav(view.title.into(), view.icon, on, view.open(), cx)
                }
                None if pages::find(&item).is_some() => {
                    let Some(page) = pages::find(&item) else {
                        continue;
                    };
                    let on = self.page_open(&item);
                    let badge = self.page_badge(&item);
                    self.nav(page.title, page.icon, on, Act::Page(item), cx)
                        .children(badge.map(|n| {
                            div()
                                .ml_auto()
                                .flex_none()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(n.to_string())
                        }))
                }
                None => {
                    let act = Act::Slash(item.trim_start_matches('/').into());
                    self.nav(item, GIcon::SquareTerminal, false, act, cx)
                }
            };
            let row = row.group("nav").child(
                div()
                    .ml_auto()
                    .flex_none()
                    .invisible()
                    .group_hover("nav", |s| s.visible())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new(minus)
                            .ghost()
                            .size(px(22.))
                            .p_0()
                            .child(Icon::new(GIcon::Minus).size(px(14.)).text_color(ink.mute))
                            .tooltip("Remove from sidebar")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.act(remove.clone(), window, cx)
                            })),
                    ),
            );
            let me = cx.weak_entity();
            let row = row.context_menu(move |menu, _, _| {
                let menu = match &from {
                    Some(plugin) => menu.label(format!("From the {plugin} plugin")),
                    None => menu,
                };
                menu.item(choice(&me, "Hide from sidebar", hide.clone()))
                    .item(choice(&me, "Arrange sidebar", Act::Tab(app::Tab::Layout)))
            });
            nav = nav.child(row);
        }
        let nav = nav.child(self.nav_add(items, cx));
        v_flex()
            .relative()
            .w(px(self.sidebar_width))
            .h_full()
            .flex_none()
            .bg(ink.side)
            .when(left, |s| s.border_r(ink.edge))
            .when(!left, |s| s.border_l(ink.edge))
            .border_color(ink.line)
            .child(
                h_flex()
                    .h(ink.row(40.))
                    .flex_none()
                    .pl(px(18.))
                    .pr(px(12.))
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .id("home-mark")
                            .gap(px(9.))
                            .when(self.prefs.shows("inbox") && !self.inbox().is_empty(), |s| {
                                s.cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.act(Act::Home, window, cx)
                                    }))
                            })
                            .child(
                                svg()
                                    .path("icons/gray-logo.svg")
                                    .size(px(20.))
                                    .flex_none()
                                    .text_color(ink.text),
                            )
                            .child(
                                div()
                                    .text_size(ink.size(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Gray"),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        self.icon_button("back", GIcon::ChevronLeft, "Back", Act::Go(-1), cx)
                            .disabled(self.onward(-1).is_none()),
                    )
                    .child(
                        self.icon_button("forward", GIcon::ChevronRight, "Forward", Act::Go(1), cx)
                            .disabled(self.onward(1).is_none()),
                    )
                    .child(self.icon_button(
                        "hide",
                        GIcon::PanelLeft,
                        "Hide sidebar",
                        Act::Sidebar,
                        cx,
                    )),
            )
            .child(nav)
            .child(self.chats_head(cx))
            .child(
                div().flex_1().min_h_0().child(
                    list(
                        self.side_list.clone(),
                        cx.processor(|this, ix: usize, _, cx| {
                            if ix + 1 == this.side.len() {
                                this.load_older(cx);
                            }
                            this.side_row(ix, cx)
                        }),
                    )
                    .size_full(),
                ),
            )
            .child(self.page_beside(cx))
            .child(self.tree_view(cx))
            .child(
                div()
                    .flex_none()
                    .p(px(8.))
                    .border_t(ink.edge)
                    .border_color(ink.line)
                    .child(self.nav(
                        "Settings".into(),
                        GIcon::Settings,
                        self.settings.is_some_and(|tab| tab != app::Tab::Plugins),
                        Act::Settings,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("sidebar-edge")
                    .absolute()
                    .top_0()
                    .when(left, |s| s.right(px(-3.)))
                    .when(!left, |s| s.left(px(-3.)))
                    .w(px(6.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
                    .on_click(cx.listener(|this, click: &ClickEvent, _, cx| {
                        if click.click_count() == 2 {
                            this.sidebar_width = SIDEBAR;
                            this.save_window(cx);
                            cx.notify();
                        }
                    })),
            )
    }

    pub fn state(&self, session: &str, ink: &Ink) -> Option<AnyElement> {
        let conv = self.of_session(session);
        let word = |word: &'static str, color| {
            div()
                .flex_none()
                .text_size(ink.size(12.))
                .text_color(color)
                .child(word)
                .into_any_element()
        };
        if conv.is_some_and(|c| c.ask.is_some()) {
            Some(word("Waiting", ink.warn))
        } else if conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true) {
            Some(word("Working", ink.mute))
        } else if self.unread.contains(session) {
            let mark = div().size(px(7.)).flex_none().bg(ink.text);
            Some(mark.into_any_element())
        } else {
            None
        }
    }

    fn nav_add(&self, items: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let me = cx.weak_entity();
        let views: Vec<(String, String)> = views::at(Place::Sidebar)
            .filter(|v| self.prefs.view_shown(v.id))
            .map(|v| (v.id.to_string(), v.title.to_string()))
            .collect();
        Button::new("nav-add")
            .ghost()
            .w_full()
            .h(ink.row(28.))
            .px(px(9.))
            .rounded(ink.round)
            .tooltip("Add to sidebar")
            .child(
                h_flex()
                    .w_full()
                    .gap(px(10.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(
                        div()
                            .w(px(17.))
                            .flex()
                            .justify_center()
                            .child(Icon::new(GIcon::Plus).size(px(14.)).text_color(ink.mute)),
                    )
                    .child("Add"),
            )
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                let pages = pages::all().into_iter().map(|p| (p.id, p.title));
                let mut menu = menu;
                for (id, title) in views
                    .iter()
                    .cloned()
                    .chain(pages)
                    .filter(|(id, _)| !items.contains(id))
                {
                    let mut more = items.clone();
                    more.push(id);
                    let act = Act::Set(vec!["sidebar", "items"], Some(json!(more)));
                    menu = menu.item(choice(&me, title, act));
                }
                menu.separator()
                    .item(choice(&me, "A command", Act::Placeable))
                    .item(choice(&me, "Arrange", Act::Tab(app::Tab::Layout)))
            })
    }

    pub fn nav(
        &self,
        name: String,
        icon: GIcon,
        on: bool,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (ink, ring) = (ink(cx), cx.theme().ring);
        h_flex()
            .id(SharedString::from(format!("nav-{name}")))
            .h(ink.row(34.))
            .px(px(9.))
            .gap(px(10.))
            .rounded(ink.round)
            .cursor_pointer()
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .when(on, |s| s.bg(ink.pick))
            .when(!on, |s| s.hover(|s| s.bg(ink.hover)))
            .when(self.prefs.flag(&["sidebar", "icons"], true), |s| {
                s.child(Icon::new(icon).size(px(17.)))
            })
            .child(div().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    fn side_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.side.get(ix) {
            Some(Side::Session(i)) => self.session_row(*i, cx).into_any_element(),
            Some(Side::Label(label)) => {
                let ink = ink(cx);
                div()
                    .w_full()
                    .px(px(18.))
                    .pt(ink.gap(if ix == 0 { 10. } else { 18. }))
                    .pb(ink.gap(6.))
                    .truncate()
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(label.clone())
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn chats_head(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let me = cx.weak_entity();
        let group = self.prefs.group();
        let archived = self.show_archived;
        let snoozed = self.show_snoozed;
        let snooze_on = self.prefs.shows("snooze");
        h_flex()
            .flex_none()
            .h(ink.row(36.))
            .pl(px(18.))
            .pr(px(10.))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .map(|s| match (archived, self.roams()) {
                        _ if snoozed => s.child("Snoozed"),
                        (true, _) => s.child("Archived"),
                        (false, true) => s.ml(px(-6.)).child(self.place_menu(&ink, cx)),
                        (false, false) => s.child("Chats"),
                    }),
            )
            .when(archived || snoozed, |s| {
                let act = if snoozed { Act::Snoozed } else { Act::Archived };
                s.child(self.icon_button("chats-back", GIcon::Close, "Back to chats", act, cx))
            })
            .child(
                Button::new("chats-more")
                    .ghost()
                    .size(px(22.))
                    .p_0()
                    .child(Self::dots(&ink))
                    .tooltip("View options")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let by = |name: &'static str, to: &'static str| {
                            let act = Act::Set(vec!["sidebar", "group"], Some(to.into()));
                            choice(&me, name, act).checked(group == to)
                        };
                        menu.item(by("By date", "date"))
                            .item(by("By folder", "project"))
                            .item(by("One list", "none"))
                            .separator()
                            .item(choice(&me, "Show archived", Act::Archived).checked(archived))
                            .when(snooze_on, |menu| {
                                menu.item(
                                    choice(&me, "Show snoozed", Act::Snoozed).checked(snoozed),
                                )
                            })
                    }),
            )
    }

    pub fn dots(ink: &Ink) -> Icon {
        Icon::new(GIcon::More).size(px(14.)).text_color(ink.mute)
    }

    fn working(&self, session: &str) -> bool {
        let conv = self.of_session(session);
        !conv.is_some_and(|c| c.ask.is_some())
            && (conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true))
    }

    fn mark(&self, session: &str, ink: &Ink) -> Option<AnyElement> {
        let conv = self.of_session(session);
        let dot = |color| {
            div()
                .flex_none()
                .child(Icon::new(GIcon::Hexagon).size(px(10.)).text_color(color))
        };
        if conv.is_some_and(|c| c.ask.is_some()) {
            Some(dot(ink.warn).into_any_element())
        } else if conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true) {
            Some(spinner(ink.mute).into_any_element())
        } else if self.unread.contains(session) {
            let listed = self.sessions.iter().find(|s| s.id == session);
            let last = conv.and_then(|c| c.turns.last());
            let broke = listed.is_some_and(|s| s.cut) || last.is_some_and(|t| t.broke());
            Some(dot(if broke { ink.del } else { ink.add }).into_any_element())
        } else if self.open_elsewhere(session).is_some() {
            Some(dot(ink.mute).into_any_element())
        } else {
            None
        }
    }

    fn session_menu(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static + use<>
    {
        let me = cx.weak_entity();
        let id = id.to_string();
        let pinned = self.pinned.contains(&id);
        let archived = self.archived.contains(&id);
        let asleep = self.snoozed.contains_key(&id);
        let snooze_on = self.prefs.shows("snooze");
        let here = |s: &&app::Session| s.id == id;
        let tree = self.sessions.iter().find(here);
        let tree = tree.and_then(|s| worktree::of(&s.cwd));
        let tree = tree.is_some_and(|w| w.root.is_dir());
        move |menu, window, cx| {
            let item = |name, icon: GIcon, act: fn(String) -> Act| {
                choice(&me, name, act(id.clone())).icon(icon)
            };
            menu.item(item("Open in new tab", GIcon::Plus, Act::Tabbed))
                .item(item("Open beside", GIcon::Columns, Act::Beside))
                .separator()
                .item(item(
                    if pinned { "Unpin" } else { "Pin" },
                    GIcon::Pin,
                    Act::Pin,
                ))
                .item(item("Rename", GIcon::Compose, Act::Rename))
                .when(!archived && snooze_on, |menu| {
                    snooze::items(menu, &me, &id, asleep, window, cx)
                })
                .item(item(
                    if archived { "Unarchive" } else { "Archive" },
                    GIcon::Archive,
                    Act::Archive,
                ))
                .when(tree, |menu| {
                    menu.separator().item(item(
                        "Remove worktree",
                        GIcon::Branch,
                        Act::RemoveWorktree,
                    ))
                })
        }
    }

    fn session_row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let (ink, ring) = (ink(cx), cx.theme().ring);
        let session = &self.sessions[i];
        let id = &session.id;
        let (open, held) = (id.clone(), id.clone());
        let shown = |side: usize| self.conv_at(side).session.as_ref() == Some(id);
        let front = self.settings.is_none() && !self.home;
        let active = front && shown(0);
        let second = front && self.grid.slots().any(shown);
        let menu_open = self.menu.as_ref() == Some(id);
        let row = format!("row-{id}");
        let left = row.clone();
        let pressed = self.menu.as_ref() == Some(&row);
        let rest = if active {
            ink.pick
        } else if second || menu_open {
            ink.hover
        } else {
            ink.side
        };
        let over = if active { ink.pick } else { ink.hover };
        let naming = self.renaming.as_ref().filter(|(of, _, _)| of == id);
        let title = match naming {
            Some((_, input, _)) => div()
                .flex_1()
                .min_w_0()
                .px(px(4.))
                .bg(ink.page)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(input).appearance(false).small().p_0()),
            None => {
                let title = match self.working(id) {
                    true => div()
                        .text_color(ink.mute)
                        .child(session.title.clone())
                        .into_any_element(),
                    false => session.title.clone().into_any_element(),
                };
                faded(title, rest, over, "session")
            }
        };
        let menu = self.session_menu(id, cx);
        let me = cx.weak_entity();
        let dots = div()
            .absolute()
            .right(px(-8.))
            .top_0()
            .h_full()
            .flex()
            .items_center()
            .bg(over)
            .when(!menu_open, |s| {
                s.invisible().group_hover("session", |s| s.visible())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new(SharedString::from(format!("more-{id}")))
                    .ghost()
                    .size(px(22.))
                    .p_0()
                    .child(Self::dots(&ink))
                    .tooltip("More")
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .dropdown_menu_with_anchor(Anchor::TopRight, menu.clone())
                    .on_open_change(move |open, _, cx| {
                        let to = open.then(|| held.clone());
                        let _ = me.update(cx, |this, cx| {
                            this.menu = to;
                            cx.notify();
                        });
                    }),
            );
        let conv = self.of_session(id);
        let running_here = conv.is_some_and(|c| c.running);
        let running_far = self.open_elsewhere(id) == Some(true);
        let live_act = if conv.is_some_and(|c| c.ask.is_some()) {
            None
        } else if running_here {
            conv.and_then(|c| c.turns.last())
                .map(|t| t.headline())
                .filter(|s| !s.is_empty())
        } else if running_far {
            self.previews
                .get(id)
                .and_then(|(_, p)| p.activity.clone())
                .or_else(|| Some("Working".into()))
        } else {
            None
        };
        let when = if conv.is_some_and(|c| c.ask.is_some()) {
            Some("Waiting for you".to_string())
        } else if running_here || running_far {
            None
        } else {
            Some(ago(session.at))
        };
        let cut = session.cut && conv.is_none_or(|c| !c.running && c.ask.is_none());
        let busy = conv
            .is_none_or(|c| c.ask.is_none())
            .then(|| self.busy_subagents(id))
            .flatten();
        let live = busy.is_some() || live_act.is_some();
        let shining = |said: String| {
            let line = div().min_w_0().truncate().child(swept(said, &ink));
            line.into_any_element()
        };
        let when = match (busy, live_act.clone()) {
            (Some(said), _) => Some(shining(said)),
            (None, Some(said)) => Some(shining(said)),
            (None, None) => when.map(|when| {
                h_flex()
                    .gap(px(6.))
                    .when(cut, |s| {
                        s.child(div().text_color(ink.warn).child("Unfinished"))
                    })
                    .child(when)
                    .into_any_element()
            }),
        };
        let (model, from) = conv
            .filter(|c| !c.model.is_empty())
            .map_or((&*session.model, ""), |c| (&*c.model, &*c.provider));
        let folder = (model.is_empty() || session.cwd != home()).then(|| {
            let folder = folder_name(&session.cwd);
            match worktree::label(&session.cwd) {
                Some(branch) => format!("{folder}, {branch}"),
                None => folder,
            }
        });
        let place = match model.is_empty() {
            true if live => div(),
            true => div().min_w_0().truncate().children(folder),
            false if live => {
                let name = self.model_called(model, from);
                let logo = brands::logo(brands::serving(model, &name, from), 12., &ink);
                div().flex_none().opacity(0.7).child(logo)
            }
            false => {
                let name = self.model_called(model, from);
                let logo = brands::logo(brands::serving(model, &name, from), 12., &ink);
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(div().flex_none().opacity(0.7).child(logo))
                    .child(div().min_w_0().truncate().child(name))
                    .children(folder.map(|folder| {
                        whole_only(ink.size(18.))
                            .flex_1()
                            .child(div().flex_none().pl(px(5.)).child(folder))
                    }))
            }
        };
        let card = v_flex()
            .id(SharedString::from(format!("s-{id}")))
            .group("session")
            .when(naming.is_none(), |s| {
                s.on_drag(
                    Carried {
                        key: None,
                        session: Some(id.clone()),
                        title: session.title.clone(),
                    },
                    lift(cx.weak_entity()),
                )
                .tab_index(0)
                .focus_visible(|s| s.border_color(ring))
            })
            .w_full()
            .border_1()
            .border_color(transparent_black())
            .px(px(9.))
            .py(ink.gap(6.) - px(1.))
            .gap(ink.gap(1.))
            .rounded(ink.round)
            .cursor_pointer()
            .bg(rest)
            .when(!active, |s| s.hover(|s| s.bg(ink.hover)))
            .when(naming.is_none() && !menu_open && !pressed, |s| {
                let tip_id = id.clone();
                let tip_entity = cx.entity();
                let tip_title = session.title.clone();
                let tip_act = live_act.clone();
                let tip_sub = conv
                    .and_then(|c| c.turns.last())
                    .map(|t| {
                        let ans = t.answer();
                        if !ans.is_empty() {
                            first_line(&ans)
                        } else {
                            t.items
                                .iter()
                                .find_map(|item| match &item.kind {
                                    Kind::User { text, .. } => Some(first_line(text)),
                                    _ => None,
                                })
                                .unwrap_or_default()
                        }
                    })
                    .filter(|s| !s.is_empty());
                let tip_folder = folder_name(&session.cwd);
                let tip_model = if model.is_empty() {
                    String::new()
                } else {
                    self.model_called(model, from)
                };
                let edge = self.prefs.sidebar_left().then_some(self.sidebar_width);
                s.tooltip(move |window, cx| {
                    let beside = edge.map_or(px(12.), |edge| {
                        px(edge) - window.mouse_position().x + px(4.)
                    });
                    let title = tip_title.clone();
                    let preview = tip_entity
                        .read(cx)
                        .previews
                        .get(&tip_id)
                        .map(|(_, p)| p.clone());
                    let act = tip_act.clone();
                    let sub = tip_sub.clone().or_else(|| {
                        preview
                            .as_ref()
                            .and_then(|p| p.replied.clone().or_else(|| p.asked.clone()))
                    });
                    let sub = sub.map(|said| cells(first_line(&said).trim_matches('|')).concat());
                    let meta = match tip_model.is_empty() {
                        true => tip_folder.clone(),
                        false => format!("{tip_model} · {tip_folder}"),
                    };
                    Tooltip::element(move |_, cx| {
                        let ink = crate::theme::ink(cx);
                        v_flex()
                            .max_w(px(340.))
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(title.clone()))
                            .when(!meta.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(ink.size(11.5))
                                        .text_color(ink.mute)
                                        .child(meta.clone()),
                                )
                            })
                            .when_some(act.clone(), |s, act| {
                                s.child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.add)
                                        .child(act),
                                )
                            })
                            .when_some(sub.clone(), |s, sub| {
                                s.child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(sub),
                                )
                            })
                    })
                    .px(px(14.))
                    .py(px(10.))
                    .ml(beside)
                    .build(window, cx)
                })
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.menu = Some(row.clone());
                    cx.notify();
                }),
            )
            .on_hover({
                let hover_id = id.clone();
                cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.ensure_preview(hover_id.clone(), cx);
                    } else if this.menu.as_ref() == Some(&left) {
                        this.menu = None;
                        cx.notify();
                    }
                })
            })
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let mods = ev.modifiers();
                let act = if mods.alt {
                    Act::Below(open.clone())
                } else if mods.shift || mods.platform || mods.control {
                    Act::Beside(open.clone())
                } else {
                    Act::Open(open.clone())
                };
                this.act(act, window, cx)
            }))
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .h(ink.size(22.))
                    .gap(px(6.))
                    .child(title)
                    .children(self.mark(id, &ink).map(|mark| {
                        h_flex()
                            .flex_none()
                            .justify_center()
                            .w(px(22.))
                            .mr(px(-8.))
                            .child(mark)
                    }))
                    .when(naming.is_none(), |s| s.child(dots)),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(place)
                    .children(when.map(|when| {
                        div()
                            .map(|s| match live {
                                true => s.flex_1().min_w_0().overflow_hidden(),
                                false => s.flex_none(),
                            })
                            .child(when)
                    })),
            )
            .context_menu(menu);
        div().w_full().px(px(8.)).pb(ink.gap(1.)).child(card)
    }

    pub fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: GIcon,
        about: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .size(px(28.))
            .p_0()
            .child(Icon::new(icon).size(px(17.)))
            .tooltip(about)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    pub fn topbar(&self, title: Option<Div>, hidden: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .h(ink.row(52.))
            .flex_none()
            .pl(px(if hidden { 10. } else { 20. }))
            .pr(px(12.))
            .gap(px(4.))
            .when(hidden, |s| {
                s.child(self.icon_button(
                    "sidebar",
                    GIcon::PanelLeft,
                    "Show sidebar",
                    Act::Sidebar,
                    cx,
                ))
                .child(self.icon_button(
                    "search-top",
                    GIcon::Search,
                    "Search",
                    Act::Page(SEARCH.into()),
                    cx,
                ))
                .child(self.icon_button(
                    "new-top",
                    GIcon::Plus,
                    "New chat",
                    Act::New,
                    cx,
                ))
            })
            .child(
                title
                    .unwrap_or_else(div)
                    .flex_1()
                    .min_w_0()
                    .when(hidden, |s| s.pl(px(8.))),
            )
    }

    pub fn uncovered(&self) -> bool {
        if self.home {
            return self.settings.is_none() && self.boxed;
        }
        self.settings.is_none()
            && self.pane.is_none()
            && !self.paired()
            && !self.conv_at(0).loading
            && self.talks[0].rows.is_empty()
    }

    fn strip(&self, hidden: bool, over_art: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let shade = self.dimming().unwrap_or(1.);
        let front = self.settings.is_none() && !self.home;
        let counted = self.stats != (0, 0) && self.prefs.shows("changed_lines");
        let blank = ink.side.opacity(if over_art { 0. } else { shade });
        let mut tabs = h_flex()
            .id("tabs")
            .flex_shrink_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .bg(blank);
        let ring = cx.theme().ring;
        let ahead = self.front();
        for key in self.tabs_shown() {
            let conv = self.known(key);
            let active = ahead == key;
            let shown = self.leaf().is_none() && self.side_of(key).is_some();
            let rest = match (active, shown) {
                (true, _) => ink.page,
                (false, true) => ink.hover,
                _ => ink.side,
            };
            let over = if active { ink.page } else { ink.hover };
            let session_id = conv.and_then(|c| c.session.clone());
            let mark = session_id.as_ref().and_then(|id| self.mark(id, &ink));
            let asks = conv.is_some_and(|c| c.ask.is_some());
            let page = self.leaf_of(key).and_then(|l| l.shown());
            let (title, icon) = match (conv, page) {
                (Some(conv), _) => (self.title_of(conv), None),
                (None, Some((title, icon))) => (title, Some(icon)),
                (None, None) => continue,
            };
            let room = title.chars().count() as f32 * 8.5
                + if mark.is_some() || icon.is_some() {
                    64.
                } else {
                    48.
                };
            let held = format!("tab-{key}");
            let tab = h_flex()
                .id(("tab", key))
                .group("tab")
                .h_full()
                .w(ink.size(room.clamp(96., 360.)))
                .relative()
                .flex_shrink_1()
                .min_w(px(110.))
                .pl(px(14.))
                .pr(px(6.))
                .gap(px(6.))
                .cursor_pointer()
                .tab_index(0)
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|s| s.border_color(ring))
                .bg(rest)
                .text_color(if active { ink.text } else { ink.mute })
                .hover(|s| s.bg(over).text_color(ink.text))
                .on_drag(
                    Carried {
                        key: Some(key),
                        session: None,
                        title: title.clone(),
                    },
                    lift(cx.weak_entity()),
                )
                .drag_over::<Carried>({
                    let mark = ink.pick;
                    move |s, _, _, _| s.bg(mark)
                })
                .on_drop(cx.listener(move |this, carried: &Carried, window, cx| {
                    this.slot_tab(carried, key, window, cx)
                }))
                .children(icon.map(|icon| Icon::new(icon).flex_none().size(px(14.))))
                .child(faded(title.clone().into_any_element(), rest, over, "tab"))
                .when(self.menu.as_ref() != Some(&held), |s| {
                    s.tooltip(whole(match asks {
                        true => format!("{title} · Waiting for you"),
                        false => title,
                    }))
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        this.menu = Some(held.clone());
                        cx.notify();
                    }),
                )
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over && this.menu.take().is_some() {
                        cx.notify();
                    }
                }))
                .children(mark)
                .child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .pr(px(6.))
                        .bg(over)
                        .invisible()
                        .group_hover("tab", |s| s.visible())
                        .child(
                            Button::new(("close-tab", key))
                                .ghost()
                                .size(px(22.))
                                .p_0()
                                .child(Icon::new(GIcon::Close).size(px(13.)))
                                .tooltip("Close tab")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.act(Act::CloseTab(key), window, cx)
                                })),
                        ),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(Act::Show(key), window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.act(Act::CloseTab(key), window, cx)
                    }),
                );
            let me = cx.weak_entity();
            let has_others = self.tabs.len() > 1;
            let has_closed = !self.closed.is_empty();
            tabs = tabs.child(tab.context_menu(move |menu, _, _| {
                let mut menu =
                    menu.item(choice(&me, "Close", Act::CloseTab(key)).icon(GIcon::Close));
                if has_others {
                    menu = menu.item(choice(&me, "Close other tabs", Act::CloseOtherTabs(key)));
                }
                if has_closed {
                    menu = menu.item(choice(&me, "Reopen closed tab", Act::Run("reopen")));
                }
                if let Some(id) = session_id.as_deref() {
                    menu = aside::items(menu.separator(), &me, id);
                }
                menu
            }));
        }
        let seat = if over_art {
            ink.page.opacity(0.6)
        } else {
            blank
        };
        let square = |button: Button| button.flex_none().h_full().w(ink.row(40.)).bg(seat);
        h_flex()
            .relative()
            .flex_none()
            .h(ink.row(40.))
            .when(hidden, |s| {
                s.child(square(self.icon_button(
                    "sidebar",
                    GIcon::PanelLeft,
                    "Show sidebar",
                    Act::Sidebar,
                    cx,
                )))
                .child(square(self.icon_button(
                    "search-top",
                    GIcon::Search,
                    "Search",
                    Act::Page(SEARCH.into()),
                    cx,
                )))
            })
            .child(tabs)
            .when(self.prefs.shows("new_tab"), |s| {
                s.child(square(self.icon_button(
                    "new-tab",
                    GIcon::Plus,
                    "New chat",
                    Act::New,
                    cx,
                )))
            })
            .child(div().flex_1().h_full().bg(blank))
            .when(front && self.prefs.shows("zen"), |s| {
                s.child(square(self.icon_button(
                    "zen",
                    GIcon::Zen,
                    "Zen mode",
                    Act::Zen,
                    cx,
                )))
            })
            .when(front && (counted || self.prefs.shows("panel")), |s| {
                let (added, removed) = self.stats;
                let open = self.pane.is_some();
                let pane = self.pane.unwrap_or("changes");
                s.child(
                    Button::new("panel")
                        .ghost()
                        .flex_none()
                        .h_full()
                        .px(px(10.))
                        .bg(if open { ink.pick } else { seat })
                        .tooltip(if open {
                            "Hide side panel"
                        } else {
                            "Show side panel"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let act = if open { Act::Unpane } else { Act::Pane(pane) };
                            this.act(act, window, cx)
                        }))
                        .child(
                            h_flex()
                                .gap(px(5.))
                                .text_size(ink.size(12.))
                                .when(counted, |s| {
                                    s.child(div().text_color(ink.add).child(format!("+{added}")))
                                        .child(
                                            div().text_color(ink.del).child(format!("−{removed}")),
                                        )
                                })
                                .when(self.prefs.shows("panel"), |s| {
                                    s.child(
                                        div().when(counted, |s| s.pl(px(3.))).child(
                                            Icon::new(GIcon::PanelRight)
                                                .size(px(17.))
                                                .text_color(ink.text),
                                        ),
                                    )
                                }),
                        ),
                )
            })
    }

    fn row(
        &mut self,
        side: usize,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.talks[side].drawn |= ix + 1 == self.talks[side].rows.len();
        let rows = &self.talks[side].rows;
        let Some(&row) = rows.get(ix) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let previous = ix.checked_sub(1).and_then(|i| rows.get(i)).copied();
        let conv = self.conv_at(side);
        let step = |row: Row| match row {
            Row::Item(t, i) => conv.turns[t].items.get(i).is_some_and(|i| {
                matches!(i.kind, Kind::Thinking(_) | Kind::Tool(_) | Kind::Report(_))
            }),
            Row::Group(..) => true,
            _ => false,
        };
        let user = |row: Row| match row {
            Row::Item(t, i) => conv.turns[t].items[i].asks(),
            _ => false,
        };
        let listed = match row {
            Row::Item(t, i) if conv.turns[t].reported(i) => match previous {
                Some(Row::Group(..)) => true,
                Some(Row::Item(u, j)) => u == t && j + 1 == i && conv.turns[t].reported(j),
                _ => false,
            },
            _ => false,
        };
        let depart = self.departing(conv.key).map(|d| d.row(ix));
        let rise = if ix == 0 { self.tall * 0.6 } else { 8. };
        let gap = match row {
            Row::Foot(_) => 8.,
            _ if listed => 8.,
            _ if user(row) => 40.,
            _ if step(row) && previous.is_some_and(step) => 4.,
            _ if step(row) && matches!(previous, Some(Row::Head(_))) => 6.,
            _ => 16.,
        };
        let grouped = !matches!(row, Row::Group(..))
            && step(row)
            && rows[..=ix]
                .iter()
                .rev()
                .take_while(|r| step(**r))
                .skip(1)
                .any(|r| matches!(r, Row::Group(..)));
        let body = match row {
            Row::Head(t) => self.head(side, t, &ink, cx),
            Row::Group(t, i) => self.group(side, t, i, &ink, cx),
            Row::Item(t, i) => self.item(side, t, i, &ink, cx),
            Row::Foot(t) => self.foot(side, t, &ink, cx),
        };
        let moved = match row {
            Row::Item(t, 0) => conv.turns[t].moved.as_ref(),
            _ => None,
        };
        let body = match moved {
            Some(moved) => {
                let room = (self.span(side) - 40.).min(self.prefs.width().1) - 48.;
                v_flex()
                    .child(switched(moved, room, &ink, cx))
                    .child(body)
                    .into_any_element()
            }
            None => body,
        };
        let entering = self.entering(side, row, &ink);
        let toggled = self.toggled.as_ref();
        let unfolding = toggled
            .filter(|t| t.key == self.talks[side].key && t.row == row && t.open)
            .map(|t| t.at);
        if entering.is_some()
            || self.turning(side, row, &ink).is_some()
            || motion::eased(unfolding, motion::SOFT, ink.moves).is_some()
        {
            window.request_animation_frame();
        }
        div()
            .id(("row", ix))
            .w_full()
            .flex()
            .justify_center()
            .px(px(20.))
            .pt(if ix == 0 {
                self.first_gap(&ink)
            } else {
                ink.gap(gap)
            })
            .when(ix + 1 == rows.len(), |s| {
                let foot = match row {
                    Row::Foot(_) => px(0.),
                    _ if !conv.running => px(0.),
                    _ => ink.gap(8.) + ink.size(24.),
                };
                s.pb(ink.gap(8.) + foot + self.talks[side].slack)
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let here = Some((side, ix));
                if *over || this.pointed == here {
                    this.pointed = here.filter(|_| *over);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(self.prefs.width().1))
                    .min_w_0()
                    .when(grouped, |s| s.pl(px(24.)))
                    .when_some(depart, |s, along| {
                        let shown = if ix == 0 { (along * 2.).min(1.) } else { along };
                        s.relative().top(px(rise * (1. - along))).opacity(shown)
                    })
                    .when_some(entering, |s, (along, from)| {
                        s.relative().top(px(from * (1. - along))).opacity(along)
                    })
                    .child(body),
            )
            .into_any_element()
    }

    fn chill(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let strip = h_flex()
            .min_h(ink.row(40.))
            .flex_none()
            .flex_wrap()
            .pl(px(14.))
            .pr(px(8.))
            .py(px(4.))
            .gap(px(8.))
            .border_b_1()
            .border_color(ink.line)
            .text_size(ink.size(14.));
        if let Some(since) = conv.compacting {
            let spent = model::now().saturating_sub(since);
            return Some(
                strip
                    .text_color(ink.mute)
                    .child(spinner(ink.mute))
                    .child("Compacting context")
                    .child(div().text_color(ink.mute.opacity(0.7)).child(took(spent)))
                    .into_any_element(),
            );
        }
        let resend = conv.warned?;
        let said = self.cold(side)?;
        let carries = resend == Resend::Message && self.route("continue").is_some();
        Some(
            strip
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .text_color(ink.warn)
                        .child(said),
                )
                .when(carries, |s| {
                    s.child(
                        Button::new(("carry", side))
                            .ghost()
                            .small()
                            .label("Continue fresh")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.carry_on(side, window, cx)
                            })),
                    )
                })
                .child(
                    Button::new(("anyway", side))
                        .ghost()
                        .small()
                        .label("Send anyway")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.send_anyway(side, window, cx)
                        })),
                )
                .into_any_element(),
        )
    }

    fn tray(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        if conv.queued.is_empty() {
            return None;
        }
        let total_queued = conv.queued.len();
        let rows = conv.queued.iter().enumerate().map(|(q, prompt)| {
            let can_move = !prompt.passing() && !prompt.sent && prompt.relay.is_none();
            let said = first_line(&prompt.text);
            let files = match prompt.files.len() {
                0 => None,
                1 => Some("1 file".to_string()),
                n => Some(format!("{n} files")),
            };
            let ours = prompt.relay.is_none();
            let turns = ours && prompt.steers() && conv.running;
            let when = match &prompt.relay {
                Some(Relay::Sending(_)) => "Sending",
                Some(Relay::Sent(_)) => "Delivered",
                Some(_) => "Queued",
                None if !conv.running => "Queued",
                None if conv.jumping && (prompt.sent || prompt.command) => "Sending",
                None if prompt.sent => "Next step",
                None => "After this turn",
            };
            let tool = |name: &'static str, icon: GIcon, tip: &'static str| {
                Button::new((name, q))
                    .ghost()
                    .small()
                    .icon(Icon::new(icon).text_color(ink.mute))
                    .tooltip(tip)
            };
            let send_now = || {
                let tip = if conv.running {
                    "Send now, stopping the reply"
                } else {
                    "Send now"
                };
                Button::new(("now", q))
                    .ghost()
                    .small()
                    .icon(Icon::new(GIcon::ArrowUp).text_color(ink.text))
                    .accessibility_label("Send now")
                    .tooltip(tip)
            };
            h_flex()
                .id(("queued", q))
                .group("queued")
                .h(ink.row(32.))
                .flex_none()
                .pl(px(16.))
                .pr(px(8.))
                .gap(px(8.))
                .text_size(ink.size(14.))
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .gap(px(8.))
                        .when(!said.is_empty(), |s| {
                            s.child(div().min_w_0().truncate().child(said))
                        })
                        .children(
                            files.map(|files| div().flex_none().text_color(ink.mute).child(files)),
                        ),
                )
                .when(!prompt.passing(), |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .when(total_queued > 1 && can_move && q > 0, |s| {
                                s.child(tool("up", GIcon::ChevronUp, "Move up").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_queued(side, q, -1, cx)
                                    }),
                                ))
                            })
                            .when(total_queued > 1 && can_move && q + 1 < total_queued, |s| {
                                s.child(tool("down", GIcon::ChevronDown, "Move down").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_queued(side, q, 1, cx)
                                    }),
                                ))
                            })
                            .child(tool("edit", GIcon::Compose, "Edit").on_click(cx.listener(
                                move |this, _, window, cx| this.edit_queued(side, q, window, cx),
                            )))
                            .child(tool("remove", GIcon::Close, "Remove").on_click(
                                cx.listener(move |this, _, _, cx| this.drop_queued(side, q, cx)),
                            ))
                            .when(!ours && self.stoppable_elsewhere(side), |s| {
                                s.child(send_now().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.stop_elsewhere(side, window, cx)
                                    },
                                )))
                            })
                            .when(ours && (conv.running || conv.ready), |s| {
                                s.child(send_now().on_click(cx.listener(
                                    move |this, _, window, cx| this.send_now(side, q, window, cx),
                                )))
                            }),
                    )
                })
                .child(
                    Button::new(("when", q))
                        .map(|b| if turns { b.outline() } else { b.ghost() })
                        .xsmall()
                        .rounded(ink.round)
                        .disabled(!turns)
                        .child(
                            div()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(when),
                        )
                        .when(turns, |s| {
                            s.tooltip(match prompt.sent {
                                true => "Hold until this turn is done",
                                false => "Send with the next step",
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.defer(side, q, cx))),
                )
        });
        let fit = (self.tall * 0.4 / 32.).floor().max(3.);
        let shown = match total_queued as f32 > fit {
            true => fit - 0.5,
            false => total_queued as f32,
        };
        let held = div()
            .relative()
            .border_b_1()
            .border_color(ink.line)
            .child(
                v_flex()
                    .id("tray")
                    .h(ink.row(32.) * shown)
                    .overflow_y_scroll()
                    .track_scroll(&conv.tray)
                    .children(rows),
            )
            .vertical_scrollbar(&conv.tray);
        Some(motion::risen(("tray-in", side), held, ink.moves).into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn asked(
        &self,
        side: usize,
        id: SharedString,
        text: &str,
        shown: Option<Div>,
        tools: Option<Div>,
        lit: Vec<(Range<usize>, HighlightStyle)>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let words = SelectableText::new(id.clone(), text.to_string())
            .highlights(lit)
            .selection_color(cx.theme().selection);
        let headline = self.prefs.headline();
        let body = match headline {
            true => headlined(text, words, ink),
            false => bubble(words, ink),
        };
        let body = crate::quote::selectable(body.id(id), side, cx);
        v_flex()
            .group("asked")
            .w_full()
            .gap(px(8.))
            .when_some(shown, |s, shown| {
                s.child(shown.when(!headline, |s| s.justify_end()))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .gap(px(8.))
                    .when(!headline, |s| s.flex_row_reverse())
                    .when(!text.is_empty(), |s| s.child(body))
                    .children(tools),
            )
    }

    fn reuses(
        &self,
        side: usize,
        (t, i): (usize, usize),
        prompt: Prompt,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |name: &'static str, icon| {
            Button::new(SharedString::from(format!("{name}-{t}-{i}")))
                .ghost()
                .xsmall()
                .child(Icon::new(icon).size(px(14.)).text_color(ink.mute))
                .tooltip(name)
        };
        let undoable = self.undoable(&prompt.text);
        let text = prompt.text.clone();
        let more = self.message_menu(side, format!("more-{side}-{t}-{i}"), &text, ink, cx);
        h_flex()
            .flex_none()
            .invisible()
            .group_hover("asked", |s| s.visible())
            .when(!text.is_empty(), |s| {
                s.child(
                    button("Copy", GIcon::Copy)
                        .on_click(move |_, _, cx| flash::copy(text.clone(), cx)),
                )
            })
            .child(button("Edit", GIcon::Compose).on_click(cx.listener(
                move |this, _, window, cx| {
                    let prompt = Prompt::new(prompt.text.clone(), prompt.files.clone());
                    this.reuse(side, prompt, window, cx)
                },
            )))
            .when(undoable, |s| {
                s.child(button("Undo to here", GIcon::Undo).on_click(
                    cx.listener(move |this, _, window, cx| this.undo_to(side, (t, i), window, cx)),
                ))
            })
            .children(more)
    }

    pub fn fold(open: bool) -> Icon {
        Icon::new(if open {
            GIcon::ChevronDown
        } else {
            GIcon::ChevronRight
        })
        .size(px(13.))
    }

    fn folding(open: bool, turning: Option<f32>) -> Icon {
        let icon = Self::fold(open);
        let Some(along) = turning else {
            return icon;
        };
        let side = if open { -1. } else { 1. };
        let left = side * std::f32::consts::FRAC_PI_2 * (1. - along);
        icon.transform(Transformation::rotate(radians(left)))
    }

    fn turning(&self, side: usize, row: Row, ink: &Ink) -> Option<f32> {
        let key = self.talks[side].key;
        let toggled = self.toggled.as_ref();
        let at = toggled.filter(|t| t.key == key && t.row == row)?.at;
        motion::eased(Some(at), motion::QUICK, ink.moves)
    }

    fn dropped(&self, side: usize, row: Row, detail: impl IntoElement, ink: &Ink) -> Div {
        let key = self.talks[side].key;
        let toggled = self.toggled.as_ref();
        let at = toggled
            .filter(|t| t.key == key && t.row == row && t.open)
            .map(|t| t.at);
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .when_some(motion::eased(at, motion::SOFT, ink.moves), |s, along| {
                s.top(px(-6. * (1. - along))).opacity(along)
            })
            .child(detail)
    }

    fn entering(&self, side: usize, row: Row, ink: &Ink) -> Option<(f32, f32)> {
        if self.intro_active() {
            return None;
        }
        let conv = self.conv_at(side);
        if self.departing(conv.key).is_some() {
            return None;
        }
        let toggled = self.toggled.as_ref().filter(|t| t.key == conv.key);
        let revealed = toggled.filter(|t| t.shown.contains(&row)).map(|t| t.at);
        if let Some(along) = motion::eased(revealed, motion::SOFT, ink.moves) {
            return Some((along, -6.));
        }
        let Row::Item(t, i) = row else {
            return None;
        };
        let item = conv.turns.get(t)?.items.get(i)?;
        let arrives = matches!(
            item.kind,
            Kind::User { .. }
                | Kind::Relay { .. }
                | Kind::Report(_)
                | Kind::Text(_)
                | Kind::Thinking(_)
                | Kind::Tool(_)
        );
        let born = item.born.filter(|_| arrives);
        motion::eased(born, motion::SOFT, ink.moves).map(|along| (along, 8.))
    }

    fn chevron(open: bool, turning: Option<f32>, group: &'static str, ink: &Ink) -> Div {
        let bright = ink.text;
        div()
            .flex_none()
            .text_color(ink.mute)
            .group_hover(group, move |s| s.text_color(bright))
            .child(Self::folding(open, turning))
    }

    fn head(&self, side: usize, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let conv = self.conv_at(side);
        let turn = &conv.turns[t];
        let waiting = turn.running && conv.ask.is_some();
        let steps = self.prefs.steps();
        let open = turn.opened(steps);
        let listed = turn.items.iter().enumerate().any(|(i, item)| {
            let live = match &item.kind {
                Kind::Tool(tool) => !tool.done,
                Kind::Thinking(_) => i + 1 == turn.items.len(),
                _ => false,
            };
            live && self.talks[side].rows.contains(&Row::Item(t, i))
        });
        let silent = turn.silent().filter(|_| !waiting);
        let (said, subject) = match turn.running {
            true if silent.is_some() => {
                let model = self.model_name(conv);
                (format!("Waiting for {model}"), String::new())
            }
            true if listed && !waiting => ("Working".into(), String::new()),
            _ if waiting => ("Waiting for your answer".into(), String::new()),
            true => turn.current(),
            false => (turn.headline(), String::new()),
        };
        let busy = turn.busy().next().filter(|_| turn.running && !waiting);
        let busy = busy.map(|tool| (tool, model::now().saturating_sub(tool.began)));
        let pause = busy.and_then(|(tool, own)| {
            let set = tool.verb() == Some(Verb::Wait) && !listed && !subject.is_empty();
            set.then(|| took(own))
        });
        let carded = turn
            .items
            .iter()
            .position(|item| matches!(&item.kind, Kind::Tool(tool) if !tool.done))
            .is_some_and(|i| {
                self.talks[side].rows.contains(&Row::Item(t, i))
                    && (self.prefs.shows("previews") || self.unfolded(side, t, i))
                    && busy.is_some_and(|(tool, _)| tool.handoff().is_none())
            });
        let printed = match busy {
            Some((tool, own)) if tool.shell() && tool.tail.is_empty() && own >= 10_000 => {
                vec!["No output yet".to_string()]
            }
            Some((tool, _)) if !carded => tool.tail.clone(),
            _ => Vec::new(),
        };
        let line = h_flex()
            .id(("head", t))
            .group("head")
            .h(ink.size(24.))
            .min_w_0()
            .gap(px(8.))
            .text_color(match turn.failed {
                true => ink.del,
                false if waiting => ink.warn,
                false => ink.mute,
            })
            .when(turn.running && !waiting, |s| s.child(spinner(ink.mute)))
            .child(
                div()
                    .flex_none()
                    .child(match turn.running && !waiting && ink.moves {
                        true => swept(said, ink),
                        false => said.into_any_element(),
                    }),
            )
            .when(!subject.is_empty() && pause.is_none(), |s| {
                s.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(ink.mono.clone())
                        .text_size(ink.mono_size)
                        .child(subject),
                )
            })
            .when(turn.running && turn.started > 0, |s| {
                let spent = model::now().saturating_sub(turn.started);
                s.child(
                    div()
                        .flex_none()
                        .text_color(ink.mute.opacity(0.7))
                        .child(match busy {
                            _ if pause.is_some() => pause.unwrap_or_default(),
                            Some((_, own)) if !listed && own >= 5000 && spent >= own + 5000 => {
                                format!("{} of {}", took(own), took(spent))
                            }
                            _ => match silent.filter(|quiet| spent >= quiet + 5000) {
                                Some(quiet) => format!("{} of {}", took(quiet), took(spent)),
                                None => took(spent),
                            },
                        }),
                )
            })
            .when(
                !listed && conv.waits() && busy.is_some_and(|(tool, _)| tool.shell()),
                |s| s.child(self.to_background(side, cx)),
            )
            .when(turn.running && !listed && busy.is_some(), |s| {
                s.child(
                    Button::new(("head-live", t))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(GIcon::Columns).text_color(ink.mute))
                        .tooltip("Watch on the side")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.watch(None, window, cx)
                        })),
                )
            })
            .when(!turn.running && turn.foldable(steps), |s| {
                let groups = turn.groups(steps);
                let tally = turn.tally(&groups.concat());
                let tools = turn.items.iter().filter_map(|i| match &i.kind {
                    Kind::Tool(tool) => Some(tool),
                    _ => None,
                });
                let bad = tools.filter(|tool| tool.fault().is_some()).count();
                let said = match turn.only_thought() {
                    true => String::new(),
                    false => tally.said(),
                };
                let (added, removed) = turn
                    .edited
                    .files
                    .iter()
                    .fold((0usize, 0usize), |(a, d), (_, add, del)| (a + add, d + del));
                s.when(!said.is_empty(), |s| {
                    s.child(counted(("tally", t).into(), &tally, ink).pl(px(6.)))
                })
                .when(bad > 0, |s| s.child(faulted(format!("{bad} failed"), ink)))
                .when(!turn.edited.files.is_empty(), |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .pl(px(4.))
                            .gap(px(5.))
                            .text_size(ink.size(12.))
                            .child(div().text_color(ink.add).child(format!("+{added}")))
                            .child(div().text_color(ink.del).child(format!("−{removed}"))),
                    )
                })
                .cursor_pointer()
                .hover(|s| s.text_color(ink.text))
                .child(Self::chevron(
                    open,
                    self.turning(side, Row::Head(t), ink),
                    "head",
                    ink,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle(side, Row::Head(t), cx);
                    this.refocus(window, cx)
                }))
            });
        v_flex()
            .w_full()
            .min_w_0()
            .child(h_flex().w_full().min_w_0().child(line))
            .when(!printed.is_empty(), |s| {
                s.child(
                    v_flex()
                        .pl(px(24.))
                        .pt(px(4.))
                        .min_w_0()
                        .font_family(ink.mono.clone())
                        .text_size(ink.mono_size)
                        .line_height(ink.size(19.))
                        .text_color(ink.mute)
                        .children(printed.into_iter().map(|line| div().truncate().child(line))),
                )
            })
            .into_any_element()
    }

    fn group(
        &self,
        side: usize,
        t: usize,
        i: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let turn = &self.conv_at(side).turns[t];
        let steps = self.prefs.steps();
        let group = turn.group(i, steps);
        if group.is_empty() {
            return div().into_any_element();
        }
        let open = turn.spread(&group, steps);
        let tally = turn.tally(&group);
        let spent = turn
            .spent(&group)
            .filter(|_| !turn.running || self.conv_at(side).ask.is_none());
        let reports = !turn.reports(i).is_empty();
        let said = match tally.parts().is_empty() {
            _ if reports => Some(turn.reports_said(&group)),
            true => Some("Working".to_string()),
            false => None,
        };
        let images: Vec<Picture> = group
            .iter()
            .filter_map(|i| match &turn.items[*i].kind {
                Kind::Tool(tool) => Some(&tool.images),
                _ => None,
            })
            .flatten()
            .cloned()
            .collect();
        let line = h_flex()
            .id(SharedString::from(format!("group-{t}-{i}")))
            .h(ink.row(26.))
            .min_w_0()
            .gap(px(8.))
            .cursor_pointer()
            .text_color(if open { ink.text } else { ink.mute })
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle(side, Row::Group(t, i), cx);
                this.refocus(window, cx)
            }))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::folding(
                        open,
                        self.turning(side, Row::Group(t, i), ink),
                    )),
            )
            .child(match said {
                Some(said) => div().min_w_0().truncate().child(said).into_any_element(),
                None => {
                    let id = SharedString::from(format!("counts-{t}-{i}"));
                    counted(id.into(), &tally, ink).into_any_element()
                }
            })
            .when(tally.failed > 0, |s| {
                s.child(
                    div()
                        .flex_none()
                        .text_color(ink.del)
                        .child(format!("{} failed", tally.failed)),
                )
            })
            .children(spent.map(|s| timed(s, ink)));
        v_flex()
            .child(line)
            .when(!open && !images.is_empty(), |s| {
                s.child(self.pictures((side, t, i), &images, ink, cx))
            })
            .into_any_element()
    }

    fn foot(&self, side: usize, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let turn = &self.conv_at(side).turns[t];
        let answer = turn.answer();
        let changed = turn.changed();
        let rows = &self.talks[side].rows;
        let pointed = self
            .pointed
            .filter(|p| p.0 == side)
            .and_then(|p| rows.get(p.1))
            .is_some_and(|row| match *row {
                Row::Head(on) | Row::Foot(on) | Row::Group(on, _) => on == t,
                Row::Item(on, i) => {
                    let item = &self.conv_at(side).turns[on].items[i];
                    on == t && !item.asks()
                }
            });
        let conv = self.conv_at(side);
        let last = t + 1 == conv.turns.len();
        let again = last && !conv.running && self.subagent(conv).is_none();
        let card = self.edited_card(side, t, ink, cx);
        let starred = conv.bookmarks.contains(&turn.started);
        let more = self
            .message_menu(side, format!("more-{side}-{t}"), &answer, ink, cx)
            .map(|menu| div().when(!last && !pointed, |s| s.invisible()).child(menu));
        let line = h_flex()
            .h(ink.size(24.))
            .ml(px(-6.))
            .gap(px(4.))
            .text_color(ink.mute)
            .when(changed > 0 && turn.edited.files.is_empty(), |s| {
                let files = if changed == 1 { "file" } else { "files" };
                s.child(
                    Button::new(("changed", t))
                        .ghost()
                        .xsmall()
                        .disabled(side != 0)
                        .child(
                            div()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(format!("{changed} {files} changed")),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.pane != Some("changes") {
                                this.act(Act::Pane("changes"), window, cx)
                            }
                        })),
                )
            })
            .when(!answer.is_empty(), |s| {
                s.child(
                    div().when(!last && !pointed, |s| s.invisible()).child(
                        Button::new(("copy", t))
                            .ghost()
                            .xsmall()
                            .child(Icon::new(GIcon::Copy).size(px(14.)).text_color(ink.mute))
                            .tooltip("Copy")
                            .on_click(move |_, _, cx| flash::copy(answer.clone(), cx)),
                    ),
                )
            })
            .when(self.prefs.shows("bookmark"), |s| {
                s.child({
                    div()
                        .when(!starred && !last && !pointed, |s| s.invisible())
                        .child(
                            Button::new(("bookmark", t))
                                .ghost()
                                .xsmall()
                                .child(
                                    Icon::new(if starred {
                                        GIcon::StarFill
                                    } else {
                                        GIcon::Star
                                    })
                                    .size(px(14.))
                                    .text_color(ink.mute),
                                )
                                .tooltip(if starred {
                                    "Remove bookmark"
                                } else {
                                    "Bookmark turn"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_bookmark(side, t, window, cx)
                                })),
                        )
                })
            })
            .when(again && turn.broke(), |s| {
                let target = (conv.key, turn.started);
                s.child(
                    Button::new(("retry-model", t))
                        .ghost()
                        .xsmall()
                        .label("Retry with another model")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.act(Act::Pick(Kinds::Models), window, cx);
                            if let Some(picker) = &mut this.picker {
                                picker.retry_turn = Some(target);
                            }
                        })),
                )
            })
            .when(again, |s| {
                s.child(
                    Button::new(("retry", t))
                        .ghost()
                        .xsmall()
                        .child(Icon::new(GIcon::Refresh).size(px(14.)).text_color(ink.mute))
                        .tooltip("Try again")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.act(Act::Slash("retry".into()), window, cx)
                        })),
                )
            })
            .children(more)
            .child(self.page_reply(side, t, ink, cx));
        v_flex()
            .gap(px(8.))
            .children(card)
            .child(line)
            .into_any_element()
    }

    fn item(
        &self,
        side: usize,
        t: usize,
        i: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conv = self.conv_at(side);
        let item: &Item = &conv.turns[t].items[i];
        let id = |what: &str| {
            let session = conv.session.as_deref().unwrap_or("new");
            SharedString::from(format!("{what}-{session}-{t}-{i}"))
        };
        match &item.kind {
            Kind::User { text, files } => {
                let prompt = Prompt::new(text.clone(), files.clone());
                let tools = self.reuses(side, (t, i), prompt, ink, cx);
                let lit = self.find_lit(side, (t, i), text, ink);
                let shown = (!files.is_empty())
                    .then(|| self.sent(format!("sent-{side}-{t}-{i}"), files, ink, cx));
                self.asked(side, id("asked"), text, shown, Some(tools), lit, ink, cx)
                    .into_any_element()
            }
            Kind::Text(text) => {
                let offer = match conv.turns.get(t + 1) {
                    _ if self.find.is_some() || !self.prefs.shows("answer_buttons") => None,
                    None => self.offer(side),
                    Some(next) => conv.turns[t].offer().filter(|offer| next.took(offer)),
                };
                let offer = offer.filter(|offer| offer.item == i);
                let text = offer.as_ref().map_or(text, |offer| &offer.asked);
                div()
                    .text_size(ink.size(16.))
                    .line_height(ink.size(27.))
                    .child(reply(id("text"), text, &conv.cwd, cx))
                    .into_any_element()
            }
            Kind::Compacted(shrunk) => {
                let open = self.unfolded(side, t, i);
                let opens = !shrunk.summary.is_empty();
                let line = || div().flex_1().h(px(1.)).bg(ink.line);
                v_flex()
                    .py(px(8.))
                    .child(
                        h_flex()
                            .id(id("compacted"))
                            .group("compacted")
                            .h(ink.row(26.))
                            .gap(px(12.))
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(line())
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap(px(8.))
                                    .child(div().text_color(ink.text).child(
                                        match shrunk.after > 0. {
                                            true => "Context compacted",
                                            false => "Continued from a short note",
                                        },
                                    ))
                                    .when(shrunk.before > 0. && shrunk.after > 0., |s| {
                                        s.child(format!(
                                            "{} to {}",
                                            tokens(shrunk.before),
                                            tokens(shrunk.after)
                                        ))
                                    })
                                    .when(opens, |s| {
                                        s.child(Self::chevron(
                                            open,
                                            self.turning(side, Row::Item(t, i), ink),
                                            "compacted",
                                            ink,
                                        ))
                                    }),
                            )
                            .child(line())
                            .when(opens, |s| {
                                s.cursor_pointer().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.toggle(side, Row::Item(t, i), cx);
                                        this.refocus(window, cx)
                                    },
                                ))
                            }),
                    )
                    .when(open && opens, |s| {
                        let summary = div()
                            .pt(px(8.))
                            .text_size(ink.size(14.))
                            .line_height(ink.size(23.))
                            .text_color(ink.mute)
                            .child(markdown(id("summary"), &shrunk.summary, cx));
                        s.child(self.dropped(side, Row::Item(t, i), summary, ink))
                    })
                    .into_any_element()
            }
            Kind::Card(spec) => crate::command_ui::card_view(spec, ink).into_any_element(),
            Kind::Fresh => ruled("New conversation", ink),
            Kind::Goal(note) => {
                let line = || div().flex_1().min_w(px(12.)).h(px(1.)).bg(ink.line);
                let (title, goal) = (note.title.clone(), note.id.clone());
                h_flex()
                    .id(id("goal"))
                    .w_full()
                    .min_w_0()
                    .py(px(8.))
                    .gap(px(12.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.open_goal(&title, &goal, window, cx)
                    }))
                    .child(line())
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap(px(8.))
                            .child(Icon::new(GIcon::Chart).size(px(14.)).flex_none())
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(ink.text)
                                    .child("Continuing goal"),
                            )
                            .when(!note.title.is_empty(), |s| {
                                s.child(div().min_w_0().truncate().child(note.title.clone()))
                            })
                            .when_some(note.count, |s, (done, total)| {
                                s.child(div().flex_none().child(format!("{done} of {total}")))
                            }),
                    )
                    .child(line())
                    .into_any_element()
            }
            Kind::Relay {
                from,
                name,
                text,
                files,
            } => {
                let chat = self.sessions.iter().find(|s| s.id == *from);
                let title = chat.map(|s| &s.title).or(name.as_ref()).unwrap_or(from);
                let title = match title.char_indices().nth(40) {
                    Some((cut, _)) if !self.unfolded(side, t, i) => {
                        format!("{}…", title[..cut].trim_end())
                    }
                    _ => title.to_string(),
                };
                let source = name.as_ref().map(|_| from.clone());
                let soft = ink.text.blend(ink.mute.opacity(0.5));
                let detail = v_flex()
                    .px(px(14.))
                    .pt(px(10.))
                    .pb(px(14.))
                    .gap(px(12.))
                    .text_size(ink.size(14.))
                    .line_height(ink.size(22.))
                    .child(prose(id("relay"), text, soft, None, cx))
                    .when(!files.is_empty(), |s| {
                        let name = format!("told-{side}-{t}-{i}");
                        s.child(self.sent(name, files, ink, cx))
                    })
                    .when_some(source, |s, source| {
                        s.child(
                            h_flex().child(
                                Button::new(id("source"))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(GIcon::ArrowUp).text_color(ink.mute))
                                    .label("Open chat")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.at = side;
                                        this.act(Act::Open(source.clone()), window, cx)
                                    })),
                            ),
                        )
                    })
                    .into_any_element();
                let glyph = Icon::new(GIcon::Message).size(px(14.)).into_any_element();
                let said = first_line(text);
                self.step(
                    (side, t, i),
                    glyph,
                    format!("Message from {title}").into_any_element(),
                    said,
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Report(report) => {
                let color = if report.failed && !report.stopped() {
                    ink.del
                } else {
                    ink.mute
                };
                let (icon, name) = match report.event {
                    true => (GIcon::SquareTerminal, report.name.clone()),
                    false => (GIcon::Bot, format!("Subagent {}", report.name)),
                };
                let glyph = Icon::new(icon).size(px(14.)).text_color(color);
                let turn = &conv.turns[t];
                let mut note = String::new();
                if report.stopped() {
                    if !turn.all_like(i, Report::stopped) {
                        note.push_str(", stopped");
                    }
                } else if report.failed
                    && !report.event
                    && !turn.all_like(i, |r| r.failed && !r.stopped())
                {
                    note.push_str(", failed");
                }
                if report.took > 0 {
                    note = format!("{note}, {}", took(report.took));
                }
                let title = h_flex()
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().child(note));
                let soft = ink.text.blend(ink.mute.opacity(0.5));
                let detail = v_flex()
                    .map(|s| match report.event {
                        true => s
                            .pl(px(24.))
                            .pt(px(8.))
                            .text_size(ink.size(15.))
                            .line_height(ink.size(24.))
                            .child(verbatim(id("report"), "", &report.text, cx)),
                        false => s
                            .px(px(14.))
                            .pt(px(10.))
                            .pb(px(14.))
                            .text_size(ink.size(14.))
                            .line_height(ink.size(22.))
                            .child(prose(id("report"), &report.text, soft, None, cx)),
                    })
                    .gap(px(12.))
                    .when(!report.files.is_empty(), |s| {
                        s.child(self.sent(format!("report-{side}-{t}-{i}"), &report.files, ink, cx))
                    })
                    .into_any_element();
                let glyph = glyph.into_any_element();
                let summary = report.summary.clone();
                self.step(
                    (side, t, i),
                    glyph,
                    title.into_any_element(),
                    summary,
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Notice { text, .. } if crate::limits::parse(text).is_some() => {
                if !self.prefs.limits_shown() {
                    div().into_any_element()
                } else {
                    match crate::limits::parse(text) {
                        Some(limit) => self.limit_card(side, t, i, &limit, ink, cx),
                        None => div().into_any_element(),
                    }
                }
            }
            Kind::Notice { level, text } if text.starts_with(HEADS_UP) => {
                let color = match level {
                    Level::Info => ink.warn,
                    Level::Warn | Level::Error => ink.del,
                };
                let said = text.trim_start_matches(HEADS_UP);
                let mut said = said.trim_start_matches([',', ' ']).to_string();
                if let Some(first) = said.get(..1).map(str::to_uppercase) {
                    said.replace_range(..1, &first);
                }
                h_flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(ink.size(13.))
                    .line_height(ink.size(20.))
                    .text_color(ink.mute)
                    .child(
                        div()
                            .size(px(16.))
                            .mt(px(3.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(GIcon::Clock).size(px(14.)).text_color(color)),
                    )
                    .child(div().min_w_0().flex_1().child(said))
                    .child(
                        Button::new(id("limits"))
                            .ghost()
                            .xsmall()
                            .label("See limits")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_limits(side, cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            Kind::Notice {
                level: Level::Info,
                text,
            } if text.starts_with(CARD) => {
                card(id("card").into(), text, ink, cx).into_any_element()
            }
            Kind::Notice { text, .. } if text.contains("\n  Run /models to switch") => {
                let mut lines = text.lines().map(str::trim);
                let title = lines.next().unwrap_or_default();
                let about = lines.next().unwrap_or_default().to_string();
                v_flex()
                    .gap(px(4.))
                    .items_start()
                    .child(
                        div()
                            .text_color(ink.del)
                            .child(title.trim_start_matches(['\u{2717}', ' ']).to_string()),
                    )
                    .child(div().text_color(ink.mute).child(about))
                    .child(
                        Button::new(("switch-model", t))
                            .small()
                            .label("Change model")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.at = side;
                                this.act(Act::Pick(Kinds::Models), window, cx)
                            })),
                    )
                    .into_any_element()
            }
            Kind::Notice { text, .. } if model::is_resume(text) => ruled(text.clone(), ink),
            Kind::Notice { text, .. } if text.starts_with(CACHE_MISS) => {
                let lit = self.find_lit(side, (t, i), text, ink);
                let line = || div().flex_1().min_w(px(12.)).h(px(1.)).bg(ink.line);
                h_flex()
                    .w_full()
                    .py(px(8.))
                    .gap(px(12.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(line())
                    .child(
                        div().min_w_0().child(
                            SelectableText::new(id("notice"), text.clone())
                                .highlights(lit)
                                .selection_color(cx.theme().selection),
                        ),
                    )
                    .child(line())
                    .into_any_element()
            }
            Kind::Notice { level, text } => div()
                .text_size(ink.size(14.))
                .line_height(ink.size(22.))
                .text_color(match level {
                    Level::Error => ink.del,
                    Level::Warn => ink.warn,
                    Level::Info => ink.text,
                })
                .child(if *level == Level::Info && text.contains('\n') {
                    crate::command_ui::notice_card(id("notice"), text, ink).into_any_element()
                } else {
                    let lit = self.find_lit(side, (t, i), text, ink);
                    div()
                        .child(
                            SelectableText::new(id("notice"), text.clone())
                                .highlights(lit)
                                .selection_color(cx.theme().selection),
                        )
                        .into_any_element()
                })
                .into_any_element(),
            Kind::Thinking(text) => {
                let live = conv.turns[t].running && i + 1 == conv.turns[t].items.len();
                let glyph = Icon::new(GIcon::Effort).size(px(14.)).into_any_element();
                let title = if live { "Thinking" } else { "Thought" }.into_any_element();
                let thought = div()
                    .text_size(ink.size(14.))
                    .line_height(ink.size(22.))
                    .child(prose(id("think"), text, ink.mute, None, cx));
                if conv.turns[t].only_thought() && !conv.turns[t].running {
                    return thought.into_any_element();
                }
                let detail = thought.pl(px(24.)).pt(px(4.)).into_any_element();
                self.step(
                    (side, t, i),
                    glyph,
                    title,
                    String::new(),
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Tool(tool) => {
                let asking = !tool.done && conv.ask.is_some();
                let glyph = if tool.failed {
                    Icon::new(GIcon::CircleX)
                        .size(px(14.))
                        .text_color(ink.del)
                        .into_any_element()
                } else if tool.done || asking || conv.turns[t].running {
                    match tool_brand(tool) {
                        Some(brand) => brands::mark(brands::path(brand), 14., ink)
                            .text_color(ink.mute)
                            .into_any_element(),
                        None => Icon::new(tool_icon(tool)).size(px(14.)).into_any_element(),
                    }
                } else {
                    spinner(ink.mute).into_any_element()
                };
                if let Some(handoff) = tool.handoff() {
                    return self.handed((side, t, i), tool, handoff, ink, cx);
                }
                let subject = tool.subject();
                let shell = tool.shell();
                let inline_diff = (!tool.failed)
                    .then(|| crate::watch::inline_patch(tool))
                    .flatten();
                let live_tail = (!tool.done && !tool.tail.is_empty()).then(|| tool.tail.join("\n"));
                let input = if inline_diff.is_some() && !shell {
                    String::new()
                } else {
                    tool.told()
                };
                let output = match (&inline_diff, &live_tail) {
                    (Some(patch), _) => patch.as_str(),
                    (None, Some(tail)) if tool.said().is_empty() => tail.as_str(),
                    _ => tool.said(),
                };
                let whole = conv.turns[t].items[i].whole;
                let (asked, said) = (
                    opening(&input),
                    if inline_diff.is_some() {
                        starting(output, OUTPUT_ROWS)
                    } else if live_tail.is_some() && tool.said().is_empty() {
                        ending(output)
                    } else {
                        shown(tool)
                    },
                );
                let clipped = asked.len() < input.len() || said.len() < output.len();
                let (asked, said) = match whole {
                    true => (input.as_str(), output),
                    false => (asked, said),
                };
                let titled = tool.verb().is_none()
                    && !input.contains('\n')
                    && input.chars().count() <= TITLED;
                let asks = !(asked.trim().is_empty() || titled && !output.is_empty());
                let language = if shell { "bash" } else { "" };
                let lines = if asks { input.lines().count() } else { 0 } + output.lines().count();
                let copied = self
                    .unfolded(side, t, i)
                    .then(|| match output.is_empty() {
                        true if shell => subject.clone(),
                        true => input.clone(),
                        false => output.to_string(),
                    })
                    .filter(|text| !text.is_empty());
                let detail = div()
                    .id(id("detail"))
                    .group("card")
                    .relative()
                    .my(px(4.))
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.code)
                    .text_color(ink.text)
                    .when(asks, |s| {
                        s.child(div().px(px(14.)).py(px(10.)).child(verbatim(
                            id("command"),
                            language,
                            asked,
                            cx,
                        )))
                    })
                    .when(!said.is_empty(), |s| {
                        s.child(
                            div()
                                .when(asks, |s| s.border_t_1().border_color(ink.line))
                                .child(if inline_diff.is_some() {
                                    diff_view(said, ink).into_any_element()
                                } else {
                                    div()
                                        .px(px(14.))
                                        .py(px(10.))
                                        .child(verbatim(id("output"), tool.language(), said, cx))
                                        .into_any_element()
                                }),
                        )
                    })
                    .when_some(tool.exit.clone(), |s, exit| {
                        s.child(
                            div()
                                .px(px(14.))
                                .pb(px(10.))
                                .font_family(ink.mono.clone())
                                .text_size(ink.mono_size)
                                .text_color(ink.del)
                                .child(exit),
                        )
                    })
                    .when(clipped, |s| {
                        s.child(
                            div()
                                .id(id("whole"))
                                .px(px(14.))
                                .py(px(7.))
                                .border_t_1()
                                .border_color(ink.line)
                                .cursor_pointer()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .hover(|s| s.text_color(ink.text))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_whole(side, t, i, cx);
                                    this.refocus(window, cx)
                                }))
                                .child(match (whole, lines) {
                                    (true, _) => "Show less".to_string(),
                                    (false, 0..=2) => "Show all".to_string(),
                                    (false, lines) => format!("Show all {lines} lines"),
                                }),
                        )
                    })
                    .when_some(copied, |s, text| {
                        s.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .rounded(ink.round)
                                .bg(ink.code)
                                .invisible()
                                .group_hover("card", |s| s.visible())
                                .child(
                                    Button::new(id("copy-card"))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(GIcon::Copy).text_color(ink.mute))
                                        .tooltip("Copy")
                                        .on_click(move |_, _, cx| flash::copy(text.clone(), cx)),
                                ),
                        )
                    });
                let detail = crate::quote::selectable(detail, side, cx).into_any_element();
                let mut lines = tool.lines(self.prefs.steps().hidden).into_iter();
                let (first_verb, title, about) = lines.next().unwrap_or_default();
                let glyph = match first_verb {
                    Some(_) if !tool.failed && (tool.done || asking) => {
                        line_glyph(first_verb, &title, &about, ink)
                    }
                    _ => glyph,
                };
                let last = lines.len();
                let more = lines.enumerate().map(|(n, (verb, title, about))| {
                    let fault = tool.fault().filter(|_| n + 1 == last);
                    let sub_glyph = line_glyph(verb, &title, &about, ink);
                    h_flex()
                        .h(ink.row(26.))
                        .min_w_0()
                        .gap(px(8.))
                        .child(
                            div()
                                .size(px(16.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(sub_glyph),
                        )
                        .child(div().flex_none().child(title))
                        .when(!about.is_empty(), |s| {
                            s.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(ink.mono.clone())
                                    .text_size(ink.mono_size)
                                    .child(about),
                            )
                        })
                        .children(fault.map(|f| faulted(f, ink)))
                        .into_any_element()
                });
                let mut under: Vec<AnyElement> = Vec::new();
                if self.prefs.shows("previews") && !self.unfolded(side, t, i) {
                    let seen: Vec<String> = if !tool.done && !tool.tail.is_empty() {
                        tool.tail.iter().rev().take(3).rev().cloned().collect()
                    } else {
                        tool.glimpse()
                    };
                    if !seen.is_empty() {
                        let seen = seen.into_iter().map(|line| div().truncate().child(line));
                        under.push(
                            v_flex()
                                .ml(px(24.))
                                .mb(px(6.))
                                .min_w_0()
                                .font_family(ink.mono.clone())
                                .text_size(ink.mono_size)
                                .line_height(ink.size(19.))
                                .text_color(ink.mute)
                                .children(seen)
                                .into_any_element(),
                        );
                    }
                }
                under.extend(more);
                let title = title.into_any_element();
                let step = self.step((side, t, i), glyph, title, about, under, detail, ink, cx);
                if tool.images.is_empty() {
                    return step;
                }
                v_flex()
                    .child(step)
                    .child(self.pictures((side, t, i), &tool.images, ink, cx))
                    .into_any_element()
            }
        }
    }

    fn handed(
        &self,
        (side, t, i): (usize, usize, usize),
        tool: &Tool,
        handoff: crate::shell::Handoff,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = |what: &str| SharedString::from(format!("{what}-{side}-{t}-{i}"));
        let glyph = match (tool.done, tool.failed) {
            (_, true) => Icon::new(GIcon::CircleX)
                .size(px(14.))
                .text_color(ink.del)
                .into_any_element(),
            (true, _) => Icon::new(GIcon::Subagents).size(px(14.)).into_any_element(),
            _ => spinner(ink.mute).into_any_element(),
        };
        let title = match handoff.name.as_str() {
            "" | "sidekick" => "Sidekick".to_string(),
            name => format!("Sidekick {name}"),
        };
        let part = |label: &'static str, text: AnyElement| {
            v_flex()
                .min_w_0()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(label),
                )
                .child(text)
        };
        let soft = ink.text.blend(ink.mute.opacity(0.5));
        let report = tool.said().trim();
        let answer = match tool.failed {
            true => ("Failed", ink.del),
            false => ("Report", ink.text),
        };
        let detail = v_flex()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(14.))
            .gap(px(14.))
            .text_size(ink.size(14.))
            .line_height(ink.size(22.))
            .child(part(
                "Brief",
                prose(id("brief"), &handoff.brief, soft, None, cx).into_any_element(),
            ))
            .when(!report.is_empty(), |s| {
                let said = prose(id("answer"), report, answer.1, None, cx);
                s.child(part(answer.0, said.into_any_element()))
            })
            .into_any_element();
        let summary = first_line(&handoff.brief);
        self.step(
            (side, t, i),
            glyph,
            title.into_any_element(),
            summary,
            Vec::new(),
            detail,
            ink,
            cx,
        )
    }

    fn pictures(
        &self,
        (side, t, i): (usize, usize, usize),
        images: &[Picture],
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        self.thumbnails(format!("seen-{side}-{t}-{i}"), images.to_vec(), ink, cx)
            .pl(px(24.))
            .pt(px(4.))
            .pb(px(8.))
    }

    fn sent(&self, name: String, files: &[PathBuf], ink: &Ink, cx: &mut Context<Self>) -> Div {
        self.thumbnails(name, lens::sized(files), ink, cx)
    }

    fn to_background(&self, side: usize, cx: &mut Context<Self>) -> Button {
        Button::new(("background", side))
            .ghost()
            .xsmall()
            .label("Run in background")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.at = side;
                this.act(Act::Background, window, cx)
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &self,
        (side, t, i): (usize, usize, usize),
        glyph: AnyElement,
        title: AnyElement,
        summary: String,
        under: Vec<AnyElement>,
        detail: AnyElement,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.unfolded(side, t, i);
        let conv = self.conv_at(side);
        let turn = &conv.turns[t];
        let kind = &turn.items[i].kind;
        let active_step = matches!(kind, Kind::Tool(tool) if !tool.done);
        let waiting = active_step && conv.ask.is_some();
        let timed_below = turn.running
            && matches!(kind, Kind::Tool(tool)
                if !tool.done && tool.began < turn.started + 5000);
        let spent = turn
            .spent(&[i])
            .filter(|s| !waiting && !timed_below && *s != summary);
        let spoken = matches!(kind, Kind::Relay { .. });
        let boxed = spoken
            || matches!(kind, Kind::Report(report) if !report.event)
            || matches!(kind, Kind::Tool(tool) if tool.handoff().is_some());
        let summary = if open && spoken {
            String::new()
        } else {
            summary
        };
        let lit = self.find_title(side, (t, i), &summary, ink);
        let fault = match kind {
            Kind::Tool(tool) if tool.lines(self.prefs.steps().hidden).len() == 1 => tool.fault(),
            _ => None,
        };
        let beside = match kind {
            Kind::Tool(tool) if crate::watch::opens(tool) => {
                let (key, id) = (conv.key, tool.id.clone());
                Some(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover("step", |s| s.visible())
                        .child(
                            Button::new(SharedString::from(format!("beside-{side}-{t}-{i}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(GIcon::Columns).text_color(ink.mute))
                                .tooltip("Open on the side")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.at = side;
                                    this.open_step(key, id.clone(), window, cx)
                                })),
                        ),
                )
            }
            _ => None,
        };
        v_flex()
            .when(boxed, |s| {
                s.rounded(ink.round)
                    .border(ink.edge)
                    .border_color(ink.line)
                    .bg(ink.frame)
            })
            .child(
                h_flex()
                    .id(SharedString::from(format!("step-{t}-{i}")))
                    .group("step")
                    .h(ink.row(if boxed { 32. } else { 26. }))
                    .when(boxed, |s| {
                        s.px(px(12.))
                            .text_size(ink.size(13.))
                            .when(open, |s| s.border_b_1().border_color(ink.line))
                    })
                    .min_w_0()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text_color(if open { ink.text } else { ink.mute })
                    .hover(|s| s.text_color(ink.text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(side, Row::Item(t, i), cx);
                        this.refocus(window, cx)
                    }))
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(glyph),
                    )
                    .child(
                        div()
                            .map(|s| match boxed && !spoken {
                                true => s.min_w_0(),
                                false => s.flex_none(),
                            })
                            .when(active_step, |s| s.text_color(ink.text))
                            .child(title),
                    )
                    .when(!summary.is_empty(), |s| {
                        s.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .map(|s| match spoken {
                                    true => s.text_color(ink.mute),
                                    false => {
                                        s.font_family(ink.mono.clone()).text_size(ink.mono_size)
                                    }
                                })
                                .child(match active_step && !waiting && lit.is_empty() {
                                    true => swept(summary.to_string(), ink),
                                    false => StyledText::new(summary)
                                        .with_highlights(lit)
                                        .into_any_element(),
                                }),
                        )
                    })
                    .children(fault.map(|f| faulted(f, ink)))
                    .children(spent.map(|s| timed(s, ink)))
                    .when(
                        conv.waits()
                            && !waiting
                            && matches!(kind, Kind::Tool(tool) if !tool.done && tool.shell()),
                        |s| s.child(self.to_background(side, cx)),
                    )
                    .child(Self::chevron(
                        open,
                        self.turning(side, Row::Item(t, i), ink),
                        "step",
                        ink,
                    ))
                    .children(beside),
            )
            .when(!under.is_empty(), |s| {
                s.child(
                    v_flex()
                        .id(SharedString::from(format!("under-{t}-{i}")))
                        .min_w_0()
                        .cursor_pointer()
                        .text_color(if open { ink.text } else { ink.mute })
                        .hover(|s| s.text_color(ink.text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle(side, Row::Item(t, i), cx);
                            this.refocus(window, cx)
                        }))
                        .children(under),
                )
            })
            .when(open, |s| {
                s.child(self.dropped(side, Row::Item(t, i), detail, ink))
            })
            .into_any_element()
    }

    pub fn choices_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picker.as_ref()?;
        if self.join_ready() {
            return None;
        }
        let split = picker.kind == Kinds::Split;
        let share = 0.45;
        let agents = picker.kind == Kinds::Subagents;
        let fonts = matches!(picker.kind, Kinds::TextFonts | Kinds::CodeFonts);
        let models = matches!(picker.kind, Kinds::Models | Kinds::Part(_));
        let empty = self.search.read(cx).value().trim().is_empty();
        let laned = match picker.kind {
            Kinds::Models => picker.lane != RECENT && empty,
            Kinds::Part(at) => self.part_lanes(at).len() > 1 && empty,
            _ => false,
        };
        let retry = laned
            && matches!(picker.shown.as_slice(), [c] if matches!(c.act, Act::RefreshModels(_)));
        if retry && self.wanted_lane.as_ref() == Some(&picker.lane) && self.cataloguing {
            return Some(
                div()
                    .p(px(18.))
                    .text_color(ink.mute)
                    .child("Loading models…")
                    .into_any_element(),
            );
        }
        if picker.shown.is_empty() {
            let said = match picker.kind {
                kind if kind.inline() => return None,
                Kinds::Models if self.machines.unlisted.is_some() => {
                    self.machines.unlisted.clone().unwrap_or_default()
                }
                Kinds::Models if self.cataloguing => match &self.machines.catalog_of {
                    Some(machine) => format!("Loading models from {machine}…"),
                    None => "Loading models…".to_string(),
                },
                Kinds::Branches if !self.branches_loaded() => "Loading branches…".into(),
                Kinds::Models if self.search.read(cx).value().trim().is_empty() => NO_MODEL.into(),
                Kinds::Accounts if self.accounts.loading => "Loading accounts…".into(),
                Kinds::Bindable | Kinds::Placeable if self.commands.is_empty() => {
                    "Start a chat to use slash commands".into()
                }
                _ if picker.seek.is_some() => return None,
                Kinds::Undo | Kinds::History if self.search.read(cx).value().is_empty() => {
                    "No messages yet".into()
                }
                Kinds::Roam => self.machines.told(),
                Kinds::Connect => self.join_said()?,
                Kinds::Password => "Used once to add your SSH key there. It is not saved.".into(),
                Kinds::Machines if self.search.read(cx).value().is_empty() => {
                    "Type the machine as user@host".into()
                }
                Kinds::Stash if self.search.read(cx).value().is_empty() => {
                    "Nothing is stashed".into()
                }
                _ => "Nothing matches".into(),
            };
            return Some(
                div()
                    .px(px(16.))
                    .py(px(14.))
                    .text_color(ink.mute)
                    .child(said)
                    .into_any_element(),
            );
        }
        let filled = split || models || Self::place_kind(picker.kind) || self.search_inside();
        let mut body = v_flex()
            .id("choices")
            .when(!filled, |s| s.max_h(px((self.tall * 0.55).max(240.))))
            .when(filled, |s| s.flex_1().min_h_0())
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .p(px(8.))
            .when(agents, |s| s.mt(px(8.)).pt(px(0.)));
        let trouble = match picker.kind {
            Kinds::Models if retry => Some(
                self.machines
                    .unlisted
                    .clone()
                    .unwrap_or_else(|| "No models loaded".into()),
            ),
            Kinds::Connect => self.join_said(),
            kind => self.machines.trouble(kind),
        };
        body = body.children(trouble.map(|why| {
            div()
                .flex_none()
                .px(px(10.))
                .pt(ink.gap(6.))
                .pb(ink.gap(10.))
                .text_color(ink.mute)
                .child(why)
        }));
        let start = picker.first_row();
        let end = picker.shown.len().min(start + ROWS_SHOWN);
        let more = picker.shown.len() - (end - start);
        let mut group = "";
        for (i, choice) in picker.shown.iter().enumerate().take(end).skip(start) {
            let act = choice.act.clone();
            let state = match &choice.act {
                Act::RunOn(place) if picker.kind == Kinds::Runs && self.runs_here(place) => {
                    Some(Icon::new(GIcon::Check).size(px(14.)).into_any_element())
                }
                Act::Beside(id) | Act::Below(id) | Act::Open(id) => self.state(id, &ink),
                _ => None,
            };
            let logo = match &choice.act {
                Act::Model(from, id) if models => {
                    let brand = match laned && picker.lane.starts_with(MIXED) {
                        true => brands::provider(from, &choice.detail),
                        false => brands::model(id, &choice.title, from),
                    };
                    Some(brands::logo(brand, 15., &ink))
                }
                Act::Part(provider, _, id) => {
                    let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
                    let brand =
                        brands::model(raw, &choice.title, provider.as_deref().unwrap_or(""));
                    Some(brands::logo(brand, 15., &ink))
                }
                Act::RefreshModels(_) => {
                    Some(brands::mark(GIcon::Refresh.path(), 15., &ink).into_any_element())
                }
                Act::Connect(id) if models && id.is_empty() => {
                    Some(brands::mark(GIcon::Globe.path(), 15., &ink).into_any_element())
                }
                Act::Connect(id) if models => {
                    Some(brands::logo(brands::provider(id, &choice.title), 15., &ink))
                }
                _ => None,
            };
            let run = match &choice.act {
                Act::Subagent(run) if choice.group == "Working" => Some(run.clone()),
                _ => None,
            };
            let asked = run.as_ref().and_then(|run| self.stopping.get(run));
            let refused = asked.and_then(Clone::clone);
            let stop = run.map(|run| {
                let going = matches!(asked, Some(None));
                let keys = prefs::label("secondary-backspace");
                let button = Button::new(("stop-one", i))
                    .outline()
                    .small()
                    .rounded(ink.round)
                    .label(if going { "Stopping" } else { "Stop" })
                    .disabled(going)
                    .tooltip(format!("Stop only this one ({keys})"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.act(Act::StopSubagents(vec![run.clone()]), window, cx)
                    }));
                div()
                    .flex_none()
                    .w(ink.row(84.))
                    .flex()
                    .justify_end()
                    .when(i != picker.at && asked.is_none(), |s| {
                        s.invisible().group_hover("choice", |s| s.visible())
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(button)
            });
            let slash = choice.title.starts_with('/') && !choice.detail.is_empty();
            let heading = (choice.group != group).then_some(choice.group);
            group = choice.group;
            body = body.child(
                v_flex()
                    .flex_none()
                    .when_some(heading, |s, heading| {
                        s.child(
                            div()
                                .px(px(10.))
                                .pt(ink.gap(14.))
                                .pb(ink.gap(6.))
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(heading),
                        )
                    })
                    .child(
                        h_flex()
                            .id(("choice", i))
                            .group("choice")
                            .when(!agents, |s| s.h(ink.row(34.)))
                            .when(agents, |s| s.min_h(ink.row(34.)).py(ink.gap(6.)))
                            .px(px(10.))
                            .gap(px(10.))
                            .rounded(ink.round)
                            .cursor_pointer()
                            .when(i == picker.at, |s| s.bg(ink.pick))
                            .when(i != picker.at, |s| s.hover(|s| s.bg(ink.hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                            .when(!fonts && !split && !models, |s| {
                                s.child(Icon::new(choice.icon).size(px(16.)).text_color(ink.mute))
                            })
                            .children(logo)
                            .child(
                                div()
                                    .min_w_0()
                                    .when(slash, |s| s.flex_none().max_w(relative(0.5)))
                                    .when(!slash, |s| s.flex_1())
                                    .child(div().truncate().child(choice.title.clone()))
                                    .children(
                                        match &choice.act {
                                            Act::Subagent(run) => self.about_subagent(run),
                                            _ => None,
                                        }
                                        .map(|said| {
                                            div()
                                                .text_size(ink.size(12.))
                                                .text_color(ink.mute)
                                                .line_clamp(2)
                                                .text_ellipsis()
                                                .child(said)
                                        }),
                                    )
                                    .children(refused.map(|why| {
                                        div()
                                            .text_size(ink.size(12.))
                                            .text_color(ink.del)
                                            .child(why)
                                    })),
                            )
                            .children(match &choice.act {
                                Act::Subagent(run) => {
                                    Some(brands::logo(self.subagent_brand(run), 14., &ink))
                                }
                                _ => None,
                            })
                            .when(!laned || matches!(choice.act, Act::Connect(_)), |s| {
                                s.child(
                                    div()
                                        .when(slash, |s| s.flex_1().min_w_0().text_right())
                                        .when(!slash, |s| s.flex_none().max_w(relative(share)))
                                        .when(agents, |s| s.w(px(190.)))
                                        .truncate()
                                        .when(matches!(choice.act, Act::Folder(_)), |s| {
                                            s.text_ellipsis_start()
                                        })
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(choice.detail.clone()),
                                )
                            })
                            .when(models && choice.icon == GIcon::Check, |s| {
                                s.child(Icon::new(GIcon::Check).size(px(14.)))
                            })
                            .children(state)
                            .when(agents && stop.is_none(), |s| {
                                s.child(div().flex_none().w(ink.row(84.)))
                            })
                            .children(stop),
                    ),
            );
        }
        body = body.children((more > 0).then(|| {
            div()
                .flex_none()
                .px(px(10.))
                .py(ink.gap(6.))
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .child(format!("{more} more. Type to narrow the list."))
        }));
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .when(filled, |s| s.flex_1().min_h_0())
                .child(body)
                .vertical_scrollbar(&picker.scroll)
                .into_any_element(),
        )
    }

    pub fn search_row(&self, kind: Kinds, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let input = Input::new(&self.search)
            .appearance(false)
            .text_size(ink.size(14.));
        let running = match kind {
            Kinds::Subagents => self.stoppable().len(),
            _ => 0,
        };
        let asking = self
            .stop_asked
            .is_some_and(|at| at.elapsed() < crate::subagents::ASKS);
        h_flex()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(input))
            .when(running > 1, |s| {
                let mark = if asking { "?" } else { "" };
                s.child(
                    Button::new("stop-all")
                        .ghost()
                        .small()
                        .flex_none()
                        .rounded(ink.round)
                        .when(asking, |b| b.text_color(ink.del))
                        .label(format!("Stop all {running}{mark}"))
                        .on_click(cx.listener(|this, _, _, cx| this.stop_all(cx))),
                )
            })
    }

    fn chip(
        &self,
        id: (&'static str, usize),
        logo: Option<AnyElement>,
        label: String,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ring = cx.theme().ring;
        let entering = kind == Kinds::Models && self.conv_at(id.1).pending_pick.is_some();
        let text: AnyElement = if entering && ink.moves {
            div()
                .min_w_0()
                .truncate()
                .child(label)
                .with_animation(
                    SharedString::from(format!("chip-next-{}-{}", id.0, id.1)),
                    Animation::new(motion::QUICK),
                    |s, along| s.opacity(along).left(px(5. * (1. - along))),
                )
                .into_any_element()
        } else {
            div().min_w_0().truncate().child(label).into_any_element()
        };
        div()
            .id(id)
            .h(ink.row(28.))
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(300.))
            .px(px(8.))
            .gap(px(7.))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .flex()
            .items_center()
            .rounded(ink.round)
            .text_color(ink.mute)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover).text_color(ink.text))
            .children(logo)
            .child(text)
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
    }

    fn place_picker(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        if !self.near || self.at != side {
            return None;
        }
        let room = (self.span(side) - 56.).clamp(200., self.prefs.width().1);
        let folders = picker.kind == Kinds::Folders;
        let panel = h_flex()
            .items_start()
            .w(px(room.min(if folders { 620. } else { 460. })))
            .when(folders, |s| s.h(px(380.)))
            .border(ink.edge)
            .border_color(ink.line)
            .rounded(ink.round)
            .bg(ink.frame)
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(folders, |s| {
                s.child(self.place_column(picker.kind, ink, cx))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(folders, |s| s.h_full())
                    .child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .pt(px(8.))
                            .child(self.search_row(picker.kind, ink, cx)),
                    )
                    .children(self.choices_list(cx)),
            );
        let menu = anchored()
            .anchor(Anchor::BottomLeft)
            .snap_to_window_with_margin(px(8.))
            .child(risen(("place-in", side), panel, ink.moves));
        Some(
            div()
                .absolute()
                .top(px(-8.))
                .left_0()
                .child(deferred(menu).with_priority(1))
                .into_any_element(),
        )
    }

    pub(crate) fn slot_name(slot: &Value) -> (String, String) {
        let id = slot["value"].as_str().unwrap_or_default();
        let mut options = slot["options"].as_array().into_iter().flatten();
        let name = options
            .find(|o| o["id"] == id)
            .and_then(|o| o["name"].as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id);
        (id.to_string(), name.to_string())
    }

    fn slot_chips(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let slots = self.slots(conv);
        if slots.is_empty() {
            return None;
        }
        let active_key = conv
            .turns
            .last()
            .and_then(|turn| turn.active_sidekick())
            .map(|sidekick| if sidekick { "sidekick" } else { "lead" });
        let mut names = h_flex().min_w_0().gap(px(5.));
        let mut told = Vec::new();
        for (i, slot) in slots.iter().enumerate() {
            let (id, name) = Self::slot_name(slot);
            let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
            let short = name.strip_prefix("Claude ").unwrap_or(&name).to_string();
            let label = slot["label"].as_str().unwrap_or_default();
            let from = self.slot_provider(conv, i, &id);
            told.push(match from.is_empty() {
                true => format!("{label}: {name}"),
                false => format!("{label}: {name} ({from})"),
            });
            if i > 0 {
                names = names.child(div().flex_none().text_color(ink.mute).child("·"));
            }
            let role = slot["key"].as_str().unwrap_or_default();
            let emphasized = active_key.is_some_and(|active| slot["key"].as_str() == Some(active));
            let known = matches!(role, "lead" | "sidekick");
            let dimmed = active_key.is_some() && known && !emphasized;
            let mut group = h_flex()
                .min_w_0()
                .gap(px(4.))
                .child(brands::logo(brands::model(raw, &name, ""), 14., ink))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(if emphasized { ink.text } else { ink.mute })
                        .child(short),
                );
            if dimmed {
                group = group.opacity(0.6);
            }
            let group: AnyElement = if emphasized && ink.moves {
                group
                    .with_animation(
                        SharedString::from(format!("slot-active-{side}-{role}")),
                        Animation::new(motion::QUICK),
                        |s, along| s.opacity(0.6 + 0.4 * along),
                    )
                    .into_any_element()
            } else {
                group.into_any_element()
            };
            let group = div()
                .id(SharedString::from(format!("slot-role-{side}-{i}")))
                .flex_shrink_1()
                .min_w_0()
                .child(group)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.at = side;
                    this.open_picker(Kinds::Part(i), window, cx)
                }));
            names = names.child(group);
        }
        let open = match self.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Part(at)) => Kinds::Part(at),
            _ => Kinds::Part(0),
        };
        let ring = cx.theme().ring;
        let chip = div()
            .id(("part", side))
            .h(ink.row(28.))
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(300.))
            .overflow_hidden()
            .px(px(8.))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .flex()
            .items_center()
            .rounded(ink.round)
            .text_color(ink.mute)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover))
            .child(names)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.open_picker(Kinds::Part(0), window, cx)
            }));
        Some(
            div()
                .relative()
                .min_w_0()
                .child(
                    div()
                        .id(("part-tip", side))
                        .min_w_0()
                        .tooltip(whole(told.join(", ")))
                        .child(chip),
                )
                .children(self.model_menu(side, open, ink, cx))
                .into_any_element(),
        )
    }

    fn slot_cards(&self, side: usize, on: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let ring = cx.theme().ring;
        let conv = self.conv_at(side);
        let slots = self.slots(conv).iter().enumerate();
        let cards = slots.map(|(i, slot)| {
            let (id, name) = Self::slot_name(slot);
            let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
            let label = slot["label"].as_str().unwrap_or_default();
            let from = self.slot_provider(conv, i, &id);
            let heading = match from.is_empty() {
                true => label.to_string(),
                false => format!("{label} · {from}"),
            };
            let short = name.strip_prefix("Claude ").unwrap_or(&name).to_string();
            v_flex()
                .id(("part-card", i))
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(9.))
                .gap(px(4.))
                .tab_index(0)
                .rounded(ink.round)
                .border_1()
                .border_color(if i == on { ink.mute } else { ink.line })
                .when(i == on, |s| s.bg(ink.pick))
                .when(i != on, |s| s.cursor_pointer().hover(|s| s.bg(ink.hover)))
                .focus_visible(|s| s.border_color(ring))
                .child(
                    div()
                        .truncate()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(heading),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(7.))
                        .child(brands::logo(brands::model(raw, &name, ""), 15., ink))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(short),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if i != on {
                        this.at = side;
                        this.open_picker(Kinds::Part(i), window, cx)
                    }
                }))
        });
        h_flex()
            .flex_none()
            .px(px(8.))
            .pt(px(8.))
            .gap(px(8.))
            .children(cards)
    }

    fn model_panel(
        &self,
        side: usize,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<(Div, f32)> {
        let picker = self.picker.as_ref()?;
        if picker.kind != kind || self.at != side {
            return None;
        }
        let laned = self.search.read(cx).value().trim().is_empty();
        let lanes = match kind {
            Kinds::Models => self.lanes(),
            Kinds::Part(at) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let many = lanes.len() > 1;
        let inset = 40.;
        let room = (self.span(side) - 56.).clamp(200., self.prefs.width().1);
        let part = match kind {
            Kinds::Part(at) => Some(at),
            _ => None,
        };
        let width = room.min(if many { 580. } else { 370. });
        let shift = (width + inset - room).clamp(0., inset);
        let snug = many && width < 400.;
        let add = lanes.last().is_some_and(|(id, _)| id == OFFERS);
        let mut column = lanes.into_iter().enumerate().map(|(i, (id, name))| {
            let here = laned && id == picker.lane;
            let logo = match id.as_str() {
                RECENT => brands::mark(GIcon::Clock.path(), 15., ink).into_any_element(),
                OFFERS => brands::mark(GIcon::Plus.path(), 15., ink).into_any_element(),
                _ if id.starts_with(MIXED) => brands::logo(brands::model("", &name, ""), 15., ink),
                _ => brands::logo(brands::provider(&id, &name), 15., ink),
            };
            let mates = self.lane_mates(&id);
            let gone: Vec<(String, String)> = mates
                .iter()
                .map(|p| (text_of(p, "id"), text_of(p, "name")))
                .filter(|(id, _)| kind == Kinds::Models && self.removable(id))
                .map(|(id, name)| match mates.len() {
                    1 => (id, "Disconnect".to_string()),
                    _ => (id, format!("Disconnect {name}")),
                })
                .collect();
            let gone = (!gone.is_empty()).then(|| (cx.weak_entity(), gone));
            let row = lane_row(("lane", i), here, logo, name.clone(), ink)
                .when(snug, |s| s.tooltip(whole(name)))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.show_lane(id.clone(), window, cx)),
                );
            match gone {
                Some((me, gone)) => row
                    .context_menu(move |menu, _, _| {
                        gone.iter().fold(menu, |menu, (id, said)| {
                            menu.item(choice(&me, said.clone(), Act::Disconnect(id.clone())))
                        })
                    })
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });
        let add = if add { column.next_back() } else { None };
        let column = v_flex()
            .flex_none()
            .h_full()
            .w(px(if snug { 52. } else { 184. }))
            .bg(ink.code)
            .child(
                lanes_column(ink)
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .children(column),
            )
            .children(add.map(|row| {
                div()
                    .flex_none()
                    .p(px(8.))
                    .border_t_1()
                    .border_color(ink.line)
                    .child(row)
            }));
        let panel = h_flex()
            .items_start()
            .occlude()
            .w(px(width))
            .h(px(if part.is_some() { 470. } else { 380. }))
            .border(ink.edge)
            .border_color(ink.line)
            .rounded(ink.round)
            .bg(ink.frame)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(many, |s| s.child(column))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(part.map(|at| self.slot_cards(side, at, ink, cx)))
                    .child(
                        h_flex()
                            .flex_none()
                            .pl(px(18.))
                            .pr(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(ink.line)
                            .child(Icon::new(GIcon::Search).size(px(15.)).text_color(ink.mute))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.search)
                                        .appearance(false)
                                        .text_size(ink.size(14.)),
                                ),
                            ),
                    )
                    .children(self.choices_list(cx))
                    .children(part.and_then(|_| {
                        let rows = self.effort_rows(side, picker.level, ink, cx)?;
                        Some(
                            rows.flex_none()
                                .px(px(14.))
                                .py(px(12.))
                                .border_t_1()
                                .border_color(ink.line)
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
                                )
                                .on_mouse_up_out(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
                                ),
                        )
                    })),
            );
        Some((panel, shift))
    }

    fn model_menu(
        &self,
        side: usize,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (panel, shift) = self.model_panel(side, kind, ink, cx)?;
        let menu = anchored()
            .anchor(Anchor::BottomLeft)
            .snap_to_window_with_margin(px(8.))
            .child(risen(("models-in", side), panel, ink.moves));
        Some(
            div()
                .absolute()
                .top(px(-8.))
                .left(px(-shift))
                .child(deferred(menu).with_priority(1))
                .into_any_element(),
        )
    }

    pub fn ends(&self, ink: &Ink, cx: &App) -> (Hsla, Hsla) {
        match self.tints(cx) {
            Some((body, spark)) if cx.theme().mode.is_dark() => {
                (hex(body).blend(ink.text.opacity(0.25)), hex(spark))
            }
            Some((body, spark)) => (hex(body), hex(spark)),
            _ => (cx.theme().primary, cx.theme().primary),
        }
    }

    fn tuning(&self, conv: &Conv) -> String {
        let effort = match self.efforts_of(conv).is_empty() {
            true => String::new(),
            false => effort_name(&conv.effort),
        };
        match (effort.is_empty(), conv.fast) {
            (false, true) => format!("{effort} · Fast"),
            (false, false) => effort,
            (true, true) => "Fast".into(),
            (true, false) => "Standard".into(),
        }
    }

    fn effort_rows(
        &self,
        side: usize,
        at: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let conv = self.conv_at(side);
        let efforts = self.efforts_of(conv);
        let count = efforts.len();
        if count == 0 {
            return None;
        }
        let steps = count.saturating_sub(1).max(1) as f32;
        let level = efforts.get(at);
        let full = level.map(|_| if count > 1 { at as f32 / steps } else { 1. });
        let moves = ink.moves;
        let name = match level {
            Some(level) => effort_name(level),
            None if conv.effort.is_empty() => "Standard".into(),
            None => effort_name(&conv.effort),
        };
        let name = div()
            .relative()
            .font_weight(FontWeight::MEDIUM)
            .child(name)
            .with_animation(
                ("effort-name", at),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                move |s, along| match moves {
                    true => s.opacity(along).top(px(5. * (1. - along))),
                    false => s,
                },
            );
        let track = dial(
            ("dial", side),
            Dial {
                at: full,
                paint: Paint {
                    ends: self.ends(ink, cx),
                    unlit: ink.mute.opacity(0.35),
                    solid: !self.prefs.dithered(),
                },
                thumb: ink.text,
                moves,
            },
        );
        let stops = (0..count).map(|i| {
            div()
                .id(("stop", i))
                .h_full()
                .w(relative(match i == 0 || i + 1 == count {
                    true if count > 1 => 0.5 / steps,
                    _ => 1. / steps,
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.turn_dial(i, cx)),
                )
                .on_mouse_move(cx.listener(move |this, moved: &MouseMoveEvent, _, cx| {
                    if moved.pressed_button == Some(MouseButton::Left) {
                        this.turn_dial(i, cx)
                    }
                }))
        });
        Some(
            v_flex()
                .gap(px(12.))
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_color(ink.mute).child("Effort"))
                        .child(name),
                )
                .child(
                    div()
                        .relative()
                        .h(px(30.))
                        .cursor_pointer()
                        .child(track)
                        .child(h_flex().relative().size_full().children(stops)),
                )
                .when(count > 1, |s| {
                    s.child(
                        h_flex()
                            .justify_between()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child("Faster")
                            .child("Smarter"),
                    )
                }),
        )
    }

    fn dial_panel(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let picker = self.picker.as_ref()?;
        if picker.kind != Kinds::Efforts || self.at != side {
            return None;
        }
        let conv = self.conv_at(side);
        let efforts = self.efforts_of(conv);
        let (at, count) = (picker.at, efforts.len());
        let panel = v_flex()
            .id("dial")
            .track_focus(&self.dial_focus)
            .occlude()
            .w(px(280.))
            .p(px(14.))
            .gap(px(12.))
            .rounded(ink.round)
            .bg(ink.pick)
            .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                match key.keystroke.key.as_str() {
                    "left" | "down" | "right" | "up" if at >= count => this.turn_dial(0, cx),
                    "left" | "down" => this.turn_dial(at.saturating_sub(1), cx),
                    "right" | "up" => this.turn_dial(at + 1, cx),
                    "home" => this.turn_dial(0, cx),
                    "end" => this.turn_dial(count, cx),
                    "enter" | "space" => return this.dismiss(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
                this.set_dial(window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.effort_rows(side, at, ink, cx))
            .when(self.has_fast(conv), |s| {
                s.child(
                    h_flex()
                        .justify_between()
                        .child(
                            v_flex().child("Fast").child(
                                div()
                                    .text_size(ink.size(12.))
                                    .text_color(ink.mute)
                                    .child("Quicker replies, higher usage"),
                            ),
                        )
                        .child(
                            Switch::new("fast")
                                .checked(conv.fast)
                                .accessibility_label("Fast")
                                .on_change(cx.listener(|this, on: &bool, window, cx| {
                                    this.act(Act::Fast(*on), window, cx)
                                })),
                        ),
                )
            });
        Some(panel)
    }

    fn dial(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.dial_panel(side, ink, cx)?;
        Some(
            deferred(div().absolute().bottom(ink.row(36.)).left_0().child(risen(
                ("dial-in", side),
                panel,
                ink.moves,
            )))
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn action_button(
        &self,
        action: actions::Action,
        side: usize,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let shown = action.place.is_empty() && self.prefs.shows(&action.id);
        let title = action.title.clone().filter(|_| shown)?;
        Some(
            Button::new(SharedString::from(action.id.clone()))
                .ghost()
                .size(px(28.))
                .p_0()
                .child(action.icon().size(px(17.)))
                .tooltip(title)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.start_job(&action.id, side, None, window, cx)
                })),
        )
    }

    fn send_face(&self, side: usize, stop: bool, idle: bool, ink: &Ink) -> AnyElement {
        let (was, mut at) = self.flipped[side].get();
        if was != stop {
            at = Some(Instant::now());
            self.flipped[side].set((stop, at));
        }
        let (icon, other) = match stop {
            true => (GIcon::Square, GIcon::ArrowUp),
            false => (GIcon::ArrowUp, GIcon::Square),
        };
        let face = pressable(icon, !idle, ink);
        if motion::eased(at, motion::QUICK, ink.moves).is_none() {
            return face.into_any_element();
        }
        let gone = pressable(other, true, ink).absolute().top_0().left_0();
        div()
            .relative()
            .size(px(32.))
            .child(gone.with_animation(
                ("send-gone", usize::from(stop)),
                Animation::new(motion::QUICK),
                |s, along| s.opacity(1. - along),
            ))
            .child(face.with_animation(
                ("send-face", usize::from(stop)),
                Animation::new(motion::QUICK),
                |s, along| s.opacity(along),
            ))
            .into_any_element()
    }

    fn composer(&self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let empty = self.typed_in(side, cx).trim().is_empty() && conv.bare();
        let sub = self.subagent(conv);
        if sub.is_some_and(|s| !s.managed) {
            return div()
                .py(px(12.))
                .text_size(ink.size(14.))
                .text_color(ink.mute)
                .child("You can only watch this one. It was started outside this Gray.")
                .into_any_element();
        }
        let busy = conv.running || sub.is_some_and(|s| s.running) || self.stoppable_elsewhere(side);
        let stop = busy && empty;
        let entity = cx.entity();
        let mentions = mentioned_files(&self.typed_in(side, cx));
        let has_context = !conv.files.is_empty() || !mentions.is_empty();
        let mut files = h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .pt(px(12.));
        for (i, path) in conv.files.iter().enumerate() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files = files.child(
                div()
                    .id(SharedString::from(format!("file-{side}-{i}")))
                    .group("file")
                    .relative()
                    .tooltip(whole(name))
                    .child(
                        div()
                            .id(SharedString::from(format!("held-{side}-{i}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let all = lens::sized(&this.conv_at(side).files);
                                if i < all.len() {
                                    this.magnify(all, i, window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .size(px(54.))
                                    .rounded(ink.round)
                                    .border(ink.edge)
                                    .border_color(ink.line)
                                    .overflow_hidden()
                                    .child(
                                        img(remote::picture(path).unwrap_or_default())
                                            .size_full()
                                            .aspect_square()
                                            .object_fit(ObjectFit::Cover),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .invisible()
                            .group_hover("file", |s| s.visible())
                            .child(
                                Button::new(SharedString::from(format!("drop-{side}-{i}")))
                                    .xsmall()
                                    .icon(GIcon::Close)
                                    .tooltip("Remove")
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.detach(side, i, cx)),
                                    ),
                            ),
                    ),
            );
        }
        for (i, ref_path) in mentions.iter().enumerate() {
            let base = std::path::Path::new(ref_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| ref_path.clone());
            let open_path = {
                let p = PathBuf::from(ref_path);
                if p.is_absolute() { p } else { conv.cwd.join(p) }
            };
            let drop_token = format!("@{ref_path}");
            let kind = open_path.extension().unwrap_or_default();
            let kind = kind.to_string_lossy().to_lowercase();
            let picture = app::IMAGES
                .contains(&&*kind)
                .then(|| remote::picture(&open_path))
                .flatten();
            let icon = match picture {
                Some(path) => img(path)
                    .size(px(18.))
                    .flex_none()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => file_badge(ref_path, &ink).unwrap_or_else(|| {
                    Icon::new(GIcon::File)
                        .size(px(13.))
                        .text_color(ink.mute)
                        .into_any_element()
                }),
            };
            files = files.child(
                h_flex()
                    .id(SharedString::from(format!("ctx-ref-{side}-{i}")))
                    .group("ctx-ref")
                    .h(ink.row(26.))
                    .max_w(px(220.))
                    .pl(px(6.))
                    .pr(px(4.))
                    .gap(px(6.))
                    .rounded(ink.round)
                    .border(ink.edge)
                    .border_color(ink.line)
                    .bg(ink.frame)
                    .cursor_pointer()
                    .tooltip(whole(ref_path.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::File(open_path.clone()), window, cx)
                    }))
                    .child(icon)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(ink.size(12.5))
                            .text_color(ink.text)
                            .child(base),
                    )
                    .child(
                        Button::new(SharedString::from(format!("drop-ref-{side}-{i}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Close).size(px(11.)).text_color(ink.mute))
                            .tooltip("Remove reference")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let cur = this.typed_in(side, cx);
                                let next = cur
                                    .replace(&format!("{drop_token} "), "")
                                    .replace(&format!(" {drop_token}"), "")
                                    .replace(&drop_token, "");
                                this.talks[side].composer.update(cx, |ta, cx| {
                                    ta.set_value(next, window, cx);
                                });
                                this.remember(side, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        let tuned = sub.is_none_or(|sub| sub.tunable());
        let order = self.prefs.order("message_box", &MESSAGE_BOX);
        let mut bar = h_flex().overflow_hidden().p(px(8.)).gap(px(4.));
        for id in &order {
            let shown = self.prefs.shows(id);
            bar = match id.as_str() {
                GAP => bar.child(div().flex_1()),
                "attach" if shown => bar.child(self.icon_button(
                    ("attach", side),
                    GIcon::Clip,
                    "Attach",
                    Act::Attach,
                    cx,
                )),
                "model" => bar
                    .child(
                        div()
                            .relative()
                            .min_w_0()
                            .when(
                                tuned && !conv.model.is_empty() && self.prefs.shows("model"),
                                |s| {
                                    let current = self.model_name(conv);
                                    let brand =
                                        brands::serving(&conv.model, &current, &conv.provider);
                                    let name = match conv.pending_pick.as_ref() {
                                        Some(next) => format!("{next} · from the next step"),
                                        None => current,
                                    };
                                    let logo = brands::logo(brand, 14., &ink);
                                    s.child(self.chip(
                                        ("model", side),
                                        Some(logo),
                                        name,
                                        Kinds::Models,
                                        &ink,
                                        cx,
                                    ))
                                },
                            )
                            .when(sub.is_none() && conv.model.is_empty(), |s| {
                                let listed = self.machines.catalog_of == remote::machine(&conv.cwd)
                                    && self.catalog.is_object();
                                if conv.greeted() && listed {
                                    let ready = self.providers().any(|p| p["connected"] == true);
                                    return s.child(
                                        Button::new(("model", side))
                                            .primary()
                                            .small()
                                            .label(match ready {
                                                true => "Choose a model",
                                                false => "Connect a model",
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.at = side;
                                                this.open_picker(Kinds::Models, window, cx)
                                            })),
                                    );
                                }
                                s.when(conv.greeted() || remote::far(&conv.cwd), |s| {
                                    s.child(self.chip(
                                        ("model", side),
                                        None,
                                        "Choose a model".into(),
                                        Kinds::Models,
                                        &ink,
                                        cx,
                                    ))
                                })
                            })
                            .children(self.model_menu(side, Kinds::Models, &ink, cx)),
                    )
                    .when(tuned && self.prefs.shows("model"), |s| {
                        s.children(self.slot_chips(side, &ink, cx))
                    }),
                "effort" if shown && tuned && self.tunes(conv) => bar.child(
                    div()
                        .relative()
                        .min_w_0()
                        .child(self.chip(
                            ("effort", side),
                            None,
                            self.tuning(conv),
                            Kinds::Efforts,
                            &ink,
                            cx,
                        ))
                        .children(self.dial(side, &ink, cx)),
                ),
                "limits" => bar.children(self.limits_piece(side, &ink, cx)),
                "context" if shown => bar.children(self.usage(side, &ink, cx)),
                "plugin_buttons" if shown => {
                    let rest = actions::all()
                        .into_iter()
                        .filter(|action| !order.contains(&action.id));
                    bar.children(rest.filter_map(|action| self.action_button(action, side, cx)))
                }
                "send" => bar.child(div().w(px(4.))).child({
                    let idle = empty && !stop;
                    let tip = if stop { "Stop" } else { "Send" };
                    let go = Button::new(("send", side))
                        .flex_none()
                        .size(px(32.))
                        .p_0()
                        .border_0()
                        .rounded(ink.round)
                        .child(self.send_face(side, stop, idle, &ink))
                        .accessibility_label(tip)
                        .disabled(idle)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            if stop {
                                this.act(Act::Stop, window, cx)
                            } else {
                                this.submit(window, cx)
                            }
                        }));
                    div()
                        .id(("send-tip", side))
                        .flex_none()
                        .tooltip(whole(tip.into()))
                        .child(go)
                }),
                id => {
                    let action = actions::all().into_iter().find(|action| action.id == id);
                    bar.children(action.and_then(|action| self.action_button(action, side, cx)))
                }
            };
        }
        let bar = self
            .job_bar(side, &ink, cx)
            .unwrap_or_else(|| bar.into_any_element());
        let inline = self.at == side
            && self
                .picker
                .as_ref()
                .is_some_and(|p| p.kind.inline() && !p.shown.is_empty());
        div()
            .relative()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.code)
                    .children(self.page_strips(side, &ink, cx))
                    .children(self.chill(side, &ink, cx))
                    .when_some(conv.btw.as_deref(), |s, text| {
                        let key = conv.key;
                        s.child(
                            h_flex()
                                .items_start()
                                .gap(px(10.))
                                .px(px(12.))
                                .py(px(8.))
                                .border_b_1()
                                .border_color(ink.line)
                                .child(div().text_color(ink.mute).child("/btw"))
                                .child(
                                    div()
                                        .id(("btw-scroll", side))
                                        .flex_1()
                                        .min_w_0()
                                        .max_h(ink.row(160.))
                                        .overflow_y_scroll()
                                        .child(markdown(("btw-answer", side), text, cx)),
                                )
                                .child(
                                    Button::new(("btw-close", side))
                                        .ghost()
                                        .small()
                                        .icon(Icon::new(GIcon::Close).text_color(ink.mute))
                                        .tooltip("Dismiss side question")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(conv) = this.by_key(key) {
                                                conv.btw = None;
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .children(self.tray(side, &ink, cx))
                    .when(has_context, |s| s.child(files))
                    .children(self.notes(side, cx))
                    .child(
                        div().px(px(6.)).pt(px(10.)).pb(px(6.)).child(
                            Textarea::new(&self.talks[side].composer)
                                .appearance(false)
                                .text_size(ink.size(15.))
                                .line_height(ink.size(22.))
                                .aria_label("Message")
                                .on_paste(move |item, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.at = side;
                                        this.paste(item, window, cx)
                                    })
                                }),
                        ),
                    )
                    .child(bar),
            )
            .when(inline, |s| {
                let list = div()
                    .occlude()
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .children(self.choices_list(cx));
                s.child(
                    div()
                        .absolute()
                        .bottom_full()
                        .left_0()
                        .right_0()
                        .mb(px(8.))
                        .child(motion::risen(("inline-in", side), list, ink.moves)),
                )
            })
            .into_any_element()
    }

    pub fn question(&self, key: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let ask = self.known(key)?.ask.as_ref()?;
        let question = ask.question();
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let multi = question["multi"] == true;
        let typing = ask.open() || question["no_other"] != true;
        let mut asked = text_of(question, "question");
        let mut detail = text_of(question, "detail");
        if ask.approval()
            && let Some((title, target)) = asked.clone().split_once('\n')
        {
            let here = self.known(key)?.cwd.display().to_string();
            detail = match detail.ends_with(&format!(": {here}")) {
                true => target.to_string(),
                false => format!("{target}\n\n{detail}"),
            };
            asked = match question["editable"] == true {
                true => "Run this command?".to_string(),
                false => title.to_string(),
            };
        }
        let plain = options
            .iter()
            .all(|o| text_of(o, "description").is_empty() && text_of(o, "label").len() < 60);
        let warning = text_of(question, "warning");
        let count = ask.questions.len();
        let mut body = v_flex()
            .id(("ask", key))
            .track_focus(&ask.focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                this.ask_key(key, ev, window, cx)
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .w_full()
            .gap(px(12.))
            .when(count > 1, |s| {
                s.child(
                    h_flex()
                        .h(ink.size(22.))
                        .justify_between()
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(format!("Question {} of {count}", ask.at + 1))
                        .when(ask.at > 0, |s| {
                            s.child(
                                Button::new(("ask-back", key))
                                    .ghost()
                                    .xsmall()
                                    .label("Back")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.ask_back(key, window, cx)
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .text_size(ink.size(18.))
                    .line_height(ink.size(27.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(asked),
            );
        if !detail.is_empty() {
            body = body.child(
                div()
                    .id(("ask-detail", key))
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .p(px(12.))
                    .child(verbatim(
                        SharedString::from(format!("ask-{key}-{}", ask.id)),
                        "",
                        &detail,
                        cx,
                    )),
            );
        }
        if !warning.is_empty() {
            body = body.child(
                div()
                    .id(("ask-warning", key))
                    .rounded(ink.round)
                    .px(px(12.))
                    .py(px(6.))
                    .text_color(ink.warn)
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("\u{26a0} {warning}")),
            );
        }
        let mut list = if plain {
            h_flex().flex_wrap().gap(px(8.))
        } else {
            v_flex().gap(px(4.))
        };
        let scoped = !multi
            && options
                .get(ask.cursor)
                .and_then(|o| o["scopes"].as_array())
                .is_some_and(|s| !s.is_empty());
        for (i, option) in options.iter().enumerate() {
            let label = text_of(option, "label");
            let about = text_of(option, "description");
            let on = ask.picked.contains(&label);
            let choice = label.clone();
            let scopes: Vec<String> = option["scopes"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            list = list.child(
                h_flex()
                    .id(("option", i))
                    .min_h(ink.row(34.))
                    .px(px(12.))
                    .py(px(5.))
                    .gap(px(10.))
                    .when(!scopes.is_empty(), |s| s.justify_between())
                    .rounded(ink.round)
                    .cursor_pointer()
                    .bg(if i == ask.cursor {
                        ink.pick.blend(ink.text.opacity(0.07))
                    } else {
                        ink.frame
                    })
                    .hover(|s| s.bg(ink.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_answer(key, &choice, window, cx)
                    }))
                    .when(multi, |s| {
                        s.child(
                            div()
                                .size(px(14.))
                                .flex_none()
                                .border_1()
                                .border_color(if on { ink.text } else { ink.mute })
                                .bg(if on { ink.text } else { ink.page })
                                .when(on, |s| {
                                    s.child(
                                        Icon::new(GIcon::Check).size(px(12.)).text_color(ink.page),
                                    )
                                }),
                        )
                    })
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(label)
                            .when(!about.is_empty(), |s| {
                                s.child(div().text_color(ink.mute).child(about))
                            }),
                    )
                    .when(!scopes.is_empty(), |s| {
                        let at = ask
                            .scope
                            .get(ask.at)
                            .and_then(|row| row.get(i))
                            .copied()
                            .unwrap_or(0)
                            .min(scopes.len() - 1);
                        let bar: String = (0..scopes.len())
                            .map(|k| if k == at { '\u{25a0}' } else { '\u{25a1}' })
                            .collect();
                        s.child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    Button::new(("scope-prev", i))
                                        .ghost()
                                        .xsmall()
                                        .label("\u{2190}")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.shift_scope(key, -1, window, cx)
                                        })),
                                )
                                .child(div().text_color(ink.mute).child(bar))
                                .child(
                                    Button::new(("scope-next", i))
                                        .ghost()
                                        .xsmall()
                                        .label("\u{2192}")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.shift_scope(key, 1, window, cx)
                                        })),
                                )
                                .child(div().text_color(ink.text).child(scopes[at].clone())),
                        )
                    }),
            );
        }
        let hint = match (scoped, ask.approval()) {
            (true, _) => "\u{2190} \u{2192} change scope \u{b7} Esc declines and stops the turn",
            (false, true) => "Esc declines and stops the turn",
            _ => "",
        };
        let ready = !ask.reply.read(cx).value().trim().is_empty() || !ask.picked.is_empty();
        let send = Button::new(("answer", key))
            .flex_none()
            .size(px(32.))
            .p_0()
            .border_0()
            .rounded(ink.round)
            .child(pressable(GIcon::ArrowUp, ready, &ink))
            .accessibility_label("Answer")
            .disabled(!ready)
            .on_click(cx.listener(move |this, _, window, cx| this.answer(key, None, window, cx)));
        Some(
            body.when(!options.is_empty(), |s| s.child(list))
                .when(!hint.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child(hint),
                    )
                })
                .when(typing, |s| {
                    s.child(
                        h_flex()
                            .h(ink.row(40.))
                            .pr(px(6.))
                            .rounded(ink.round)
                            .bg(ink.frame)
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&ask.reply)
                                        .appearance(false)
                                        .text_size(ink.size(14.))
                                        .aria_label("Your answer"),
                                ),
                            )
                            .child(send),
                    )
                })
                .when(!typing && multi, |s| {
                    s.child(
                        h_flex().justify_end().child(
                            Button::new(("answer-all", key))
                                .primary()
                                .label("Answer")
                                .disabled(!ready)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.answer(key, None, window, cx)
                                })),
                        ),
                    )
                })
                .into_any_element(),
        )
    }

    fn offer(&self, side: usize) -> Option<Offer> {
        if !self.prefs.shows("answer_buttons") {
            return None;
        }
        let conv = self.conv_at(side);
        if conv.running || conv.loading || conv.ask.is_some() || !conv.queued.is_empty() {
            return None;
        }
        conv.turns.last()?.offer()
    }

    fn suggest_first(&self, side: usize) -> bool {
        side == 0
            && !self.starting
            && self.sessions.is_empty()
            && self.talks[side].rows.is_empty()
            && self.conv_at(side).blank()
    }

    fn suggestions(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let ideas = [
            "Explain what is in this folder",
            "Find and fix a bug in this project",
            "Make a small web page and open it",
        ];
        h_flex()
            .flex_wrap()
            .gap(px(8.))
            .children(ideas.into_iter().enumerate().map(|(i, idea)| {
                h_flex()
                    .id(("idea", side * 10 + i))
                    .min_h(ink.row(30.))
                    .px(px(12.))
                    .py(px(5.))
                    .rounded(ink.round)
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.frame)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .text_size(ink.size(13.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.fill(idea, window, cx);
                    }))
                    .child(idea)
            }))
    }

    fn answers_row(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let choices = self.offer(side)?.said;
        let list = match choices.iter().all(|said| said.chars().count() < 60) {
            true => h_flex().flex_wrap().gap(px(8.)),
            false => v_flex().gap(px(4.)),
        };
        Some(
            list.children(choices.into_iter().enumerate().map(|(i, said)| {
                let label = said.clone();
                h_flex()
                    .id(("choice", side * 10 + i))
                    .min_h(ink.row(34.))
                    .px(px(12.))
                    .py(px(5.))
                    .rounded(ink.round)
                    .cursor_pointer()
                    .bg(ink.frame)
                    .hover(|s| s.bg(ink.hover))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.choose(side, &said, window, cx)
                        }),
                    )
                    .child(div().min_w_0().child(label))
            })),
        )
    }

    pub fn dock(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let approval = conv.ask.as_ref().is_some_and(|ask| ask.approval());
        let asking = self.question(conv.key, cx).map(|question| {
            let card = v_flex()
                .border(ink.edge)
                .border_color(ink.line)
                .rounded(ink.round)
                .bg(ink.code)
                .children(self.tray(side, &ink, cx))
                .child(div().p(px(16.)).child(question))
                .when(conv.running && !approval, |s| {
                    s.child(
                        h_flex().justify_end().px(px(10.)).pb(px(10.)).child(
                            Button::new(("ask-stop", side))
                                .ghost()
                                .small()
                                .label("Stop")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.at = side;
                                    this.act(Act::Stop, window, cx)
                                })),
                        ),
                    )
                });
            motion::risen(("ask-in", side), card, ink.moves).into_any_element()
        });
        let blank = conv.blank();
        let line = |color, said: String| {
            div()
                .px(px(14.))
                .when(blank, |s| s.py(px(8.)).bg(ink.page.opacity(0.85)))
                .text_color(color)
                .child(said)
        };
        let mut asking = asking;
        let asked = asking.is_some();
        let mut dock = v_flex()
            .w_full()
            .max_w(px(self.prefs.width().1))
            .gap(ink.gap(6.))
            .when_some(conv.trouble.clone(), |s, trouble| {
                s.child(line(ink.del, trouble).children(self.way_back(side, cx)))
            })
            .when_some(conv.away.clone(), |s, away| {
                s.child(line(ink.warn, away).children(self.way_back(side, cx)))
            });
        let mut under = false;
        let order = self.prefs.order("around", &AROUND);
        let mut shared: Vec<_> = order
            .iter()
            .filter(|id| self.prefs.shows(id))
            .filter_map(|id| match id.as_str() {
                "worktree" => self.worktree_line(side),
                "jobs" => self.jobs_line(side, &ink, cx),
                _ => None,
            })
            .collect();
        let steady = !self.talks[side].rows.is_empty();
        let mut choices = self.answers_row(side, &ink, cx);
        for id in order {
            let shown = self.prefs.shows(&id);
            if id == "message_box" {
                dock = dock.children(choices.take());
                if self.suggest_first(side) {
                    dock = dock.child(self.suggestions(side, &ink, cx));
                }
            }
            let piece = match id.as_str() {
                "widget" if side == 0 && !blank && self.pane != Some("widget") => {
                    self.widget.as_ref().map(|text| {
                        printed(text, &ink)
                            .id("widget")
                            .px(px(14.))
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .into_any_element()
                    })
                }
                "message_box" => Some(asking.take().unwrap_or_else(|| self.composer(side, cx))),
                "status" => {
                    let status = self.status_line(side, &ink).filter(|_| shown && !asked);
                    let shared = std::mem::take(&mut shared);
                    (steady || status.is_some() || !shared.is_empty()).then(|| {
                        h_flex()
                            .min_h(ink.row(26.))
                            .min_w_0()
                            .when(under, |s| s.mt(px(2.) - ink.gap(6.)))
                            .when(!shared.is_empty(), |s| {
                                s.child(
                                    h_flex()
                                        .px(px(14.))
                                        .gap(px(18.))
                                        .min_w_0()
                                        .text_size(ink.size(13.))
                                        .text_color(ink.mute)
                                        .children(shared),
                                )
                            })
                            .children(status.map(|status| div().flex_1().min_w_0().child(status)))
                            .into_any_element()
                    })
                }
                _ => None,
            };
            if piece.is_some() {
                under = id == "message_box";
            }
            dock = dock.children(piece);
        }
        dock
    }

    fn logo_width(&self) -> f32 {
        if self.tall < 600. { 112. } else { 160. }
    }

    fn scroll_end(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        talk.place = None;
        talk.seen = talk.rows.len();
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
        cx.notify();
    }

    fn first_gap(&self, ink: &Ink) -> Pixels {
        let barred = self.prefs.shows("prompt_bar");
        ink.gap(if barred { 10. } else { 20. })
    }

    fn prompt_row(
        &self,
        side: usize,
        below: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let this = cx.entity();
        self.prefs.shows("prompt_bar").then(|| {
            canvas(
                move |area, window, cx| {
                    let mut bar = this.update(cx, |this, cx| this.prompt_bar(side, below, cx))?;
                    bar.prepaint_as_root(area.origin, area.size.into(), window, cx);
                    Some(bar)
                },
                |_, bar, window, cx| {
                    if let Some(mut bar) = bar {
                        bar.paint(window, cx);
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(ink.row(30.))
        })
    }

    fn prompt_bar(&self, side: usize, below: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let talk = &self.talks[side];
        let top = talk.list.logical_scroll_top();
        let at = match *talk.rows.get(top.item_ix).or(talk.rows.last())? {
            Row::Head(t) | Row::Group(t, _) | Row::Item(t, _) | Row::Foot(t) => t,
        };
        let turns = &self.conv_at(side).turns;
        let asked = turns.iter().enumerate();
        let mut asked = asked.filter_map(|(t, turn)| Some((t, turn.prompt()?)));
        let first = asked.next()?;
        let many = asked.next();
        let gone = match top.item_ix {
            0 => (top.offset_in_item / self.first_gap(&ink)).min(1.),
            _ => 1.,
        };
        let past = gone > 0.;
        if many.is_none() && !past {
            return None;
        }
        let back = turns[..=at.min(turns.len() - 1)].iter().enumerate().rev();
        let mut back = back.filter_map(|(t, turn)| Some((t, turn.prompt()?)));
        let (turn, text) = back.next().unwrap_or(first);
        let step = |next: bool| {
            let (id, icon, tip) = match next {
                true => ("next-prompt", GIcon::ArrowDown, "Next message"),
                false => ("previous-prompt", GIcon::ArrowUp, "Previous message"),
            };
            Button::new((id, side))
                .ghost()
                .small()
                .w(px(28.))
                .h(ink.row(24.))
                .child(Icon::new(icon).size(px(15.)))
                .tooltip(tip)
                .disabled(if next { !below } else { !past })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    match this.turn_beside(next, true) {
                        Some(turn) => this.act(Act::Jump(turn), window, cx),
                        None if next => this.scroll_end(side, cx),
                        None => this.scroll_row(0),
                    }
                    cx.notify();
                }))
        };
        Some(
            h_flex()
                .size_full()
                .justify_center()
                .px(px(24.))
                .when(many.is_none(), |s| s.opacity(gone))
                .border_b(px(1.))
                .border_color(ink.line)
                .text_size(ink.size(12.5))
                .text_color(ink.mute)
                .child(
                    h_flex()
                        .w_full()
                        .max_w(px(self.prefs.width().1))
                        .gap(px(4.))
                        .child(
                            div()
                                .id(("prompt-bar", side))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .cursor_pointer()
                                .hover(|s| s.text_color(ink.text))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.at = side;
                                    this.act(Act::Jump(turn), window, cx);
                                    cx.notify();
                                }))
                                .child(text),
                        )
                        .child(step(false))
                        .child(step(true)),
                )
                .into_any_element(),
        )
    }

    fn conversation(&mut self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        if conv.loading {
            let mark = match self.prefs.flag(&["loading_logo"], true) {
                true => {
                    let logo = crate::intro::logo_color(&ink, cx);
                    crate::intro::loading_mark(self.logo_width(), logo)
                }
                false => spinner(ink.mute).into_any_element(),
            };
            let held = v_flex()
                .w_full()
                .max_w(px(self.prefs.width().1))
                .invisible()
                .when(self.prefs.shows("folder"), |s| {
                    s.child(self.whereabouts(side, cx))
                })
                .child(self.dock(side, cx));
            return v_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .items_center()
                .px(px(20.))
                .pb(px(20.))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mark),
                )
                .child(held)
                .into_any_element();
        }
        let talk = &self.talks[side];
        if talk.rows.is_empty() {
            if self.starting && side == 0 {
                return self.start_page(side, cx);
            }
            return self.welcome(side, cx).into_any_element();
        }
        let list_state = talk.list.clone();
        self.close_gap(side);
        let talk = &self.talks[side];
        let area = talk.list.viewport_bounds();
        let end = talk.list.bounds_for_item(talk.rows.len() - 1);
        let below = match (talk.list.is_scrolled_to_end(), end) {
            _ if area.is_empty() => false,
            (Some(ended), _) => !ended,
            (None, Some(last)) => last.bottom() - talk.slack > area.bottom() + px(1.),
            (None, None) => talk.below,
        };
        let following = talk.list.is_following_tail();
        self.talks[side].below = below || following;
        let talk = &self.talks[side];
        let away = below && !following;
        let unseen = if away {
            talk.rows.len().saturating_sub(talk.seen)
        } else {
            0
        };
        let running = self.conv_at(side).running;
        let depart = self.departing(self.conv_at(side).key);
        let logo = depart
            .filter(|_| self.prefs.shows("logo") && !self.paired() && self.tall >= 480.)
            .map(|depart| {
                let width = self.logo_width();
                let color = crate::intro::logo_color(&ink, cx);
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(self.float.blank.get().size.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::intro::leaving_mark(width, color, depart.logo()))
            });
        let dock = match depart {
            Some(depart) => self.settling_dock(depart, side, cx),
            None => self.dock(side, cx),
        };
        let prompts = self.prompt_row(side, away, &ink, cx);
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .when(prompts.is_some(), |s| s.pt(ink.row(30.)))
            .children(logo)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(
                            list_state.clone(),
                            cx.processor(move |this, ix: usize, window, cx| {
                                this.row(side, ix, window, cx)
                            }),
                        )
                        .size_full()
                        .when(self.finds(side), |s| s.pt(px(52.))),
                    )
                    .when(away, |s| s.child(self.fade_out(cx)))
                    .vertical_scrollbar(&list_state)
                    .children(self.find_bar(side, cx))
                    .when(away, |s| {
                        let turn = self.conv_at(side).turns.last();
                        let doing = turn.map_or("Working".into(), |t| t.current().0);
                        let label = match (running, unseen) {
                            (true, 0) => doing,
                            (true, n) => format!("{doing} · {n} new"),
                            (false, 0) => "Latest".to_string(),
                            (false, n) => format!("{n} new"),
                        };
                        s.child(
                            h_flex()
                                .absolute()
                                .bottom(px(10.))
                                .left_0()
                                .right_0()
                                .justify_center()
                                .child(
                                    Button::new(("latest", side))
                                        .ghost()
                                        .small()
                                        .rounded(ink.round)
                                        .px(px(12.))
                                        .border(ink.edge)
                                        .border_color(if unseen > 0 { ink.add } else { ink.line })
                                        .bg(ink.frame)
                                        .shadow_sm()
                                        .child(
                                            h_flex()
                                                .gap(px(6.))
                                                .text_size(ink.size(12.5))
                                                .text_color(if unseen > 0 {
                                                    ink.text
                                                } else {
                                                    ink.mute
                                                })
                                                .when(running, |s| s.child(spinner(ink.mute)))
                                                .child(
                                                    Icon::new(GIcon::ArrowDown)
                                                        .size(px(13.))
                                                        .text_color(if unseen > 0 {
                                                            ink.add
                                                        } else {
                                                            ink.mute
                                                        }),
                                                )
                                                .child(label),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.scroll_end(side, cx)
                                        })),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_center()
                    .px(px(20.))
                    .pb(px(2.))
                    .child(dock),
            )
            .children(prompts)
            .into_any_element()
    }

    pub fn whereabouts(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let far = remote::far(&conv.cwd);
        let branch = self.branch.clone().filter(|_| side == 0);
        let branch = branch.filter(|_| worktree::of(&conv.cwd).is_none());
        h_flex()
            .relative()
            .pb(px(8.))
            .gap(px(4.))
            .children(self.runs_on(side, &ink, cx))
            .child(crate::editor::menu(
                h_flex()
                    .id("folder")
                    .h(ink.row(30.))
                    .px(px(10.))
                    .gap(px(7.))
                    .bg(ink.page.opacity(0.6))
                    .rounded(ink.round)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .child(Icon::new(GIcon::Folder).size(px(15.)))
                    .child(self.folder_label(&conv.cwd))
                    .child(Icon::new(GIcon::ChevronDown).size(px(12.)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.open_picker(Kinds::Folders, window, cx);
                        this.near = true;
                    })),
                conv.cwd.clone(),
                cx,
            ))
            .children(self.place_picker(side, &ink, cx))
            .when_some(branch, |s, branch| {
                s.child(
                    h_flex()
                        .id("branch")
                        .h(ink.row(30.))
                        .px(px(10.))
                        .gap(px(7.))
                        .min_w_0()
                        .when(!far, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(ink.hover))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.at = 0;
                                    this.open_picker(Kinds::Branches, window, cx);
                                    this.near = true;
                                }))
                        })
                        .bg(ink.page.opacity(0.6))
                        .rounded(ink.round)
                        .child(Icon::new(GIcon::Branch).size(px(15.)))
                        .child(div().min_w_0().truncate().child(branch))
                        .when(!far, |s| {
                            s.child(Icon::new(GIcon::ChevronDown).size(px(12.)))
                        }),
                )
            })
            .children(self.worktree_choice(side, cx))
    }

    pub fn welcome(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .items_center()
            .justify_end()
            .px(px(20.))
            .pb(px(20.))
            .when(side == 0 && !self.uncovered() && !self.paired(), |s| {
                s.children(self.backdrop(side + 1, true, cx))
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child({
                        let blank = self.float.blank.clone();
                        canvas(move |area, _, _| blank.set(area), |_, _, _, _| {})
                            .absolute()
                            .size_full()
                    })
                    .when(
                        self.prefs.shows("logo") && !self.paired() && self.tall >= 480.,
                        |s| {
                            let width = self.logo_width();
                            let chat = self.play_intro.then(|| self.conv_at(side).key);
                            let logo = crate::intro::logo_color(&ink, cx);
                            s.child(crate::intro::welcome_mark(width, logo, chat))
                        },
                    ),
            )
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .max_w(px(self.prefs.width().1))
                    .when(self.prefs.shows("folder"), |s| {
                        s.child(self.whereabouts(side, cx))
                    })
                    .child(self.dock(side, cx))
                    .children(self.page_welcome(side, cx)),
            )
    }

    fn switching(&self, side: usize, ink: &Ink) -> Option<f32> {
        if self.intro_active() || self.departing(self.talks[side].key).is_some() {
            return None;
        }
        motion::eased(self.switched[side], motion::QUICK, ink.moves)
    }

    pub fn side_of_stage(&mut self, side: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let chat = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when_some(self.switching(side, &ink), |s, along| {
                s.top(px(4. * (1. - along))).opacity(along)
            })
            .child(self.conversation(side, cx));
        div()
            .id(("side", side))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                if this.at != side {
                    this.at = side;
                    cx.notify();
                }
            }))
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<TermEdge>, _, cx| {
                    if this.at != side {
                        return;
                    }
                    let height = f32::from(drag.bounds.bottom() - drag.event.position.y) / scale();
                    let most = f32::from(drag.bounds.size.height) / scale() * 0.7;
                    this.drawer_height = height.clamp(80., most.max(80.));
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &TermEdge, _, cx| this.save_window(cx)))
            .child(chat)
            .when(!self.zen, |s| {
                s.children(self.terminal_of(self.conv_at(side), cx))
            })
    }

    pub fn chooser(&self, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let title = div()
            .font_weight(FontWeight::MEDIUM)
            .child("Open in this pane");
        v_flex()
            .size_full()
            .child(
                self.topbar(Some(title), hidden, cx).child(
                    self.icon_button("close-pane", GIcon::Close, "Close", Act::Unpane, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                ),
            )
            .child(
                h_flex()
                    .mx(px(8.))
                    .h(ink.row(40.))
                    .pl(px(10.))
                    .gap(px(4.))
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .child(Icon::new(GIcon::Search).size(px(16.)).text_color(ink.mute))
                    .child(
                        div().flex_1().child(
                            Input::new(&self.search)
                                .appearance(false)
                                .text_size(ink.size(14.)),
                        ),
                    ),
            )
            .children(self.choices_list(cx))
            .into_any_element()
    }

    pub fn chat_title(&self, side: usize, ink: &Ink) -> Div {
        let conv = self.conv_at(side);
        let ended = self.subagent(conv).and_then(Subagent::ended);
        h_flex()
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .when(ended.is_some(), |s| s.flex_none().max_w(relative(0.6)))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .when(self.at != side, |s| s.text_color(ink.mute))
                    .child(self.title_of(conv)),
            )
            .children(ended.map(|said| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(said)
            }))
    }

    fn pane(
        &mut self,
        id: &'static str,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let titled = |title: String| {
            h_flex().gap(px(10.)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
        };
        let note = |said: &'static str| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .min_h_0()
                .px(px(32.))
                .text_color(ink.mute)
                .child(div().max_w(px(320.)).min_w_0().text_center().child(said))
                .into_any_element()
        };
        let file = self
            .viewed
            .as_ref()
            .filter(|_| id == "file")
            .map(|(path, _)| path.clone());
        let (title, body) = match id {
            "widget" => {
                let title = plugins::widget_name().unwrap_or("Plugin widget".into());
                let body = match &self.widget {
                    Some(text) => printed(text, &ink)
                        .id("widget-pane")
                        .flex_1()
                        .min_h_0()
                        .px(px(20.))
                        .overflow_y_scroll()
                        .into_any_element(),
                    None => note("No plugin has a widget here"),
                };
                (titled(title), body)
            }
            "plugin" => match self.pane_page() {
                Some(_) => (div(), self.page_pane(cx)),
                None => (titled("Plugin".into()), note("No plugin has a tab here")),
            },
            "live" => {
                let follow_toggle = h_flex()
                    .id("pane-follow")
                    .flex_none()
                    .gap(px(6.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child("Auto-open")
                    .child(
                        self.switch(
                            "Show code here as it is written",
                            vec!["pane", "follow"],
                            self.prefs.follows(),
                            cx,
                        )
                        .small(),
                    )
                    .tooltip(|window, cx| {
                        let said = "Open this pane when Gray writes code";
                        Tooltip::new(said).build(window, cx)
                    });
                let live_head = h_flex()
                    .flex_none()
                    .min_w_0()
                    .px(px(20.))
                    .py(px(8.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(self.live_title(&ink, cx).flex_1().min_w_0())
                    .child(follow_toggle);
                let live_body = self.live_pane(&ink, cx);
                let body = v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(live_head)
                    .child(live_body);
                (div(), body.into_any_element())
            }
            "jobs" => (div(), self.jobs_pane(&ink, cx)),
            "browser" => match self.browser.clone() {
                Some(browser) => {
                    let bar = browser.update(cx, |browser, cx| browser.bar(cx));
                    let body = v_flex()
                        .flex_1()
                        .min_h_0()
                        .child(bar.flex_none().h(ink.row(40.)).px(px(12.)))
                        .child(browser);
                    (div(), body.into_any_element())
                }
                None => (div(), note("The browser is closed")),
            },
            "file" => match &self.viewed {
                Some((path, shown)) => {
                    let is_md = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown")
                    });
                    let body = match shown {
                        Shown::Text(raw, _) if is_md && !self.markdown_source => div()
                            .id("file-md-preview")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(20.))
                            .child(markdown("pane-md-doc", raw, cx))
                            .into_any_element(),
                        Shown::Text(_, state) => Diff::new(state)
                            .header_visible(false)
                            .change_indicator(DiffChangeIndicator::None)
                            .soft_wrap(true)
                            .border_0()
                            .bg(gpui_kit::transparent_black())
                            .flex_1()
                            .min_h_0()
                            .into_any_element(),
                        Shown::Diff(state) => Diff::new(state)
                            .header_visible(false)
                            .hunk_separator(gpui_kit::component::diff::DiffHunkSeparator::LineInfo)
                            .line_number(self.pane_width >= crate::changes::NUMBERED)
                            .soft_wrap(true)
                            .border_0()
                            .bg(gpui_kit::transparent_black())
                            .flex_1()
                            .min_h_0()
                            .into_any_element(),
                        Shown::Picture => self
                            .easel_view(false, cx)
                            .unwrap_or_else(|| note("This picture cannot be shown")),
                        Shown::Nothing(said) => note(said),
                    };
                    let near = path.strip_prefix(&self.tree_of).ok();
                    let near = near.or(path.file_name().map(Path::new)).unwrap_or(path);
                    (titled(near.display().to_string()), body)
                }
                None => (div(), note("No file is open")),
            },
            _ => {
                let body = match self.changes.clone() {
                    Some(state) => self.changes_body(state, window, cx),
                    None => note(self.no_changes()),
                };
                let body = v_flex()
                    .flex_1()
                    .min_h_0()
                    .children(self.changes_bar(cx))
                    .child(body);
                (div(), body.into_any_element())
            }
        };
        let is_md_file = file.as_ref().is_some_and(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"))
        });
        let canvas_tab = |label: String, on: bool, act: Act, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("canvas-tab-{label}")))
                .ghost()
                .xsmall()
                .flex_none()
                .rounded(ink.round)
                .px(px(8.))
                .when(on, |s| s.bg(ink.pick))
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(if on { ink.text } else { ink.mute })
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !on {
                        this.act(act.clone(), window, cx)
                    }
                }))
        };
        let mut tabs = h_flex()
            .id("pane-tabs")
            .min_w_0()
            .ml(px(-8.))
            .gap(px(2.))
            .overflow_x_scroll();
        let added = self.parts("pane");
        for tab in self.prefs.order("pane", &TABS) {
            let (own, label) = match tab.as_str() {
                "changes" => ("changes", "Changes"),
                "live" => ("live", "Live"),
                "file" if self.viewed.is_some() => ("file", "File"),
                "browser" => ("browser", "Browser"),
                "jobs" if id == "jobs" => ("jobs", "Background"),
                "widget" if self.widget.is_some() => ("widget", "Widget"),
                _ => {
                    if let Some(page) = added.iter().find(|p| p.id == tab) {
                        let on = id == "plugin" && self.pages.pane.as_ref() == Some(&tab);
                        let act = Act::PagePane(tab);
                        tabs = tabs.child(canvas_tab(page.title.clone(), on, act, cx));
                    }
                    continue;
                }
            };
            tabs = tabs.child(canvas_tab(label.into(), id == own, Act::Pane(own), cx));
        }
        if self.prefs.shows("split") {
            let act = Act::Split(Way::Right);
            tabs = tabs.child(
                canvas_tab("Chat".into(), false, act, cx).tooltip("Open a second chat here"),
            );
        }
        let title = h_flex()
            .gap(px(12.))
            .child(tabs)
            .child(title.flex_1().min_w_0().overflow_hidden());
        v_flex()
            .size_full()
            .child(
                self.topbar(Some(title), hidden, cx)
                    .h(ink.row(40.))
                    .when(is_md_file, |s| {
                        let source = self.markdown_source;
                        s.child(
                            Button::new("md-toggle")
                                .ghost()
                                .xsmall()
                                .rounded(ink.round)
                                .px(px(8.))
                                .child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(if source { "Preview" } else { "Source" }),
                                )
                                .tooltip(if source {
                                    "Show rendered Markdown"
                                } else {
                                    "Show Markdown source"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.markdown_source = !this.markdown_source;
                                    cx.notify();
                                })),
                        )
                    })
                    .children(
                        self.viewed
                            .as_ref()
                            .filter(|(_, shown)| id == "file" && matches!(shown, Shown::Picture))
                            .into_iter()
                            .flat_map(|(path, _)| {
                                let large = Act::Enlarge(path.clone());
                                let keep = Act::Keep(path.clone());
                                [
                                    self.icon_button(
                                        "large-file",
                                        GIcon::Expand,
                                        "Enlarge",
                                        large,
                                        cx,
                                    ),
                                    self.icon_button(
                                        "keep-file",
                                        GIcon::Corner,
                                        "Keep in a corner",
                                        keep,
                                        cx,
                                    ),
                                ]
                            }),
                    )
                    .children(file.into_iter().flat_map(|path| {
                        let shown = if remote::far(&path) { 1 } else { 3 };
                        [
                            self.icon_button(
                                "add-file",
                                GIcon::Clip,
                                "Add to message",
                                Act::Add(path.clone()),
                                cx,
                            ),
                            self.icon_button(
                                "edit-file",
                                GIcon::Compose,
                                "Open in editor",
                                Act::Edit(path.clone()),
                                cx,
                            ),
                            self.icon_button(
                                "reveal-file",
                                GIcon::ExternalLink,
                                "Open in its app",
                                Act::Reveal(path),
                                cx,
                            ),
                        ]
                        .into_iter()
                        .take(shown)
                    }))
                    .when(!self.prefs.shows("panel"), |s| {
                        s.child(self.icon_button(
                            "close-pane",
                            GIcon::Close,
                            "Close",
                            Act::Unpane,
                            cx,
                        ))
                    }),
            )
            .child(body)
            .children(self.commit_bar(id, window, cx))
            .children(self.pr_line(id, cx))
            .into_any_element()
    }

    fn connection_form(&self, id: &str, name: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        v_flex()
            .p(px(16.))
            .gap(px(12.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(brands::logo(brands::provider(id, name), 18., ink))
                    .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                    .child(
                        Button::new("close-connect")
                            .ghost()
                            .small()
                            .icon(GIcon::Close)
                            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                    ),
            )
            .when(!self.join_hint().is_empty(), |s| {
                s.child(
                    h_flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.search).text_size(ink.size(14.))),
                        )
                        .child(
                            Button::new("connect-provider")
                                .primary()
                                .rounded(ink.round)
                                .disabled(!self.join_ready())
                                .label("Connect")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.accept(window, cx);
                                })),
                        ),
                )
            })
            .children(
                self.join_said()
                    .filter(|_| self.join_ready())
                    .map(|why| div().text_color(ink.mute).child(why)),
            )
    }

    fn dock_hidden(&self) -> bool {
        self.settings.is_some()
            || self.home
            || (self.starting
                && self.at == 0
                && self.talks.first().is_some_and(|talk| talk.rows.is_empty()))
    }

    fn overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picker.as_ref()?;
        if picker.kind.inline() || picker.kind == Kinds::Split || self.search_inside() {
            return None;
        }
        if picker.kind == Kinds::Themes {
            return self.gallery(cx);
        }
        if !self.near
            && self.dock_hidden()
            && matches!(picker.kind, Kinds::Efforts | Kinds::Models | Kinds::Part(_))
        {
            let kind = picker.kind;
            let panel = match kind {
                Kinds::Efforts => self
                    .dial_panel(self.at, &ink, cx)
                    .map(|panel| div().child(panel)),
                Kinds::Models | Kinds::Part(_) => self
                    .model_panel(self.at, kind, &ink, cx)
                    .map(|(panel, _)| panel),
                _ => None,
            };
            if let Some(panel) = panel {
                return Some(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(px(96.))
                        .px(px(24.))
                        .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                        )
                        .child(motion::risen("picker-in", panel, ink.moves))
                        .into_any_element(),
                );
            }
        }
        let anchored = match picker.kind {
            Kinds::Efforts | Kinds::Part(_) => true,
            Kinds::Models => !self.dock_hidden(),
            _ => false,
        };
        if self.near || anchored {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                    )
                    .into_any_element(),
            );
        }
        let placed = Self::place_kind(picker.kind);
        let connecting = picker.kind == Kinds::Connect;
        let provider = self.join_provider().filter(|_| connecting);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(96.))
                .px(px(24.))
                .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(motion::risen(
                    "overlay-in",
                    h_flex()
                        .items_start()
                        .w_full()
                        .max_w(px(if connecting {
                            420.
                        } else if placed {
                            660.
                        } else {
                            560.
                        }))
                        .when(placed, |s| s.h(px(420.)))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when(placed, |s| {
                            s.child(self.place_column(picker.kind, &ink, cx))
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .when(placed, |s| s.h_full())
                                .children(
                                    provider
                                        .map(|(id, name)| self.connection_form(id, name, &ink, cx)),
                                )
                                .when(!connecting, |s| {
                                    s.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.))
                                            .pt(px(8.))
                                            .border_b(ink.edge)
                                            .border_color(ink.line)
                                            .child(self.search_row(picker.kind, &ink, cx)),
                                    )
                                })
                                .children(self.choices_list(cx)),
                        ),
                    ink.moves,
                ))
                .into_any_element(),
        )
    }

    fn stage(
        &mut self,
        hidden: bool,
        room: f32,
        tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let moves = ink.moves && !self.intro_active();
        if self.settings.is_some() {
            let page = v_flex().size_full().child(self.settings(hidden, cx));
            return motion::slid("settings-in", page, 10., moves).into_any_element();
        }
        if self.home {
            let what = match self.pages.open.clone() {
                _ if self.searching() => "search-in".to_string(),
                Some(id) => format!("page-in-{id}"),
                None if self.boxed => return self.home_view(hidden, room, cx),
                None => "home-in".to_string(),
            };
            let page = v_flex().size_full().child(self.home_view(hidden, room, cx));
            return motion::slid(SharedString::from(what), page, 10., moves).into_any_element();
        }
        let Some(open) = self.pane else {
            return div()
                .size_full()
                .flex()
                .child(self.grid_view(room, cx))
                .into_any_element();
        };
        if tight && !self.choosing() {
            let waiting = self
                .convs
                .iter()
                .enumerate()
                .filter(|(_, conv)| conv.ask.is_some())
                .map(|(side, conv)| (side, conv.key))
                .max_by_key(|(side, _)| *side == self.at);
            return div()
                .size_full()
                .relative()
                .bg(ink.code.blend(ink.page.opacity(0.5)))
                .child(motion::slid(
                    "pane-in",
                    v_flex()
                        .size_full()
                        .child(self.pane(open, hidden, window, cx)),
                    if self.prefs.pane_right() { 10. } else { -10. },
                    moves,
                ))
                .when_some(waiting, |s, (side, key)| {
                    let title = self
                        .known(key)
                        .map(|conv| self.title_of(conv))
                        .unwrap_or_default();
                    s.child(
                        div()
                            .id("waiting-banner")
                            .absolute()
                            .top(px(10.))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                Button::new("waiting-answer")
                                    .primary()
                                    .small()
                                    .label(format!("Waiting for your answer \u{b7} {title}"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.at = side;
                                        this.pane = None;
                                        this.refocus(window, cx);
                                        this.sync(cx);
                                    })),
                            ),
                    )
                })
                .into_any_element();
        }
        let right = self.prefs.pane_right();
        let width = pane_width(self.pane_width, room);
        let main = self.grid_view(room - width, cx);
        let inner = self.pane(open, hidden && !right, window, cx);
        let pane = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .child(motion::popped(
                "pane-in",
                h_flex()
                    .absolute()
                    .top_0()
                    .when(right, |s| s.left_0().border_l(ink.edge))
                    .when(!right, |s| s.right_0().justify_end().border_r(ink.edge))
                    .w(px(width + SPARE))
                    .h_full()
                    .bg(ink.code.blend(ink.page.opacity(0.5)))
                    .border_color(ink.line)
                    .child(v_flex().flex_none().w(px(width)).h_full().child(inner)),
                width * 0.6,
                right,
                moves,
            ))
            .child(
                div()
                    .id("pane-edge")
                    .absolute()
                    .top_0()
                    .when(right, |s| s.left(px(-3.)))
                    .when(!right, |s| s.right(px(-3.)))
                    .w(px(6.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(PaneEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
                    .on_click(cx.listener(|this, click: &ClickEvent, _, cx| {
                        if click.click_count() == 2 {
                            this.pane_width = PANE;
                            this.save_window(cx);
                            cx.notify();
                        }
                    })),
            );
        let both = div().size_full().flex();
        if right {
            both.child(main).child(pane).into_any_element()
        } else {
            both.child(pane).child(main).into_any_element()
        }
    }
}

pub fn choice(me: &WeakEntity<Gray>, name: impl Into<SharedString>, act: Act) -> PopupMenuItem {
    let me = me.clone();
    PopupMenuItem::new(name).on_click(move |_, window, cx| {
        let act = act.clone();
        let _ = me.update(cx, |this, cx| this.act(act, window, cx));
    })
}

pub fn pane_width(width: f32, room: f32) -> f32 {
    width.clamp(300., (room - 380.).max(300.))
}

fn printed(text: &str, ink: &Ink) -> Div {
    div()
        .font_family(ink.mono.clone())
        .text_size(ink.mono_size)
        .line_height(ink.mono_size * 1.6)
        .text_color(ink.mute)
        .children(
            text.lines()
                .map(|l| div().whitespace_nowrap().child(l.replace(' ', "\u{a0}"))),
        )
}

fn headlined(text: &str, words: SelectableText, ink: &Ink) -> Div {
    let short = text.chars().count() <= 200 && text.lines().count() <= 3;
    div()
        .flex_1()
        .min_w_0()
        .text_size(ink.size(if short { 22. } else { 16. }))
        .line_height(ink.size(if short { 30. } else { 26. }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(words)
}

fn bubble(words: SelectableText, ink: &Ink) -> Div {
    div()
        .min_w_0()
        .max_w(relative(0.75))
        .px(px(14.))
        .py(px(8.))
        .rounded(ink.round)
        .bg(ink.frame)
        .text_size(ink.size(16.))
        .line_height(ink.size(24.))
        .child(words)
}

impl Render for Gray {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let full = f32::from(window.viewport_size().width) / scale();
        let wide = full >= NARROW;
        let beside = full >= TIGHT;
        let studio = self.studio_panel(beside, &ink);
        let full = full - if beside && studio.is_some() { WIDE } else { 0. };
        self.tall = f32::from(window.viewport_size().height) / scale();
        if self.tree_of != self.conv_at(0).cwd {
            self.load_tree(cx);
        }
        if self.pane == Some("changes") {
            self.watch_busy(cx);
        }
        let zen = self.zen && !self.home && self.settings.is_none();
        let docked = !zen && self.sidebar && wide;
        let left = self.prefs.sidebar_left();
        let room = full - if docked { self.sidebar_width } else { 0. };
        let hidden = !docked;
        let chat = !self.home && self.settings.is_none();
        let aside = match self.pane.is_some() && chat && full >= TIGHT {
            true => self.pane_width,
            false => 0.,
        };
        self.pages.beside = docked || !zen && self.drawer && !wide;
        let covered = self.pane.is_some() && !self.home && full < TIGHT;
        let veiled = (self.home && !self.boxed, covered, self.conv().loading);
        if self.veiled != veiled {
            self.veiled = veiled;
            if self.picker.is_none() && self.settings.is_none() {
                cx.on_next_frame(window, |this, window, cx| this.refocus(window, cx));
            }
        }
        if let Some(browser) = &self.browser {
            let shown = self.pane == Some("browser")
                && !self.home
                && self.settings.is_none()
                && plugins::owned(Owner::Browser);
            let full = browser.update(cx, |browser, cx| {
                browser.show(shown, window, cx);
                browser.full()
            });
            if full {
                return div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(black())
                    .text_color(ink.text)
                    .text_size(ink.size(14.))
                    .font_family(cx.theme().font_family.clone())
                    .on_action(
                        cx.listener(|this, run: &app::Run, window, cx| {
                            this.run(&run.0, window, cx)
                        }),
                    )
                    .child(browser.clone());
            }
        }
        let shape = (room, self.pane_width, self.pane.is_some());
        if self.painted != shape {
            self.painted = shape;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        self.settle_theme(window, cx);
        self.keep_departing(window);
        if (0..self.switched.len()).any(|side| self.switching(side, &ink).is_some()) {
            window.request_animation_frame();
        }
        self.settle_tabs(window, cx);
        self.settle_ghosts(window, cx);
        let bare = self.uncovered();
        let first = self.starting && self.talks.first().is_some_and(|talk| talk.rows.is_empty());
        let page = self.home && self.settings.is_none() && self.pages.open.is_some();
        let art = (!first && (bare || !page && self.prefs.art_in_chats()))
            .then(|| self.backdrop(0, bare, cx))
            .flatten();
        let art = match self.dimming() {
            Some(gone) => {
                let bright = self.backdrop(0, true, cx);
                bright.map(|bright| {
                    let bright = bright.opacity(1. - gone);
                    div().absolute().inset_0().children(art).child(bright)
                })
            }
            None => art,
        };
        let covered_by_art = art.is_some();
        let strip = self.strip(hidden, covered_by_art && bare, cx);
        let stage = if zen {
            div()
                .size_full()
                .flex()
                .child(self.grid_view(room, cx))
                .into_any_element()
        } else {
            self.stage(false, room, full < TIGHT, window, cx)
        };
        let drawer = (!zen && self.drawer && !wide).then(|| {
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .when(!left, |s| s.justify_end())
                .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.drawer = false;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(self.sidebar(cx)),
                )
        });
        let filler = self.find.is_some().then(|| find::filler(cx));
        div()
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .flex()
            .bg(ink.side)
            .text_color(ink.text)
            .text_size(ink.size(14.))
            .font_family(cx.theme().font_family.clone())
            .on_action(cx.listener(|this, run: &app::Run, window, cx| this.run(&run.0, window, cx)))
            .on_action(cx.listener(|this, _: &app::Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &app::Complete, window, cx| {
                if this.command_picker_tab(window, cx) || this.step_lane(1, window, cx) {
                    cx.stop_propagation();
                } else if this.picker.is_some() {
                    this.complete(window, cx);
                } else if !this.take_ghost(window, cx) {
                    window.focus_next(cx);
                }
            }))
            .capture_key_down(cx.listener(|this, _, _, cx| this.skip_intro(cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.skip_intro(cx)))
            .capture_action(cx.listener(Self::copying))
            .on_action(cx.listener(Self::paste_inline))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.move_pick(-1, cx)
                    || this.find_arrow(-1, window, cx)
                    || this.step_recall(-1, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                if this.step_lane(-1, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.step_lane(1, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.move_pick(1, cx)
                    || this.find_arrow(1, window, cx)
                    || this.step_recall(1, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .drag_over::<ExternalPaths>({
                let mark = ink.pick;
                move |s, _, _, _| s.border_2().border_color(mark)
            })
            .on_drop(cx.listener(
                |this, paths: &ExternalPaths, window, cx| match this.settings {
                    Some(app::Tab::Appearance) => this.hang(paths.paths(), window, cx),
                    _ => this.attach(paths.paths(), window, cx),
                },
            ))
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<SidebarEdge>, _, cx| {
                    let x = f32::from(drag.event.position.x) / scale();
                    this.sidebar_width = sidebar_width(if left { x } else { full - x });
                    cx.notify();
                }),
            )
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<PaneEdge>, _, cx| {
                    let x = f32::from(drag.event.position.x) / scale();
                    let (from, to) = if left {
                        (full - room, full)
                    } else {
                        (0., room)
                    };
                    let width = if this.prefs.pane_right() {
                        to - x
                    } else {
                        x - from
                    };
                    this.pane_width = pane_width(width, room);
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &SidebarEdge, _, cx| this.save_window(cx)))
            .on_drop(cx.listener(|this, _: &PaneEdge, _, cx| this.save_window(cx)))
            .when(docked && left, |s| s.child(self.sidebar(cx)))
            .child(
                v_flex().flex_1().min_w_0().h_full().child(
                    v_flex()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .when(art.is_some(), |s| s.bg(ink.page))
                        .children(art)
                        .when(covered_by_art && bare && self.intro_active(), |s| {
                            s.child(crate::intro::welcome_wash(ink.page))
                        })
                        .when(!zen, |s| s.child(strip))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .when(!covered_by_art, |s| s.bg(ink.page))
                                .child(stage)
                                .when(zen, |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .top(px(10.))
                                            .right(px(if self.grid.many() { 48. } else { 12. }))
                                            .opacity(0.75)
                                            .hover(|s| s.opacity(1.))
                                            .child(
                                                Button::new("exit-zen")
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded(ink.round)
                                                    .px(px(10.))
                                                    .border(ink.edge)
                                                    .border_color(ink.line)
                                                    .bg(ink.frame)
                                                    .child(
                                                        h_flex()
                                                            .gap(px(5.))
                                                            .text_size(ink.size(12.))
                                                            .text_color(ink.mute)
                                                            .child(
                                                                Icon::new(GIcon::Zen).size(px(12.)),
                                                            )
                                                            .child("Exit Zen mode"),
                                                    )
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.act(Act::Zen, window, cx)
                                                        },
                                                    )),
                                            ),
                                    )
                                })
                                .children(
                                    (self.home || self.settings.is_some())
                                        .then(|| self.landing(0, cx))
                                        .flatten(),
                                ),
                        ),
                ),
            )
            .when(docked && !left, |s| s.child(self.sidebar(cx)))
            .children(drawer)
            .children(studio)
            .children(filler)
            .children(self.float_view(window, cx))
            .children(self.overlay(cx))
            .children(self.asked.as_ref().map(|asked| asked.draw(ink.moves)))
            .children(self.command_picker_view(cx))
            .children(self.command_panel_view(cx))
            .children(self.undo_view(cx))
            .children(self.lens_view(window, cx))
            .children(self.spreading(window))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(if docked && left {
                        self.sidebar_width
                    } else {
                        0.
                    }))
                    .right(px(aside
                        + if docked && !left {
                            self.sidebar_width
                        } else {
                            0.
                        }))
                    .child(flash::view(cx)),
            )
    }
}

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

use crate::art::motion::{self, risen};
use crate::chat::snooze;
use crate::code::worktree;
use crate::extend::leaves::SEARCH;
use crate::look::theme::{px, scale};
use crate::system::remote;
use serde_json::{Value, json};

use crate::agents::aside;
use crate::agents::follow::Relay;
use crate::agents::grid::Way;
use crate::agents::subagents::Subagent;
use crate::app::{
    self, Act, Conv, Gray, Kinds, MIXED, NARROW, NO_MODEL, PANE, Prompt, RECENT, ROWS_SHOWN,
    Resend, SIDEBAR, Side, TIGHT, effort_name, folder_name, home, sidebar_width,
};
use crate::art::brands;
use crate::art::dither::{Dial, Paint, between, dial};
use crate::art::icons::GIcon;
use crate::chat::find;
use crate::chat::flash;
use crate::chat::math;
use crate::chat::mermaid;
use crate::chat::model::{
    self, Item, Kind, Level, Offer, Picture, READS, Report, Row, SEARCHES, Tally, Tool, ago,
    text_of, took,
};
use crate::chat::shell::Verb;
use crate::code::files::Shown;
use crate::config::actions;
use crate::config::prefs::{self, AROUND, GAP, MESSAGE_BOX, PANE as TABS};
use crate::extend::named;
use crate::extend::pages;
use crate::extend::plugins::{self, Owner};
use crate::extend::views::{self, Place};
use crate::look::studio::WIDE;
use crate::look::theme::{Ink, hex, ink};
use crate::models::connect::OFFERS;
use crate::models::usage::tokens;
use crate::panes::browser;
use crate::panes::lens;
use crate::panes::terminal::TermEdge;

mod composer;
mod pane;
mod question;
mod sidebar;
mod stage;
mod tabs;
mod transcript;

pub(crate) use transcript::line_glyph;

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
    let listed = match drawn {
        true => clean_lists(&spaced),
        false => spaced.as_ref().into(),
    };
    let maths = math::marked(&listed);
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

fn clean_lists(text: &str) -> Cow<'_, str> {
    if !text.contains('[') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        if fence.is_none() {
            let trimmed = line.trim_start_matches([' ', '\t']);
            let indent = &line[..line.len() - trimmed.len()];
            if let Some(after_bullet) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .map(str::trim_start)
                && let Some(after_open) = after_bullet.strip_prefix('[')
            {
                let after_digits = after_open.trim_start_matches(|c: char| c.is_ascii_digit());
                let digits = &after_open[..after_open.len() - after_digits.len()];
                if !digits.is_empty()
                    && let Some(rest) = after_digits.strip_prefix("] ")
                {
                    out.push_str(indent);
                    out.push_str(digits);
                    out.push_str(". ");
                    out.push_str(rest);
                    changed = true;
                    continue;
                }
            }
        }
        out.push_str(line);
        fence = fenced(fence, bare);
    }
    match changed {
        true => out.into(),
        false => text.into(),
    }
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
    let icon = Icon::new(GIcon::Working)
        .with_size(px(14.))
        .text_color(color);
    motion::alive(icon, |whole| {
        let center = whole.center();
        Arc::new(move |_, _, turned| {
            let at = ease_in_out(motion::phase(Duration::from_millis(800)));
            *turned = TransformationMatrix::unit()
                .translate(center)
                .rotate(percentage(at).into())
                .translate(center.map(|along| along * -1.));
        })
    })
}

fn swept(said: String, ink: &Ink) -> AnyElement {
    let (mute, text) = (ink.mute, ink.text);
    motion::alive(said, move |whole| {
        Arc::new(move |letter, color, _| {
            let light = (motion::phase(Duration::from_millis(2400)) / 0.7).min(1.) * 1.6 - 0.3;
            let along = (letter.center().x - whole.origin.x) / whole.size.width;
            let lit = (1. - (along - light).abs() / 0.28).max(0.);
            let faded = color.a / mute.a;
            *color = between(mute, text, lit);
            color.a *= faded;
        })
    })
    .text_color(mute)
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

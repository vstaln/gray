use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui_kit::base::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;

use crate::app::{self, Act, Gray, home};
use crate::art::brands;
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::chat::flash;
use crate::chat::math;
use crate::look::theme::{Ink, ink};
use crate::panes::browser;
use crate::panes::stage;
use crate::system::remote;
use crate::view::choice;

const LONGEST: usize = 48;
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif"];
const FILMS: [&str; 6] = ["mp4", "webm", "mov", "mkv", "m4v", "avi"];
const PLAYED: [&str; 12] = [
    "mp3", "wav", "ogg", "flac", "m4a", "opus", "pdf", "docx", "xlsx", "pptx", "odt", "epub",
];

struct Named {
    cwd: PathBuf,
}

#[derive(Clone)]
struct Found {
    path: PathBuf,
    line: Option<usize>,
    folder: bool,
}

fn ending(path: &Path) -> String {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    end.to_ascii_lowercase()
}

fn numbered(said: &str) -> (&str, Option<usize>) {
    let Some((path, tail)) = said.rsplit_once(':') else {
        return (said, None);
    };
    let first = tail.split('-').next().unwrap_or(tail);
    match first.parse() {
        Ok(line) => (path, Some(line)),
        Err(_) => (said, None),
    }
}

fn find(said: &str, cwd: &Path) -> Option<Found> {
    find_among(said, cwd, &[])
}

fn find_among(said: &str, cwd: &Path, told: &[PathBuf]) -> Option<Found> {
    let (said, line) = numbered(said.strip_prefix("file://").unwrap_or(said));
    let near = Path::new(said);
    near.file_name()?;
    if !said.contains('/') && near.extension().is_none() {
        return None;
    }
    let mut places = match said.strip_prefix("~/") {
        Some(rest) => vec![home().join(rest)],
        None => vec![cwd.join(near)],
    };
    if !said.starts_with(['/', '~']) {
        places.extend(told.iter().map(|dir| dir.join(near)));
    }
    if !said.contains('/') {
        places.push(home().join("Downloads").join(near));
    }
    places.into_iter().find_map(|path| {
        let folder = path.metadata().ok()?.is_dir();
        Some(Found { path, line, folder })
    })
}

fn order(found: &Found) -> SharedString {
    let line = found.line.unwrap_or(0);
    format!("show:{line}:{}", found.path.display()).into()
}

pub fn link(url: &str, cwd: &Path) -> Option<SharedString> {
    if remote::far(cwd) || (url.contains("://") && !url.starts_with("file://")) {
        return None;
    }
    find(&url.replace("%20", " "), cwd).map(|found| order(&found))
}

fn words(text: &str) -> Vec<(Range<usize>, bool)> {
    let (mut out, mut at) = (Vec::new(), 0);
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim();
        let mark = ['`', '~'].into_iter().find_map(|c| {
            let run = bare.len() - bare.trim_start_matches(c).len();
            (run >= 3).then(|| &bare[..run])
        });
        match (fence, mark) {
            (Some(open), Some(mark)) if mark.starts_with(open) && mark == bare => fence = None,
            (Some(_), _) => {}
            (None, Some(mark)) if !bare[mark.len()..].contains('`') => fence = Some(mark),
            _ if line.starts_with(['\t', ' '])
                && line.len() - line.trim_start().len() >= 4
                && !bare.starts_with(['-', '*', '+'])
                && !bare.starts_with(|c: char| c.is_ascii_digit()) => {}
            _ if bare.starts_with('[') && bare.contains("]:") => {}
            _ => spoken(line, start, &mut out),
        }
    }
    out
}

fn spoken(line: &str, start: usize, out: &mut Vec<(Range<usize>, bool)>) {
    let mut at = 0;
    while let Some(first) = line[at..].chars().next() {
        let rest = &line[at..];
        at += match first {
            '`' => {
                let ticks = &rest[..rest.len() - rest.trim_start_matches('`').len()];
                match rest[ticks.len()..].find(ticks) {
                    Some(n) => {
                        let whole = n + 2 * ticks.len();
                        if ticks.len() == 1 {
                            out.push((start + at..start + at + whole, true));
                        }
                        whole
                    }
                    None => ticks.len(),
                }
            }
            '[' => {
                let label = rest.find("](").filter(|n| !rest[1..*n].contains('['));
                let end = label.and_then(|n| Some(n + rest[n..].find(')')? + 1));
                end.unwrap_or(1)
            }
            '<' => rest.find('>').map_or(1, |n| n + 1),
            c if c.is_whitespace() || "|()]".contains(c) => c.len_utf8(),
            _ => {
                let stop = |c: char| c.is_whitespace() || "`[]<|()".contains(c);
                let end = rest.find(stop).unwrap_or(rest.len());
                let word = &rest[..end];
                let left = word.trim_start_matches(['"', '\'', '*', '“', '‘']);
                let said = left.trim_end_matches(|c| "\"'*”’.,;:!?}".contains(c));
                if !said.is_empty() && !said.contains("://") {
                    let from = start + at + word.len() - left.len();
                    out.push((from..from + said.len(), false));
                }
                end
            }
        };
    }
}

fn linked(text: &str, cwd: &Path) -> Option<String> {
    let bare = |(at, code): &(Range<usize>, bool)| match code {
        true => text[at.start + 1..at.end - 1].to_string(),
        false => text[at.clone()].replace("\\_", "_"),
    };
    let rooted = |said: &str| said.starts_with('/') || said.starts_with("~/");
    let mut said = words(text);
    said.retain(|word| text[word.0.clone()].contains(['.', '/']));
    let mut told: Vec<PathBuf> = Vec::new();
    for word in said.iter().map(bare).filter(|word| rooted(word)) {
        let dir = find(&word, cwd).and_then(|found| match found.folder {
            true => Some(found.path),
            false => Some(found.path.parent()?.to_path_buf()),
        });
        told.extend(dir.filter(|dir| !told.contains(dir)));
    }
    let (mut out, mut done) = (String::new(), 0);
    for word in &said {
        let name = bare(word);
        if word.1 && find(&name, cwd).is_some() {
            continue;
        }
        let Some(found) = find_among(&name, cwd, &told) else {
            continue;
        };
        let deep = rooted(&name) && name.trim_end_matches('/').matches('/').count() > 1;
        let path = found.path.display().to_string();
        if found.folder && !deep && !name.starts_with('~') || path.contains(['<', '>', '\n']) {
            continue;
        }
        let line = found.line.map(|line| format!(":{line}"));
        let label = &text[word.0.clone()];
        out.push_str(&text[done..word.0.start]);
        out.push_str(&format!("[{label}](<{path}{}>)", line.unwrap_or_default()));
        done = word.0.end;
    }
    (done > 0).then(|| out + &text[done..])
}

pub fn marked<'a>(text: &'a str, cwd: &Path) -> Cow<'a, str> {
    thread_local! {
        static MADE: RefCell<HashMap<(u64, usize), Option<String>>> = Default::default();
    }
    if remote::far(cwd) || !text.contains(['.', '/']) {
        return text.into();
    }
    let mut hasher = DefaultHasher::new();
    (text, cwd).hash(&mut hasher);
    let key = (hasher.finish(), text.len());
    let made = MADE.with_borrow(|made| made.get(&key).cloned());
    let made = made.unwrap_or_else(|| {
        let fresh = linked(text, cwd);
        MADE.with_borrow_mut(|made| {
            if made.len() > 512 {
                made.clear();
            }
            made.insert(key, fresh.clone());
        });
        fresh
    });
    made.map_or(text.into(), Cow::Owned)
}

pub fn ask(target: &str, window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(app::Run(format!("menu:{target}").into())), cx)
}

pub struct Asking;

impl Global for Asking {}

pub struct Asked {
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    _closed: Subscription,
}

impl Asked {
    pub fn draw(&self, moves: bool) -> Deferred {
        let menu = anchored()
            .position(self.at)
            .snap_to_window_with_margin(gpui_kit::px(8.))
            .child(motion::risen(
                "asked-in",
                div().child(self.menu.clone()),
                moves,
            ));
        deferred(menu).with_priority(2)
    }
}

fn offers(menu: PopupMenu, target: String, me: &WeakEntity<Gray>) -> PopupMenu {
    let copy = |name: &'static str, text: String| {
        PopupMenuItem::new(name).on_click(move |_, _, cx| flash::copy(text.clone(), cx))
    };
    let path = target.strip_prefix("show:").and_then(|t| t.split_once(':'));
    let Some((line, path)) = path else {
        let mut menu = menu;
        if site(&target).is_some() {
            let url = target.clone();
            menu = menu.item(
                PopupMenuItem::new("Open in your browser")
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
            if browser::find().is_some()
                && crate::extend::plugins::owned(crate::extend::plugins::Owner::Browser)
            {
                menu = menu.item(choice(me, "Open in Gray", Act::Visit(target.clone())));
            }
        }
        return menu.item(copy("Copy link", target));
    };
    let path = PathBuf::from(path);
    let folder = path.is_dir();
    let there = app_for(&path);
    let mut menu = menu;
    if there.is_none() {
        let line = line.parse().ok().filter(|line| *line > 0);
        let act = match line {
            Some(line) => Act::Line(path.clone(), line),
            None => Act::File(path.clone()),
        };
        menu = menu.item(choice(me, "Open", act));
        if crate::system::parcel::picture(&path) {
            menu = menu.item(choice(me, "Keep in a corner", Act::Keep(path.clone())));
        }
        if stage::page(&path) {
            menu = menu.item(choice(me, "Open as a page", Act::Play(path.clone())));
        }
        if !stage::plays(&path) {
            menu = menu.item(choice(me, "Open in editor", Act::Edit(path.clone())));
        }
    }
    let name = if folder { "Open" } else { "Open in its app" };
    menu = menu.item(choice(me, name, Act::Reveal(path.clone())));
    if folder {
        menu = menu.item(choice(me, "Open in editor", Act::Edit(path.clone())));
    } else {
        if let Some(parent) = path.parent() {
            menu = menu.item(choice(me, "Open its folder", Act::Reveal(parent.into())));
        }
        let (me, path) = (me.clone(), path.clone());
        menu = menu.item(
            PopupMenuItem::new("Add to message").on_click(move |_, window, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.attach(std::slice::from_ref(&path), window, cx)
                });
            }),
        );
    }
    menu.separator()
        .item(copy("Copy path", path.display().to_string()))
}

impl Gray {
    pub fn ask_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (me, target) = (cx.weak_entity(), target.to_string());
        let menu = PopupMenu::build(window, cx, move |menu, _, _| offers(menu, target, &me));
        let before = window.focused(cx);
        let _closed = cx.subscribe_in(
            &menu,
            window,
            move |this, menu, _: &DismissEvent, window, cx| {
                if this.asked.take().is_some() {
                    cx.remove_global::<Asking>();
                }
                if menu.focus_handle(cx).contains_focused(window, cx) {
                    match &before {
                        Some(before) => before.focus(window, cx),
                        None => this.refocus(window, cx),
                    }
                }
                cx.notify();
            },
        );
        menu.focus_handle(cx).focus(window, cx);
        let at = window.mouse_position();
        cx.set_global(Asking);
        self.asked = Some(Asked { menu, at, _closed });
        cx.notify();
    }
}

pub fn app_for(path: &Path) -> Option<PathBuf> {
    let end = ending(path);
    if stage::plays(path) {
        return None;
    }
    if path.is_dir() || FILMS.contains(&end.as_str()) || PLAYED.contains(&end.as_str()) {
        return Some(path.to_path_buf());
    }
    if PICTURES.contains(&end.as_str()) {
        return None;
    }
    let mut start = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    std::io::Read::read_to_end(&mut std::io::Read::take(file, 4096), &mut start).ok()?;
    let folder = path.parent().filter(|_| start.contains(&0))?;
    Some(folder.to_path_buf())
}

fn picture(found: &Found, size: f32, ink: &Ink) -> AnyElement {
    let name = found.path.file_name().unwrap_or_default().to_string_lossy();
    let end = ending(&found.path);
    match brands::file(&name).filter(|_| !found.folder) {
        Some((brand, color)) => brands::mark(brands::path(brand), size, ink)
            .text_color(color)
            .into_any_element(),
        None => Icon::new(match end.as_str() {
            _ if found.folder => GIcon::Folder,
            end if PICTURES.contains(&end) => GIcon::Image,
            end if FILMS.contains(&end) => GIcon::Film,
            _ => GIcon::FileText,
        })
        .with_size(px(size))
        .text_color(ink.mute)
        .into_any_element(),
    }
}

#[derive(Clone)]
enum Target {
    Site(Option<&'static str>),
    File(Found),
}

struct Linked {
    cwd: PathBuf,
}

fn site(url: &str) -> Option<Option<&'static str>> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#', ':']).next()?;
    let name = host.rsplit('.').nth(1).unwrap_or("");
    Some(brands::server(name))
}

impl MarkdownPlugin for Linked {
    fn name(&self) -> &str {
        "linked"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else {
            return None;
        };
        match link.children.first()? {
            Node::Text(_) | Node::Strong(_) | Node::Emphasis(_) => {}
            Node::InlineCode(code) if find(&code.value, &self.cwd).is_none() => {}
            _ => return None,
        }
        let target = match site(&link.url) {
            Some(brand) => Target::Site(brand),
            None if remote::far(&self.cwd) => return None,
            None => Target::File(find(&link.url.replace("%20", " "), &self.cwd)?),
        };
        Some(MarkdownNode::new(self.name().to_string(), target))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let ink = ink(cx);
        let size = f32::from(context.font_size());
        let icon = match node.data::<Target>()? {
            Target::Site(Some(brand)) => {
                brands::mark(brands::path(brand), size, &ink).into_any_element()
            }
            Target::Site(None) => Icon::new(GIcon::Globe)
                .with_size(px(size))
                .text_color(ink.mute)
                .into_any_element(),
            Target::File(found) => picture(found, size, &ink),
        };
        let row = h_flex().h(px(size)).pr(px(4.)).cursor_pointer().child(icon);
        Some(InlineElement::new(row).with_baseline(px(size * 0.85)))
    }
}

impl MarkdownPlugin for Named {
    fn name(&self) -> &str {
        "named-file"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineCode(code) = node else {
            return None;
        };
        let found = find(&code.value, &self.cwd)?;
        let source = cx.node_source(node)?.to_string();
        let node = MarkdownNode::new(self.name().to_string(), found);
        Some(node.text(code.value.clone()).markdown(source))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let found = node.data::<Found>()?.clone();
        let ink = ink(cx);
        let said = node.as_text();
        let name = found.path.file_name()?.to_string_lossy().into_owned();
        let shown = match said.chars().count() > LONGEST {
            true => name.clone(),
            false => said.to_string(),
        };
        let size = f32::from(context.font_size());
        let icon = picture(&found, size, &ink);
        let about = match found.path.strip_prefix(home()) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => found.path.display().to_string(),
        };
        let id = node.source_range().map_or(0, |range| range.start);
        let row = h_flex()
            .id(("named", id))
            .gap(px(4.))
            .cursor_pointer()
            .text_size(context.font_size())
            .line_height(context.line_height())
            .text_color(cx.theme().link)
            .child(icon)
            .child(div().whitespace_nowrap().child(shown))
            .hover(|s| s.underline())
            .tooltip(move |window, cx| match cx.has_global::<Asking>() {
                true => cx.new(|_| EmptyView).into(),
                false => Tooltip::new(about.clone()).build(window, cx),
            })
            .on_aux_click({
                let order = order(&found);
                move |event, window, cx| {
                    if event.is_right_click() {
                        cx.stop_propagation();
                        ask(&order, window, cx);
                    }
                }
            })
            .on_click(move |_, window, cx| {
                window.dispatch_action(Box::new(app::Run(order(&found))), cx)
            });
        Some(InlineElement::new(row))
    }
}

pub fn extensions(cwd: Option<&Path>) -> MarkdownExtensions {
    static MADE: Mutex<Option<HashMap<PathBuf, MarkdownExtensions>>> = Mutex::new(None);
    let Some(cwd) = cwd else {
        return math::extensions();
    };
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    made.get_or_insert_default()
        .entry(cwd.to_path_buf())
        .or_insert_with(|| {
            let mut hasher = DefaultHasher::new();
            cwd.hash(&mut hasher);
            let linked = math::extensions().plugin(Linked {
                cwd: cwd.to_path_buf(),
            });
            let all = match remote::far(cwd) {
                true => linked,
                false => linked.plugin(Named {
                    cwd: cwd.to_path_buf(),
                }),
            };
            all.parser_revision(hasher.finish())
        })
        .clone()
}

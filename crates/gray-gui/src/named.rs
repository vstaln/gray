use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui_kit::base::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;

use crate::app::{self, home};
use crate::brands;
use crate::icons::GIcon;
use crate::math;
use crate::remote;
use crate::theme::{Ink, ink};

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

pub fn app_for(path: &Path) -> Option<PathBuf> {
    let end = ending(path);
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
            .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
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

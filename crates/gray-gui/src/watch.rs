use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray, home};
use crate::browser;
use crate::icons::GIcon;
use crate::model::{Kind, Tool, base};
use crate::remote;
use crate::shell::{self, Verb};
use crate::theme::{Ink, px};
use crate::view;

const WRITTEN: [&str; 5] = ["content", "new_string", "new_str", "patch", "command"];
const LONGEST: u64 = 2_000_000;
const TELLING: usize = 12;
const RECENT: usize = 400;
const EARLIER: usize = 20;

#[derive(Default)]
pub struct Watch {
    step: Option<(usize, String)>,
    scroll: ScrollHandle,
}

fn words(script: &str) -> Vec<&str> {
    let apart = |c: char| c.is_whitespace() || "'\"`=;|&<>(),".contains(c);
    script.split(apart).filter(|w| !w.is_empty()).collect()
}

fn entered(words: &[&str], dirs: &mut Vec<PathBuf>) {
    for pair in words.windows(2).filter(|pair| pair[0] == "cd") {
        let next = match pair[1].strip_prefix('~') {
            Some(rest) => home().join(rest.trim_start_matches('/')),
            None => dirs.last().cloned().unwrap_or_default().join(pair[1]),
        };
        if next.is_dir() {
            dirs.push(next);
        }
    }
}

fn files_of(tool: &Tool, before: &[String], cwd: &Path) -> Vec<PathBuf> {
    if !tool.shell() {
        let path = ["path", "file_path"]
            .iter()
            .find_map(|key| tool.args[*key].as_str());
        let path = path.filter(|p| !p.is_empty()).map(PathBuf::from);
        return path
            .map(|p| remote::placed(cwd, cwd.join(p)))
            .into_iter()
            .collect();
    }
    if remote::far(cwd) {
        return Vec::new();
    }
    let script = tool.subject();
    let words = words(&script);
    let mut dirs = vec![cwd.to_path_buf()];
    for script in before {
        entered(&self::words(script), &mut dirs);
    }
    entered(&words, &mut dirs);
    let mut out: Vec<PathBuf> = Vec::new();
    for name in tool.files() {
        let same = words.iter().filter(|w| base(w) == name);
        let found = same
            .flat_map(|word| {
                let near = dirs.iter().rev().map(|dir| match word.strip_prefix("~/") {
                    Some(rest) => home().join(rest),
                    None => dir.join(word),
                });
                near.collect::<Vec<_>>()
            })
            .find(|path| path.is_file());
        if let Some(path) = found.filter(|path| !out.contains(path)) {
            out.push(path);
        }
    }
    out
}

fn written(tool: &Tool) -> String {
    let said = WRITTEN.iter().find_map(|key| tool.args[*key].as_str());
    match said {
        Some(said) if !tool.shell() => said.to_string(),
        _ => shell::without_kit(&tool.subject()),
    }
}

fn landing(path: &Path, text: &str) -> Option<usize> {
    if remote::far(path) || path.metadata().ok()?.len() > LONGEST {
        return None;
    }
    let file = std::fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = file.lines().map(str::trim).collect();
    let told = text.lines().map(str::trim).filter(|l| l.len() >= TELLING);
    told.take(RECENT).find_map(|line| {
        let mut at = (0..lines.len()).filter(|n| lines[*n] == line);
        at.next().filter(|_| at.next().is_none()).map(|n| n + 1)
    })
}

impl Gray {
    fn step_of(&self, key: usize, id: &str) -> Option<&Tool> {
        let items = self.known(key)?.turns.iter().rev().flat_map(|t| &t.items);
        items.rev().find_map(|item| match &item.kind {
            Kind::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    fn touched(&self, key: usize, tool: &Tool) -> Vec<PathBuf> {
        let Some(conv) = self.known(key) else {
            return Vec::new();
        };
        let items = conv.turns.iter().rev().flat_map(|t| t.items.iter().rev());
        let tools = items.filter_map(|item| match &item.kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        });
        let earlier = tools.skip_while(|t| t.id != tool.id).skip(1);
        let scripts = earlier.filter(|t| t.shell()).take(EARLIER);
        let mut before: Vec<String> = scripts.map(Tool::subject).collect();
        before.reverse();
        files_of(tool, &before, &conv.cwd)
    }

    fn watched(&self) -> Option<(usize, &Tool)> {
        if let Some((key, id)) = &self.watch.step
            && let Some(tool) = self.step_of(*key, id)
        {
            return Some((*key, tool));
        }
        let conv = self.conv();
        let items = conv.turns.iter().rev().flat_map(|t| t.items.iter().rev());
        let tools = items.filter_map(|item| match &item.kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        });
        tools.into_iter().next().map(|tool| (conv.key, tool))
    }

    pub fn watch(
        &mut self,
        step: Option<(usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.watch = Watch {
            step,
            scroll: ScrollHandle::new(),
        };
        if self.pane != Some("live") || self.home || self.settings.is_some() {
            self.act(Act::Pane("live"), window, cx);
        }
        cx.notify();
    }

    pub fn open_step(
        &mut self,
        key: usize,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self.step_of(key, &id) else {
            return;
        };
        if !tool.done {
            return self.watch(None, window, cx);
        }
        let url = tool.args["url"].as_str().filter(|url| {
            let web = url.starts_with("https://") || url.starts_with("http://");
            web && browser::find().is_some()
        });
        if let Some(url) = url.map(str::to_string) {
            return self.act(Act::Visit(url), window, cx);
        }
        let files = self.touched(key, tool);
        match files.as_slice() {
            [path] if !tool.failed => {
                let act = match landing(path, &written(tool)) {
                    Some(line) => Act::Line(path.clone(), line),
                    None => Act::File(path.clone()),
                };
                self.act(act, window, cx)
            }
            _ => self.watch(Some((key, id)), window, cx),
        }
    }

    pub fn live_title(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let Some((_, tool)) = self.watched() else {
            return div();
        };
        let (said, what) = match tool.lines(0).into_iter().next() {
            Some((_, said, what)) if !tool.draft => (said, what),
            _ => tool.doing(),
        };
        h_flex()
            .gap(px(8.))
            .text_size(ink.size(13.))
            .when(!tool.done, |s| s.child(view::spinner(ink.mute)))
            .child(div().flex_none().child(said))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(ink.mute)
                    .child(what),
            )
            .when(self.watch.step.is_some(), |s| {
                s.child(
                    Button::new("live-latest")
                        .ghost()
                        .xsmall()
                        .flex_none()
                        .label("Latest")
                        .tooltip("Follow what Gray is doing now")
                        .on_click(cx.listener(|this, _, window, cx| this.watch(None, window, cx))),
                )
            })
    }

    pub fn live_pane(&self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let Some((key, tool)) = self.watched() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink.mute)
                .child("What Gray writes and runs shows here")
                .into_any_element();
        };
        let scroll = &self.watch.scroll;
        if !tool.done && scroll.offset().y <= -scroll.max_offset().y + px(24.) {
            scroll.scroll_to_bottom();
        }
        let text = written(tool);
        let files = if tool.draft {
            Vec::new()
        } else {
            self.touched(key, tool)
        };
        let language = match files.first() {
            _ if tool.shell() => "bash",
            Some(path) => shell::language(&base(&path.to_string_lossy())),
            None => "",
        };
        let output = match (tool.done, tool.draft) {
            (true, _) => tool.said().to_string(),
            (_, true) => String::new(),
            _ => tool.tail.join("\n"),
        };
        let chips = files.into_iter().enumerate().map(|(n, path)| {
            let name = base(&path.to_string_lossy());
            let told = path.display().to_string();
            let text = text.clone();
            Button::new(("live-file", n))
                .ghost()
                .small()
                .child(
                    h_flex()
                        .gap(px(6.))
                        .child(Icon::new(GIcon::File).size(px(14.)).text_color(ink.mute))
                        .child(name),
                )
                .tooltip(format!("Open {told}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let act = match landing(&path, &text) {
                        Some(line) => Act::Line(path.clone(), line),
                        None => Act::File(path.clone()),
                    };
                    this.act(act, window, cx)
                }))
        });
        let chips: Vec<Button> = chips.collect();
        v_flex()
            .id("live")
            .track_scroll(scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .pb(px(20.))
            .gap(ink.gap(12.))
            .when(!chips.is_empty(), |s| {
                s.child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .mx(px(-8.))
                        .gap(px(4.))
                        .children(chips),
                )
            })
            .child(div().flex_none().child(view::verbatim(
                ("live-text", 0usize),
                language,
                &text,
                cx,
            )))
            .when(!output.trim().is_empty(), |s| {
                s.child(
                    div()
                        .flex_none()
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(ink.line)
                        .text_color(ink.mute)
                        .child(view::verbatim(("live-output", 0usize), "", &output, cx)),
                )
            })
            .into_any_element()
    }
}

pub fn opens(tool: &Tool) -> bool {
    tool.verb() != Some(Verb::Wait) && !tool.id.is_empty()
}

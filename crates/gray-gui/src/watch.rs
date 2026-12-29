use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Conv, Gray, TIGHT, home};
use crate::browser;
use crate::icons::GIcon;
use crate::model::{Kind, Tool, base};
use crate::remote;
use crate::shell::{self, Code, Verb};
use crate::theme::{Ink, px, scale};
use crate::view;

const WRITTEN: [&str; 8] = [
    "content",
    "Content",
    "new_string",
    "new_str",
    "Replacement",
    "patch",
    "command",
    "CommandLine",
];
const LONGEST: u64 = 2_000_000;
const TELLING: usize = 12;
const RECENT: usize = 400;
const EARLIER: usize = 20;
const LEAST: f32 = 380.;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Follow {
    #[default]
    Idle,
    Shown,
    Shut,
}

#[derive(Default)]
pub struct Watch {
    code: Option<usize>,
    step: Option<(usize, String)>,
    scroll: ScrollHandle,
}

impl Conv {
    pub fn began_code(&mut self) -> bool {
        let writing = self.follow == Follow::Idle && {
            let turn = self.turns.last();
            turn.is_some_and(|turn| turn.busy().any(|tool| tool.code().is_some()))
        };
        if writing {
            self.follow = Follow::Shown;
        }
        writing
    }
}

fn steps(conv: &Conv) -> impl Iterator<Item = &Tool> {
    let items = conv.turns.iter().rev().flat_map(|t| t.items.iter().rev());
    items.filter_map(|item| match &item.kind {
        Kind::Tool(tool) => Some(tool),
        _ => None,
    })
}

fn headed(busy: bool, said: String, what: String, ink: &Ink) -> Div {
    h_flex()
        .gap(px(8.))
        .text_size(ink.size(13.))
        .when(busy, |s| s.child(view::spinner(ink.mute)))
        .child(div().flex_none().child(said))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(ink.mute)
                .child(what),
        )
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
        let path = ["path", "Path", "file_path"]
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
        _ if !tool.shell() => {
            if let Some(edits) = tool.args["edits"]
                .as_array()
                .or_else(|| tool.args["Edits"].as_array())
            {
                let joined: Vec<&str> = edits
                    .iter()
                    .filter_map(|e| {
                        ["Replacement", "new_string", "new_str", "content", "Content"]
                            .iter()
                            .find_map(|k| e[*k].as_str())
                    })
                    .collect();
                if !joined.is_empty() {
                    return joined.join("\n\n");
                }
            }
            shell::without_kit(&tool.subject())
        }
        _ => shell::without_kit(&tool.subject()),
    }
}

fn edit_pairs(args: &serde_json::Value) -> Vec<(&str, &str)> {
    let pair = |v: &serde_json::Value| -> Option<(&str, &str)> {
        let old = ["Target", "old_string", "old_str"]
            .iter()
            .find_map(|k| v[*k].as_str());
        let new = ["Replacement", "new_string", "new_str"]
            .iter()
            .find_map(|k| v[*k].as_str());
        match (old, new) {
            (Some(o), Some(n)) => Some((o, n)),
            _ => None,
        }
    };
    if let Some(edits) = args["edits"]
        .as_array()
        .or_else(|| args["Edits"].as_array())
    {
        let found: Vec<(&str, &str)> = edits.iter().filter_map(pair).collect();
        if !found.is_empty() {
            return found;
        }
    }
    pair(args).into_iter().collect()
}

fn hunk_for(file_lines: Option<&[&str]>, old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let loc = file_lines.and_then(|all| {
        if new_lines.is_empty() {
            return None;
        }
        all.windows(new_lines.len())
            .position(|w| w == new_lines.as_slice())
    });
    match (file_lines, loc) {
        (Some(all), Some(pos)) => {
            let ctx_before = pos.saturating_sub(3);
            let ctx_after = (pos + new_lines.len() + 3).min(all.len());
            let before = &all[ctx_before..pos];
            let after = &all[pos + new_lines.len()..ctx_after];
            let start = ctx_before + 1;
            let old_count = before.len() + old_lines.len() + after.len();
            let new_count = before.len() + new_lines.len() + after.len();
            let mut out = format!("@@ -{start},{old_count} +{start},{new_count} @@\n");
            for l in before {
                out.push(' ');
                out.push_str(l);
                out.push('\n');
            }
            for l in &old_lines {
                out.push('-');
                out.push_str(l);
                out.push('\n');
            }
            for l in &new_lines {
                out.push('+');
                out.push_str(l);
                out.push('\n');
            }
            for l in after {
                out.push(' ');
                out.push_str(l);
                out.push('\n');
            }
            out
        }
        _ => {
            let mut out = format!("@@ -1,{} +1,{} @@\n", old_lines.len(), new_lines.len());
            for l in &old_lines {
                out.push('-');
                out.push_str(l);
                out.push('\n');
            }
            for l in &new_lines {
                out.push('+');
                out.push_str(l);
                out.push('\n');
            }
            out
        }
    }
}

pub fn edit_patch(path: &Path, tool: &Tool) -> Option<String> {
    let name = base(&path.to_string_lossy());
    let name = if name.is_empty() {
        path.display().to_string()
    } else {
        name
    };
    if let Some(patch) = tool.args["patch"].as_str()
        && patch.contains("@@ -")
    {
        if patch.contains("--- ") && patch.contains("+++ ") {
            return Some(patch.to_string());
        }
        return Some(format!("--- a/{name}\n+++ b/{name}\n{patch}\n"));
    }
    let out = tool.output.trim();
    if out.starts_with("@@ -") {
        return Some(format!("--- a/{name}\n+++ b/{name}\n{out}\n"));
    }
    let pairs = edit_pairs(&tool.args);
    if !pairs.is_empty() {
        let content = (!remote::far(path) && path.metadata().ok().is_some_and(|m| m.len() <= LONGEST))
            .then(|| std::fs::read_to_string(path).ok())
            .flatten();
        let file_lines: Option<Vec<&str>> = content.as_deref().map(|s| s.lines().collect());
        let mut patch = format!("--- a/{name}\n+++ b/{name}\n");
        for (old, new) in pairs {
            patch.push_str(&hunk_for(file_lines.as_deref(), old, new));
        }
        return Some(patch);
    }
    None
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
        steps(conv).next().map(|tool| (conv.key, tool))
    }

    fn written_now(&self) -> Option<(usize, &Tool, Code)> {
        let conv = self.known(self.watch.code?)?;
        steps(conv).find_map(|tool| Some((conv.key, tool, tool.code()?)))
    }

    pub fn settle_code(&mut self, key: usize, window: &Window) {
        let shown = |this: &Self, key: usize| {
            this.side_of(key).is_some()
                && this.known(key).is_some_and(|c| c.follow == Follow::Shown)
        };
        let ours = self.pane == Some("live") && self.watch.code.is_some();
        if ours && self.watch.code.is_some_and(|key| shown(self, key)) {
            return;
        }
        if ours {
            self.pane = None;
            self.watch.code = None;
        }
        let full = f32::from(window.viewport_size().width) / scale();
        let side = if self.sidebar { self.sidebar_width } else { 0. };
        let room = full - side - self.pane_width;
        let fits = full >= TIGHT && room >= LEAST * self.grid.across() as f32;
        if self.pane.is_none() && self.prefs.follows() && fits && shown(self, key) {
            self.pane = Some("live");
            self.watch = Watch {
                code: Some(key),
                ..Watch::default()
            };
        }
    }

    pub fn unfollow(&mut self, shut: bool) {
        self.watch.code = None;
        if !shut {
            return;
        }
        let keys: Vec<usize> = self.grid.slots().map(|slot| self.talks[slot].key).collect();
        for conv in self.convs.iter_mut().filter(|c| keys.contains(&c.key)) {
            conv.follow = Follow::Shut;
        }
    }

    pub fn watch(
        &mut self,
        step: Option<(usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.watch = Watch {
            step,
            ..Watch::default()
        };
        if self.pane != Some("live") || self.home || self.settings.is_some() {
            self.act(Act::Pane("live"), window, cx);
        }
        cx.notify();
    }

    fn streaming_now(&self) -> Option<(&'static str, &str)> {
        if self.watch.step.is_some() {
            return None;
        }
        let conv = self.conv();
        let turn = conv.turns.last().filter(|t| t.running)?;
        if turn.items.iter().any(|i| matches!(&i.kind, Kind::Tool(t) if !t.done)) {
            return None;
        }
        turn.items.iter().rev().find_map(|item| match &item.kind {
            Kind::Text(text) if !text.trim().is_empty() => Some(("Responding", text.as_str())),
            Kind::Thinking(text) if !text.trim().is_empty() => Some(("Thinking", text.as_str())),
            Kind::Tool(_) => None,
            _ => None,
        })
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
        let edited = matches!(tool.verb(), Some(Verb::Edit | Verb::Write));
        let created = tool.verb() == Some(Verb::Write);
        match files.as_slice() {
            [path] if !tool.failed && edited => {
                let patch = edit_patch(path, tool);
                let line = landing(path, &written(tool));
                self.open_edit_file(path.clone(), patch, line, created, window, cx)
            }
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
        if let Some((label, _)) = self.streaming_now() {
            return headed(true, label.into(), String::new(), ink);
        }
        if self.watch.code.is_some() {
            let Some((_, tool, code)) = self.written_now() else {
                return div();
            };
            let ended = tool.done || tool.shell() && !tool.draft;
            let said = match ended {
                false => code.verb.now(),
                true if tool.fault().is_some() => code.verb.plain(),
                true => code.verb.past(),
            };
            return headed(!ended, said.into(), code.name, ink);
        }
        let Some((_, tool)) = self.watched() else {
            return div();
        };
        let (said, what) = match tool.lines(0).into_iter().next() {
            Some((_, said, what)) if !tool.draft => (said, what),
            _ => tool.doing(),
        };
        headed(!tool.done, said, what, ink).when(self.watch.step.is_some(), |s| {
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
        if let Some((_, text)) = self.streaming_now() {
            let scroll = &self.watch.scroll;
            if scroll.offset().y <= -scroll.max_offset().y + px(24.) {
                scroll.scroll_to_bottom();
            }
            return v_flex()
                .id("live")
                .track_scroll(scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(20.))
                .pb(px(20.))
                .child(div().flex_none().child(view::verbatim(
                    ("live-stream", 0usize),
                    "",
                    text,
                    cx,
                )))
                .into_any_element();
        }
        let code = self.written_now();
        let found = match &code {
            Some((key, tool, _)) => Some((*key, *tool)),
            None => self.watched(),
        };
        let code = code.map(|(_, _, code)| code);
        let Some((key, tool)) = found else {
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
        let files = if tool.draft {
            Vec::new()
        } else {
            self.touched(key, tool)
        };
        let diff_patch = (tool.done && tool.verb() == Some(Verb::Edit))
            .then(|| files.first().and_then(|p| edit_patch(p, tool)))
            .flatten();
        let text = match (&diff_patch, &code) {
            (Some(patch), _) => patch.clone(),
            (None, Some(code)) => code.text.clone(),
            (None, None) => written(tool),
        };
        let language = match files.first() {
            _ if diff_patch.is_some() => "diff",
            _ if code.is_some() => code.as_ref().map_or("", |c| c.language),
            _ if tool.shell() => "bash",
            Some(path) => shell::language(&base(&path.to_string_lossy())),
            None => "",
        };
        let output = match (tool.done, tool.draft) {
            _ if code.is_some() => String::new(),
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

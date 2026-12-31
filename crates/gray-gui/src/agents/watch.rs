use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::{Diff, DiffFile, DiffHunkSeparator, DiffState};
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Conv, Gray, TIGHT, home};
use crate::art::icons::GIcon;
use crate::chat::model::{Kind, Tool, base, compared};
use crate::chat::shell::{self, Verb};
use crate::look::theme::{Ink, px, scale};
use crate::panes::browser;
use crate::system::remote;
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
    diff: Option<(String, Entity<DiffState>)>,
    git_diff: Option<(String, Option<String>)>,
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
    fn pair(v: &serde_json::Value) -> Option<(&str, &str)> {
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
    }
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

fn patch_key(id: &str, patch: &str) -> String {
    let mut h = DefaultHasher::new();
    patch.hash(&mut h);
    format!("{id}:{}:{:x}", patch.len(), h.finish())
}

fn hunk_for(file_lines: Option<&[&str]>, old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut rows = Vec::new();
    compared(&old_lines, &new_lines, &mut rows);
    let loc = file_lines.and_then(|all| {
        if !new_lines.is_empty()
            && let Some(pos) = all
                .windows(new_lines.len())
                .position(|w| w == new_lines.as_slice())
        {
            return Some((pos, new_lines.len()));
        }
        if !old_lines.is_empty()
            && let Some(pos) = all
                .windows(old_lines.len())
                .position(|w| w == old_lines.as_slice())
        {
            return Some((pos, old_lines.len()));
        }
        None
    });
    let (mut all_rows, base_start) = match (file_lines, loc) {
        (Some(all), Some((pos, span))) => {
            let ctx_before = pos.saturating_sub(3);
            let ctx_after = (pos + span + 3).min(all.len());
            let mut merged =
                Vec::with_capacity((pos - ctx_before) + rows.len() + (ctx_after - (pos + span)));
            for l in &all[ctx_before..pos] {
                merged.push((' ', *l));
            }
            merged.extend(rows);
            for l in &all[pos + span..ctx_after] {
                merged.push((' ', *l));
            }
            (merged, ctx_before + 1)
        }
        _ => (rows, 1),
    };
    let changed: Vec<usize> = (0..all_rows.len())
        .filter(|n| all_rows[*n].0 != ' ')
        .collect();
    if changed.is_empty() {
        all_rows.clear();
        all_rows.extend(old_lines.iter().map(|l| ('-', *l)));
        all_rows.extend(new_lines.iter().map(|l| ('+', *l)));
        let mut out = format!(
            "@@ -{base_start},{} +{base_start},{} @@\n",
            old_lines.len(),
            new_lines.len()
        );
        for (m, l) in all_rows {
            out.push(m);
            out.push_str(l);
            out.push('\n');
        }
        return out;
    }
    let mut out = String::new();
    let (mut from, mut to, mut done) = (base_start, base_start, 0usize);
    for group in changed.chunk_by(|a, b| b - a <= 7) {
        let start = group[0].saturating_sub(3).max(done);
        let end = (group[group.len() - 1] + 4).min(all_rows.len());
        for (m, _) in &all_rows[done..start] {
            if *m != '+' {
                from += 1;
            }
            if *m != '-' {
                to += 1;
            }
        }
        let part = &all_rows[start..end];
        let olds = part.iter().filter(|(m, _)| *m != '+').count();
        let news = part.iter().filter(|(m, _)| *m != '-').count();
        out.push_str(&format!("@@ -{from},{olds} +{to},{news} @@\n"));
        for (m, l) in part {
            out.push(*m);
            out.push_str(l);
            out.push('\n');
        }
        from += olds;
        to += news;
        done = end;
    }
    out
}

pub fn inline_patch(tool: &Tool) -> Option<String> {
    if let Some(patch) = tool.args["patch"].as_str()
        && patch.contains("@@ -")
    {
        return Some(patch.to_string());
    }
    let out = tool.output.trim();
    if out.starts_with("@@ -") {
        return Some(out.to_string());
    }
    let pairs = edit_pairs(&tool.args);
    if !pairs.is_empty() {
        let mut patch = String::new();
        for (old, new) in pairs {
            patch.push_str(&hunk_for(None, old, new));
        }
        return Some(patch);
    }
    None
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
        let content = (!remote::far(path)
            && path.metadata().ok().is_some_and(|m| m.len() <= LONGEST))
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

fn git_diff_files(files: &[PathBuf]) -> Option<String> {
    let first = files.first()?;
    if remote::far(first) {
        return None;
    }
    let dir = first.parent().filter(|p| !p.as_os_str().is_empty())?;
    let mut cmd = crate::command("git");
    cmd.arg("-C").arg(dir).args(["diff", "-U3", "--"]);
    for f in files {
        cmd.arg(f);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (!text.trim().is_empty()).then_some(text)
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
        if let Some(turn) = conv.turns.last()
            && let Some(busy) = turn.busy().last()
        {
            return Some((conv.key, busy));
        }
        steps(conv).next().map(|tool| (conv.key, tool))
    }

    pub fn settle_code(&mut self, key: usize, window: &Window) {
        let shown = |this: &Self, key: usize| {
            this.side_of(key).is_some()
                && this.known(key).is_some_and(|c| c.follow == Follow::Shown)
        };
        let ours = self.pane_view.pane == Some("live") && self.watch.code.is_some();
        if ours && self.watch.code.is_some_and(|key| shown(self, key)) {
            return;
        }
        if ours {
            self.pane_view.pane = None;
            self.watch.code = None;
        }
        let full = f32::from(window.viewport_size().width) / scale();
        let side = if self.sidebar_view.sidebar {
            self.sidebar_view.sidebar_width
        } else {
            0.
        };
        let room = full - side - self.pane_view.pane_width;
        let fits = full >= TIGHT && room >= LEAST * self.grid.across() as f32;
        if self.pane_view.pane.is_none() && self.prefs.follows() && fits && shown(self, key) {
            self.pane_view.pane = Some("live");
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
        if self.pane_view.pane != Some("live") || self.home || self.settings.is_some() {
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
        if turn
            .items
            .iter()
            .any(|i| matches!(&i.kind, Kind::Tool(t) if !t.done))
        {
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

    fn ensure_live_diff(
        &mut self,
        id: &str,
        patch: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DiffState>> {
        let key = patch_key(id, patch);
        if let Some((cached, state)) = &self.watch.diff
            && *cached == key
        {
            return Some(state.clone());
        }
        let files = DiffFile::parse(patch).ok()?;
        if files.is_empty() {
            return None;
        }
        let state = cx.new(|cx| DiffState::new(files, cx));
        self.watch.diff = Some((key, state.clone()));
        Some(state)
    }

    pub fn live_pane(&mut self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        if let Some((label, text)) = self.streaming_now() {
            let reading = label == "Responding";
            let text = text.to_string();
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
                .pt(px(16.))
                .pb(px(20.))
                .child(div().flex_none().child(match reading {
                    true => view::markdown("live-reply", &text, cx).into_any_element(),
                    false => {
                        view::verbatim(("live-stream", 0usize), "", &text, cx).into_any_element()
                    }
                }))
                .into_any_element();
        }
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
        let tool_id = tool.id.clone();
        let tool_done = tool.done;
        let tool_draft = tool.draft;
        let tool_shell = tool.shell();
        let tool_failed = tool.failed;
        let tool_verb = tool.verb();
        let tool_said = tool.said().to_string();
        let tool_tail = tool.tail.join("\n");
        let tool_written = written(tool);
        let code = tool.code();
        let files = if tool_draft {
            Vec::new()
        } else {
            self.touched(key, tool)
        };
        let mut diff_patch = match files.first() {
            Some(p) => edit_patch(p, tool),
            None => inline_patch(tool).map(|body| {
                let name = code
                    .as_ref()
                    .map(|c| c.name.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("file");
                if body.contains("--- ") && body.contains("+++ ") {
                    body
                } else {
                    format!("--- a/{name}\n+++ b/{name}\n{body}\n")
                }
            }),
        };
        let git_key = format!("{key}:{tool_id}");
        if diff_patch.is_none()
            && tool_done
            && matches!(tool_verb, Some(Verb::Edit | Verb::Write))
            && !files.is_empty()
            && !remote::far(&files[0])
        {
            match &self.watch.git_diff {
                Some((cached, found)) if *cached == git_key => {
                    diff_patch = found.clone();
                }
                _ => {
                    self.watch.git_diff = Some((git_key.clone(), None));
                    let targets = files.clone();
                    let task = cx
                        .background_executor()
                        .spawn(async move { git_diff_files(&targets) });
                    cx.spawn(async move |this, cx| {
                        let found = task.await;
                        let _ = this.update(cx, |this, cx| {
                            if this
                                .watch
                                .git_diff
                                .as_ref()
                                .is_some_and(|(k, _)| *k == git_key)
                            {
                                this.watch.git_diff = Some((git_key, found));
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
        }
        let text = match (&diff_patch, &code) {
            (Some(patch), _) => patch.clone(),
            (None, Some(code)) => code.text.clone(),
            (None, None) => tool_written,
        };
        let language = match files.first() {
            _ if diff_patch.is_some() => "diff",
            _ if code.is_some() => code.as_ref().map_or("", |c| c.language),
            _ if tool_shell => "bash",
            Some(path) => shell::language(&base(&path.to_string_lossy())),
            None => "",
        };
        let suppress_output =
            diff_patch.is_some() && !tool_failed && (!tool_shell || tool_said.starts_with("@@ -"));
        let output = match (tool_done, tool_draft) {
            _ if suppress_output => String::new(),
            (_, true) => String::new(),
            (true, _) => tool_said,
            (false, false) => tool_tail,
        };
        let cwd = self.known(key).map(|c| c.cwd.clone()).unwrap_or_default();
        let diff_state = diff_patch
            .as_deref()
            .and_then(|patch| self.ensure_live_diff(&tool_id, patch, cx));
        let chips: Vec<Button> = files
            .into_iter()
            .enumerate()
            .map(|(n, path)| {
                let label = path
                    .strip_prefix(&cwd)
                    .ok()
                    .map(|p| p.display().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| path.display().to_string());
                let told = path.display().to_string();
                let text = text.clone();
                Button::new(("live-file", n))
                    .ghost()
                    .xsmall()
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .min_w_0()
                            .child(Icon::new(GIcon::File).size(px(13.)).text_color(ink.mute))
                            .child(
                                div()
                                    .truncate()
                                    .font_family(ink.mono.clone())
                                    .text_size(ink.size(12.))
                                    .text_color(ink.mute)
                                    .child(label),
                            ),
                    )
                    .tooltip(format!("Open {told}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let act = match landing(&path, &text) {
                            Some(line) => Act::Line(path.clone(), line),
                            None => Act::File(path.clone()),
                        };
                        this.act(act, window, cx)
                    }))
            })
            .collect();
        if let Some(state) = diff_state {
            return v_flex()
                .flex_1()
                .min_h_0()
                .when(!chips.is_empty(), |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .px(px(14.))
                            .py(px(4.))
                            .gap(px(4.))
                            .border_b_1()
                            .border_color(ink.line)
                            .children(chips),
                    )
                })
                .child(
                    Diff::new(&state)
                        .header_visible(false)
                        .hunk_separator(DiffHunkSeparator::LineInfo)
                        .line_number(self.pane_view.pane_width >= crate::code::changes::NUMBERED)
                        .soft_wrap(true)
                        .border_0()
                        .bg(transparent_black())
                        .flex_1()
                        .min_h_0(),
                )
                .when(!output.trim().is_empty(), |s| {
                    s.child(
                        div()
                            .id("live-diff-output")
                            .flex_none()
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .px(px(20.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(ink.line)
                            .text_color(if tool_failed { ink.del } else { ink.mute })
                            .child(view::verbatim(("live-output", 0usize), "", &output, cx)),
                    )
                })
                .into_any_element();
        }
        let scroll = &self.watch.scroll;
        if !tool_done && scroll.offset().y <= -scroll.max_offset().y + px(24.) {
            scroll.scroll_to_bottom();
        }
        v_flex()
            .id("live")
            .track_scroll(scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .py(px(12.))
            .gap(ink.gap(12.))
            .when(!chips.is_empty(), |s| {
                s.child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .mx(px(-6.))
                        .gap(px(4.))
                        .children(chips),
                )
            })
            .when(!text.trim().is_empty(), |s| {
                s.child(div().flex_none().child(view::verbatim(
                    ("live-text", 0usize),
                    language,
                    &text,
                    cx,
                )))
            })
            .when(!output.trim().is_empty(), |s| {
                s.child(
                    div()
                        .flex_none()
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(ink.line)
                        .text_color(if tool_failed { ink.del } else { ink.mute })
                        .child(view::verbatim(("live-output", 0usize), "", &output, cx)),
                )
            })
            .into_any_element()
    }
}

pub fn opens(tool: &Tool) -> bool {
    tool.verb() != Some(Verb::Wait) && !tool.id.is_empty()
}

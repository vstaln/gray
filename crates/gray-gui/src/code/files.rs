use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use gpui_kit::component::WindowExt;
use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::look::theme::{px, scale};
use serde_json::json;

use crate::app::{Act, Gray, folder_name, home, reading_dir};
use crate::art::icons::GIcon;
use crate::chat::flash;
use crate::config::prefs::gray_home;
use crate::look::theme::ink;
use crate::system::remote;
use crate::view::choice;

const LIMIT: u64 = 2_000_000;
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"];

pub struct Node {
    path: PathBuf,
    name: String,
    depth: usize,
    folder: bool,
}

pub type BranchList = Vec<(String, Option<PathBuf>)>;

pub struct FilesView {
    pub files: Option<(PathBuf, Vec<String>)>,
    pub branches: Option<(PathBuf, BranchList)>,
    pub tree: Vec<Node>,
    pub tree_of: PathBuf,
    pub unfolded: BTreeSet<PathBuf>,
    pub tree_shut: bool,
    pub viewed: Option<(PathBuf, Shown)>,
    pub goto: Option<usize>,
    pub changes: Option<Entity<DiffState>>,
    pub stats: (usize, usize),
    pub review: crate::code::changes::Review,
}

pub enum Shown {
    Text(String, Entity<DiffState>),
    Diff(Entity<DiffState>),
    Picture,
    Nothing(&'static str),
}

fn first_diff_line(patch: &str) -> Option<usize> {
    let mut cur: Option<usize> = None;
    for line in patch.lines() {
        if let Some(rest) = line.strip_prefix("@@ ") {
            let plus = rest.split('+').nth(1)?;
            let num = plus.split([',', ' ']).next()?.parse::<usize>().ok()?;
            cur = Some(num);
            continue;
        }
        if let Some(n) = cur {
            if line.starts_with('+') && !line.starts_with("+++") {
                return Some(n);
            }
            if line.starts_with('-') && !line.starts_with("---") {
                return Some(n.max(1));
            }
            if line.starts_with(' ') {
                cur = Some(n + 1);
            }
        }
    }
    None
}

fn git_file_diff(path: &Path, created: bool) -> Option<String> {
    if remote::far(path) {
        return None;
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty())?;
    let out = crate::command("git")
        .arg("-C")
        .arg(dir)
        .args(["diff", "-U5", "--"])
        .arg(path)
        .output()
        .ok();
    if let Some(out) = out
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    if created && let Ok(raw) = read(path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let lines: Vec<&str> = raw.lines().collect();
        let mut patch = format!(
            "--- /dev/null\n+++ b/{name}\n@@ -0,0 +1,{} @@\n",
            lines.len()
        );
        for line in lines {
            patch.push('+');
            patch.push_str(line);
            patch.push('\n');
        }
        return Some(patch);
    }
    None
}

fn ignored(dir: &Path, names: &[String]) -> HashSet<String> {
    let child = crate::command("git")
        .arg("-C")
        .arg(dir)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return HashSet::new();
    };
    let list = names.join("\0");
    let feed = child
        .stdin
        .take()
        .map(|mut pipe| std::thread::spawn(move || pipe.write_all(list.as_bytes())));
    let out = child.wait_with_output();
    if let Some(feed) = feed {
        let _ = feed.join();
    }
    out.map(|o| {
        String::from_utf8_lossy(&o.stdout)
            .split('\0')
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

type Asked = BTreeMap<PathBuf, Vec<(String, usize)>>;

fn walk(cwd: &Path, open: &BTreeSet<PathBuf>) -> Vec<Node> {
    let (mut all, mut asked) = (Vec::new(), Asked::new());
    gather(cwd, cwd, open, 0, &mut all, &mut asked);
    let mut skip = HashSet::new();
    for (base, paths) in asked {
        let names: Vec<String> = paths.iter().map(|(name, _)| name.clone()).collect();
        let said = ignored(&base, &names);
        let hit = paths.into_iter().filter(|(name, _)| said.contains(name));
        skip.extend(hit.map(|(_, at)| at));
    }
    let mut under = None;
    let shown = all.into_iter().enumerate().filter(|(at, node)| {
        if under.is_some_and(|depth| node.depth > depth) {
            return false;
        }
        under = skip.contains(at).then_some(node.depth);
        under.is_none()
    });
    shown.map(|(_, node)| node).collect()
}

fn gather(
    dir: &Path,
    base: &Path,
    open: &BTreeSet<PathBuf>,
    depth: usize,
    all: &mut Vec<Node>,
    asked: &mut Asked,
) {
    let mut found: Vec<Node> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| Node {
            path: entry.path(),
            name: entry.file_name().to_string_lossy().into_owned(),
            depth,
            folder: entry.path().is_dir(),
        })
        .filter(|node| !node.name.starts_with('.'))
        .collect();
    found.sort_by_key(|node| (!node.folder, node.name.to_lowercase()));
    for node in found {
        if let Ok(under) = node.path.strip_prefix(base) {
            let name = format!("./{}", under.display());
            asked
                .entry(base.to_path_buf())
                .or_default()
                .push((name, all.len()));
        }
        let inside = (node.folder && open.contains(&node.path)).then(|| node.path.clone());
        all.push(node);
        if let Some(path) = inside {
            let apart = path.is_symlink() || path.join(".git").exists();
            let base: &Path = if apart { &path } else { base };
            gather(&path, base, open, depth + 1, all, asked);
        }
    }
}

fn read(path: &Path) -> Result<String, Shown> {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if PICTURES.contains(&kind.to_lowercase().as_str()) {
        return Err(Shown::Picture);
    }
    if !path.is_file() {
        return Err(Shown::Nothing("This file is gone"));
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Err(Shown::Nothing("This file cannot be read"));
    };
    let mut bytes = Vec::new();
    if file.take(LIMIT + 1).read_to_end(&mut bytes).is_err() {
        return Err(Shown::Nothing("This file cannot be read"));
    }
    if bytes.len() as u64 > LIMIT {
        return Err(Shown::Nothing("This file is too large to show here"));
    }
    match String::from_utf8(bytes) {
        Ok(text) if text.trim().is_empty() => Err(Shown::Nothing("This file is empty")),
        Ok(text) if !text.contains('\0') => Ok(text),
        _ => Err(Shown::Nothing("This file is not text")),
    }
}

fn said(words: String) -> Node {
    Node {
        path: PathBuf::new(),
        name: words,
        depth: 0,
        folder: false,
    }
}

fn far_walk(cwd: &Path, open: &BTreeSet<PathBuf>) -> Vec<Node> {
    let open: Vec<&Path> = open
        .iter()
        .filter_map(|p| p.strip_prefix(cwd).ok())
        .collect();
    let answer = match remote::look(cwd, "files", json!({"open": open})) {
        Some(Ok(answer)) => answer,
        Some(Err(problem)) => return vec![said(problem.text.trim_end_matches('.').into())],
        None => return Vec::new(),
    };
    let nodes = answer["files"].as_array().into_iter().flatten();
    let found: Vec<Node> = nodes
        .filter_map(|node| {
            Some(Node {
                path: cwd.join(node["path"].as_str()?),
                name: node["name"].as_str()?.to_string(),
                depth: node["depth"].as_u64()? as usize,
                folder: node["folder"] == true,
            })
        })
        .collect();
    match found.is_empty() {
        true => vec![said("No files here".into())],
        false => found,
    }
}

fn far_read(cwd: &Path, path: &Path) -> Result<String, Shown> {
    let gone = Shown::Nothing("This file is gone");
    let Some((_, inner)) = remote::split(path) else {
        return Err(gone);
    };
    let said = match remote::look(cwd, "read", json!({"path": inner})) {
        Some(Ok(said)) => said,
        _ => return Err(Shown::Nothing("The machine did not answer")),
    };
    if let Some(data) = said["picture"].as_str() {
        return Err(match remote::keep_picture(path, data) {
            Some(()) => Shown::Picture,
            None => Shown::Nothing("This picture cannot be shown"),
        });
    }
    if let Some(text) = said["text"].as_str() {
        return Ok(text.to_string());
    }
    Err(match said["nothing"].as_str() {
        Some("This file is empty") => Shown::Nothing("This file is empty"),
        Some("This file is not text") => Shown::Nothing("This file is not text"),
        Some("This file is too large to show here") => {
            Shown::Nothing("This file is too large to show here")
        }
        Some("This file cannot be read") => Shown::Nothing("This file cannot be read"),
        _ => gone,
    })
}

impl Gray {
    pub fn load_tree(&mut self, cx: &mut Context<Self>) {
        let cwd = self.conv_at(0).cwd.clone();
        if self.files_view.tree_of != cwd {
            self.files_view.tree.clear();
        }
        self.files_view.tree_of = cwd.clone();
        let open = self.files_view.unfolded.clone();
        let viewed = self
            .files_view
            .viewed
            .as_ref()
            .filter(|(_, shown)| !matches!(shown, Shown::Diff(_)))
            .map(|(path, _)| path.clone());
        let task = cx.background_executor().spawn(async move {
            let (out, shown) = match remote::far(&cwd) {
                true => {
                    let out = far_walk(&cwd, &open);
                    (out, viewed.map(|path| (far_read(&cwd, &path), path)))
                }
                false => {
                    let mut out = walk(&cwd, &open);
                    if out.is_empty() {
                        out.push(said(match std::fs::read_dir(&cwd) {
                            Ok(_) => "No files here".into(),
                            Err(_) if !cwd.exists() => "This folder is gone".into(),
                            Err(_) => "This folder cannot be read".into(),
                        }));
                    }
                    (out, viewed.map(|path| (read(&path), path)))
                }
            };
            (cwd, open, out, shown)
        });
        cx.spawn(async move |this, cx| {
            let (cwd, open, tree, viewed) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.files_view.tree_of == cwd && this.files_view.unfolded == open {
                    this.files_view.tree = tree;
                }
                if let Some((shown, path)) = viewed
                    && this
                        .files_view
                        .viewed
                        .as_ref()
                        .is_some_and(|(p, _)| *p == path)
                {
                    this.lay_out(path, shown, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn lay_out(&mut self, path: PathBuf, read: Result<String, Shown>, cx: &mut Context<Self>) {
        let text = match read {
            Ok(text) => text,
            Err(shown) => {
                match shown {
                    Shown::Picture => self.put_up(&path, cx),
                    _ => self.easel = None,
                }
                self.files_view.viewed = Some((path, shown));
                return;
            }
        };
        let name = path.display().to_string();
        let same = |shown: &Shown| matches!(shown, Shown::Text(old, _) if *old == text);
        if !self
            .files_view
            .viewed
            .as_ref()
            .is_some_and(|(_, shown)| same(shown))
        {
            let end = if text.ends_with('\n') { "" } else { "\n" };
            let file = DiffFile::unchanged(name.clone(), &format!("{text}{end}"));
            let state = cx.new(|cx| DiffState::new([file], cx));
            self.files_view.viewed = Some((path, Shown::Text(text, state)));
        }
        if let Some(line) = self.files_view.goto.take()
            && let Some((_, Shown::Text(_, state))) = &self.files_view.viewed
        {
            state.update(cx, |state, cx| {
                let new = DiffSide::Modified;
                let above = line.saturating_sub(6).max(1);
                state.scroll_to_line(DiffLinePosition::new(name.clone(), new, above), cx);
                state.set_selected_lines(Some(DiffLineRange::new(name, new, line, line)), cx);
            });
        }
    }

    pub fn unfold(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.files_view.unfolded.remove(&path) {
            self.files_view.unfolded.insert(path);
        }
        self.load_tree(cx);
    }

    pub fn view_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.files_view.goto = None;
        self.files_view.viewed = Some((path, Shown::Nothing("")));
        self.load_tree(cx);
    }

    fn show_diff(
        &mut self,
        path: PathBuf,
        patch: &str,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(files) = DiffFile::parse(patch) else {
            return false;
        };
        let Some(first_file) = files.first() else {
            return false;
        };
        let name = first_file.path().to_string();
        let jump = first_diff_line(patch).or(line);
        let state = cx.new(|cx| DiffState::new(files, cx));
        if let Some(at) = jump {
            state.update(cx, |state, cx| {
                let above = at.saturating_sub(4).max(1);
                state.scroll_to_line(
                    DiffLinePosition::new(name.clone(), DiffSide::Modified, above),
                    cx,
                );
            });
        }
        self.files_view.viewed = Some((path, Shown::Diff(state)));
        self.files_view.goto = None;
        true
    }

    pub fn open_edit_file(
        &mut self,
        path: PathBuf,
        patch: Option<String>,
        line: Option<usize>,
        created: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unfollow(false);
        self.pane_view.pane = Some("file");
        self.home = false;
        self.settings = None;
        if let Some(patch) = patch
            && self.show_diff(path.clone(), &patch, line, cx)
        {
            self.load_tree(cx);
            cx.notify();
            return;
        }
        let target = path.clone();
        self.files_view.viewed = Some((path.clone(), Shown::Nothing("")));
        self.files_view.goto = line;
        let task = cx
            .background_executor()
            .spawn(async move { git_file_diff(&target, created) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                let still = this
                    .files_view
                    .viewed
                    .as_ref()
                    .is_some_and(|(p, _)| *p == path);
                if !still {
                    return;
                }
                if let Some(diff) = found
                    && this.show_diff(path.clone(), &diff, line, cx)
                {
                    cx.notify();
                    return;
                }
                this.load_tree(cx);
                cx.notify();
            });
        })
        .detach();
        let _ = window;
        cx.notify();
    }

    pub fn open_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = reading_dir(&self.conv().cwd);
        if remote::far(&dir) {
            let said = Notification::new().message(remote::NOT_YET);
            return window.push_notification(said, cx);
        }
        let own = dir
            .ancestors()
            .filter(|d| *d != gray_home())
            .flat_map(|d| ["AGENTS.md", "CLAUDE.md"].map(|name| d.join(name)));
        let found = own
            .chain([home().join(".claude").join("CLAUDE.md")])
            .find(|path| path.is_file());
        match found {
            Some(path) => self.act(Act::File(path), window, cx),
            None => {
                let said = "No AGENTS.md or CLAUDE.md applies to this folder.";
                window.push_notification(Notification::new().message(said), cx);
            }
        }
    }

    pub fn tree_view(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let open = !self.files_view.tree_shut;
        let chevron = |open: bool| {
            Icon::new(if open {
                GIcon::ChevronDown
            } else {
                GIcon::ChevronRight
            })
            .size(px(12.))
            .text_color(ink.mute)
        };
        if !self.prefs.flag(&["sidebar", "files"], false) {
            return div();
        }
        let head = h_flex()
            .id("files")
            .h(ink.row(30.))
            .px(px(18.))
            .gap(px(6.))
            .flex_none()
            .cursor_pointer()
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(|this, _, _, cx| {
                this.files_view.tree_shut = !this.files_view.tree_shut;
                cx.notify();
            }))
            .child(div().min_w_0().truncate().child(format!(
                "Files in {}",
                folder_name(&self.files_view.tree_of)
            )))
            .child(chevron(open));
        let out = v_flex()
            .flex_none()
            .w_full()
            .pt(ink.gap(10.))
            .child(crate::code::editor::menu(
                head,
                self.files_view.tree_of.clone(),
                cx,
            ));
        if !open || self.files_view.tree.is_empty() {
            return out;
        }
        if let [only] = self.files_view.tree.as_slice()
            && only.path.as_os_str().is_empty()
        {
            return out.child(
                div()
                    .px(px(18.))
                    .py(px(4.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(only.name.clone()),
            );
        }
        let row = f32::from(ink.row(28.)) / scale();
        let tall = (self.files_view.tree.len() as f32 * row).min(self.tall * 0.3);
        out.child(
            uniform_list(
                "tree",
                self.files_view.tree.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let ink = crate::look::theme::ink(cx);
                    range
                        .filter_map(|i| this.files_view.tree.get(i).map(|node| (i, node)))
                        .map(|(i, node)| {
                            let act = match node.folder {
                                true => Act::Unfold(node.path.clone()),
                                false => Act::File(node.path.clone()),
                            };
                            let on = !this.home
                                && this.pane_view.pane == Some("file")
                                && this
                                    .files_view
                                    .viewed
                                    .as_ref()
                                    .is_some_and(|(p, _)| *p == node.path);
                            let mark = match node.folder {
                                true if this.files_view.unfolded.contains(&node.path) => {
                                    Some(GIcon::ChevronDown)
                                }
                                true => Some(GIcon::ChevronRight),
                                false => None,
                            };
                            let (me, path) = (cx.weak_entity(), node.path.clone());
                            let (folder, far) = (node.folder, remote::far(&node.path));
                            div().w_full().px(px(8.)).child(
                                h_flex()
                                    .id(("node", i))
                                    .h(ink.row(28.))
                                    .pl(px(10. + 14. * node.depth as f32))
                                    .pr(px(10.))
                                    .gap(px(6.))
                                    .rounded(ink.round)
                                    .cursor_pointer()
                                    .when(on, |s| s.bg(ink.pick))
                                    .when(!on, |s| s.hover(|s| s.bg(ink.hover)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.act(act.clone(), window, cx)
                                    }))
                                    .child(div().size(px(12.)).flex_none().children(
                                        mark.map(|m| {
                                            Icon::new(m).size(px(12.)).text_color(ink.mute)
                                        }),
                                    ))
                                    .child(div().min_w_0().truncate().child(node.name.clone()))
                                    .context_menu(move |menu, _, _| {
                                        let text = path.display().to_string();
                                        let menu = menu
                                            .when(!folder, |m| {
                                                let add = Act::Add(path.clone());
                                                m.item(choice(&me, "Add to message", add))
                                            })
                                            .when(!far, |m| {
                                                let edit = Act::Edit(path.clone());
                                                let show = Act::Reveal(path.clone());
                                                let name = match folder {
                                                    true => "Open folder",
                                                    false => "Open in its app",
                                                };
                                                m.item(choice(&me, "Open in editor", edit))
                                                    .item(choice(&me, name, show))
                                            });
                                        menu.item(PopupMenuItem::new("Copy path").on_click(
                                            move |_, _, cx| flash::copy(text.clone(), cx),
                                        ))
                                    }),
                            )
                        })
                        .collect()
                }),
            )
            .h(px(tall)),
        )
    }
}

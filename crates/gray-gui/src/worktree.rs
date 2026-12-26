use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable, WindowExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Gray, Prompt};
use crate::flash;
use crate::git;
use crate::icons::GIcon;
use crate::remote;
use crate::slash::{self, Route};
use crate::theme::{ink, px};

#[derive(Clone)]
pub struct Record {
    pub root: PathBuf,
    pub project: PathBuf,
    pub branch: String,
}

fn file() -> PathBuf {
    crate::data_dir().join("worktrees.json")
}

fn records() -> MutexGuard<'static, Vec<Record>> {
    static RECORDS: OnceLock<Mutex<Vec<Record>>> = OnceLock::new();
    let records = RECORDS.get_or_init(|| {
        let saved = std::fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok());
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
        let records = saved.into_iter().flatten().map(|v| Record {
            root: text(&v, "root").into(),
            project: text(&v, "project").into(),
            branch: text(&v, "branch"),
        });
        Mutex::new(records.collect())
    });
    records.lock().unwrap_or_else(|e| e.into_inner())
}

fn remember(record: Record) -> Result<(), String> {
    let mut records = records();
    records.push(record);
    let rows: Vec<Value> = records
        .iter()
        .map(|r| json!({"root": r.root, "project": r.project, "branch": r.branch}))
        .collect();
    let beside = file().with_extension("tmp");
    std::fs::write(&beside, Value::from(rows).to_string())
        .and_then(|_| std::fs::rename(&beside, file()))
        .map_err(|e| e.to_string())
}

pub fn of(path: &Path) -> Option<Record> {
    records()
        .iter()
        .find(|r| path.starts_with(&r.root))
        .cloned()
}

pub fn project_of(path: &Path) -> PathBuf {
    match of(path) {
        Some(r) => match path.strip_prefix(&r.root) {
            Ok(under) if !under.as_os_str().is_empty() => r.project.join(under),
            _ => r.project,
        },
        None => path.to_path_buf(),
    }
}

pub fn label(path: &Path) -> Option<String> {
    let record = of(path)?;
    if !record.root.is_dir() {
        return Some(format!("Removed worktree {}", record.branch));
    }
    Some(git::branch(path).unwrap_or(record.branch))
}

fn titled(path: &Path) -> Option<String> {
    let said = label(path)?;
    match of(path) {
        Some(r) if r.root.is_dir() => Some(format!("Worktree {said}")),
        _ => Some(said),
    }
}

fn run(dir: &Path, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = said
        .lines()
        .filter(|l| !l.starts_with("Preparing worktree"))
        .map(|l| {
            l.strip_prefix("error: ")
                .or(l.strip_prefix("fatal: "))
                .unwrap_or(l)
        })
        .collect();
    Err(lines.join("\n").trim().to_string())
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for word in text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(5)
    {
        if out.len() + word.len() > 32 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&word.to_ascii_lowercase());
    }
    if out.is_empty() { "new".into() } else { out }
}

fn fresh_id() -> String {
    let half = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (SystemTime::now(), std::process::id(), salt).hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    };
    half(1) + &half(2)
}

fn create(cwd: &Path, text: &str) -> Result<PathBuf, String> {
    let project = git::top(cwd).ok_or("This folder is not in a Git repository.")?;
    let id = fresh_id();
    let branch = format!("chat/{}-{}", slug(text), &id[..6]);
    let around = crate::data_dir().join("worktrees");
    std::fs::create_dir_all(&around).map_err(|e| e.to_string())?;
    let root = around.canonicalize().map_err(|e| e.to_string())?.join(&id);
    let args = ["worktree", "add", "-b", &branch].map(std::ffi::OsStr::new);
    let mut args = args.to_vec();
    args.extend([root.as_os_str(), "HEAD".as_ref()]);
    let made = run(&project, &args).and_then(|_| {
        remember(Record {
            root: root.clone(),
            project: project.clone(),
            branch: branch.clone(),
        })
    });
    if let Err(why) = made {
        let undo = ["worktree", "remove", "--force"].map(std::ffi::OsStr::new);
        let mut undo = undo.to_vec();
        undo.push(root.as_os_str());
        let _ = run(&project, &undo);
        let _ = run(
            &project,
            &["branch", "-d", &branch].map(std::ffi::OsStr::new),
        );
        return Err(why);
    }
    let under = cwd.strip_prefix(&project).map(|under| root.join(under));
    let inside = under.ok().filter(|p| p.is_dir());
    Ok(inside.unwrap_or(root))
}

fn complain(said: String, window: &mut Window, cx: &mut App) {
    let note = Notification::new()
        .message(said)
        .with_type(NotificationType::Warning);
    window.push_notification(note, cx);
}

impl Gray {
    pub fn isolating(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let conv = self.conv();
        let (key, cwd) = (conv.key, conv.cwd.clone());
        let local = text.strip_prefix('/').is_some_and(|line| {
            matches!(slash::route(line, &self.commands), Some(Route::Window(_)))
        });
        if local {
            return false;
        }
        if let Some(record) = of(&cwd).filter(|r| !r.root.is_dir()) {
            let said = format!(
                "This chat's worktree was removed. Its branch {} is kept.",
                record.branch
            );
            complain(said, window, cx);
            return true;
        }
        if conv.creating {
            return true;
        }
        if !conv.isolate || !conv.blank() || remote::far(&cwd) || git::top(&cwd).is_none() {
            return false;
        }
        if let Some(conv) = self.by_key(key) {
            conv.creating = true;
        }
        let (from, asked) = (cwd.clone(), text.to_string());
        let task = cx
            .background_executor()
            .spawn(async move { create(&from, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let made = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_up(key, cwd, made, window, cx)
            });
        })
        .detach();
        cx.notify();
        true
    }

    pub(crate) fn isolated(
        &mut self,
        key: usize,
        from: PathBuf,
        made: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_of(key);
        let Some(conv) = self.by_key(key) else { return };
        conv.creating = false;
        let to = match made {
            Ok(to) => to,
            Err(why) => {
                complain(format!("Could not create a worktree: {why}"), window, cx);
                return cx.notify();
            }
        };
        if conv.cwd != from || !conv.blank() {
            return cx.notify();
        }
        let before = conv.slot();
        conv.release();
        conv.session = None;
        conv.isolate = false;
        conv.cwd = to;
        let after = conv.slot();
        let typed = match side {
            Some(side) => Some(self.typed_in(side, cx)),
            None => Some(self.draft(&before).to_string()),
        };
        self.drafts.remove(&before);
        if let Some(typed) = typed.clone() {
            self.redraft(after, typed, cx);
        }
        self.reread(key, cx);
        match side {
            Some(side) => {
                let was = std::mem::replace(&mut self.at, side);
                self.submit(window, cx);
                self.at = was;
                self.refresh_changes(cx);
                self.save_window();
            }
            None => {
                let Some(conv) = self.by_key(key) else { return };
                let files = std::mem::take(&mut conv.files);
                let after = conv.slot();
                self.drafts.remove(&after);
                let text = typed.unwrap_or_default().trim().to_string();
                self.ask_model(key, Prompt::new(text, files), window, cx);
            }
        }
        self.sync(cx);
    }

    pub fn remove_worktree(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.cwd.clone());
        let Some(record) = cwd.and_then(|c| of(&c)) else {
            return;
        };
        if self.busy_in(&record.root) || self.open_elsewhere(id) == Some(true) {
            let said = "A chat is working in this worktree. Remove it when it is done.";
            return complain(said.into(), window, cx);
        }
        let root = record.root.clone();
        let task = cx
            .background_executor()
            .spawn(async move { run(&root, &["status".as_ref(), "--porcelain".as_ref()]) });
        cx.spawn_in(window, async move |this, cx| {
            let changed = task.await.is_ok_and(|said| !said.trim().is_empty());
            let _ = this.update_in(cx, |this, window, cx| {
                if changed {
                    this.confirm_removal(record, window, cx);
                } else {
                    this.drop_worktree(record, false, window, cx);
                }
            });
        })
        .detach();
    }

    fn confirm_removal(&mut self, record: Record, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, record) = (me.clone(), record.clone());
            let detail = format!(
                "Its uncommitted changes will be lost. The branch {} is kept.",
                record.branch
            );
            alert
                .confirm()
                .title("Remove a worktree with uncommitted changes?")
                .description(detail)
                .ok_text("Remove worktree")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.drop_worktree(record.clone(), true, window, cx)
                    });
                    true
                })
        });
    }

    fn busy_in(&mut self, root: &Path) -> bool {
        self.convs
            .iter()
            .any(|c| c.cwd.starts_with(root) && (c.running || c.creating))
    }

    fn drop_worktree(
        &mut self,
        record: Record,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_in(&record.root) {
            let said = "A chat is working in this worktree. Remove it when it is done.";
            return complain(said.into(), window, cx);
        }
        for conv in self
            .convs
            .iter_mut()
            .filter(|c| c.cwd.starts_with(&record.root))
        {
            conv.release();
        }
        let task = cx.background_executor().spawn(async move {
            let mut args: Vec<&std::ffi::OsStr> = vec!["worktree".as_ref(), "remove".as_ref()];
            if force {
                args.push("--force".as_ref());
            }
            args.push(record.root.as_os_str());
            run(&record.project, &args)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match done {
                    Ok(_) => flash::show("Worktree removed", cx),
                    Err(why) => {
                        complain(format!("Could not remove the worktree: {why}"), window, cx)
                    }
                }
                this.refresh_changes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn worktree_line(&self, side: usize, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let empty = self.talks[side].rows.is_empty();
        let said = titled(&conv.cwd).filter(|_| !empty)?;
        Some(
            h_flex()
                .min_w_0()
                .px(px(14.))
                .gap(px(6.))
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .child(Icon::new(GIcon::Branch).size(px(13.)))
                .child(div().min_w_0().truncate().child(said)),
        )
    }

    pub fn worktree_choice(&self, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let chip = || {
            h_flex()
                .h(ink.row(30.))
                .px(px(10.))
                .gap(px(7.))
                .min_w_0()
                .rounded(ink.round)
                .bg(ink.page.opacity(0.6))
        };
        if let Some(said) = titled(&conv.cwd) {
            return Some(
                chip()
                    .child(Icon::new(GIcon::Branch).size(px(15.)))
                    .child(div().min_w_0().truncate().child(said))
                    .into_any_element(),
            );
        }
        let far = remote::far(&conv.cwd);
        let repo = match far {
            true => side == 0 && self.branch.is_some(),
            false => git::top(&conv.cwd).is_some(),
        };
        if !repo || !conv.blank() {
            return None;
        }
        if conv.creating {
            let Some(running) = &conv.setup else {
                return Some(chip().child("Creating worktree…").into_any_element());
            };
            let key = conv.key;
            let said = format!("Running setup: {}", running.command);
            let skip = div()
                .id(("skip-setup", side))
                .flex_none()
                .px(px(8.))
                .cursor_pointer()
                .rounded(ink.round)
                .hover(|s| s.bg(ink.hover))
                .text_color(ink.mute)
                .child("Skip")
                .on_click(cx.listener(move |this, _, _, cx| this.skip_setup(key, cx)));
            return Some(
                chip()
                    .child(Spinner::new().xsmall())
                    .child(div().min_w_0().truncate().child(said))
                    .child(skip)
                    .into_any_element(),
            );
        }
        let (key, on) = (conv.key, conv.isolate);
        if !on && side == 0 && self.branch.is_some() {
            return None;
        }
        let button = chip()
            .id(("new-worktree", side))
            .flex_none()
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover))
            .when(on, |s| {
                s.bg(ink.pick).child(Icon::new(GIcon::Check).size(px(15.)))
            })
            .when(!on, |s| s.child(Icon::new(GIcon::Plus).size(px(15.))))
            .child("New worktree")
            .on_click(cx.listener(move |this, _, window, cx| {
                if far {
                    return complain(remote::NOT_YET.into(), window, cx);
                }
                if let Some(conv) = this.by_key(key) {
                    conv.isolate = !conv.isolate;
                }
                cx.notify();
            }));
        Some(
            h_flex()
                .min_w_0()
                .gap(px(8.))
                .child(button)
                .when(on, |s| {
                    s.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child("Uncommitted changes are not copied"),
                    )
                })
                .into_any_element(),
        )
    }
}

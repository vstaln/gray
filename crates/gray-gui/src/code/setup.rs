use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::Gray;
use crate::chat::slash::readable;
use crate::code::git;
use crate::code::worktree;
use crate::config::prefs::Prefs;
use crate::system::remote;

pub const KEY: &str = "worktree_setup";
const LONGEST: usize = 2000;
const KEPT: usize = 4096;
const SAID: usize = 8;

pub struct Running {
    pub command: String,
    pid: u32,
    skipped: bool,
}

impl Running {
    pub fn kill(&self) {
        #[cfg(windows)]
        {
            let _ = crate::command("taskkill")
                .args(["/F", "/T", "/PID", &self.pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", self.pid)])
                .status();
        }
    }
}

struct Job {
    child: Child,
    said: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

fn command_for(prefs: &Prefs, project: &Path) -> Option<String> {
    let command = prefs.own.get(KEY)?.get(project.to_str()?)?.as_str()?.trim();
    (!command.is_empty()).then(|| command.to_string())
}

fn start(root: &Path, command: &str) -> std::io::Result<Job> {
    let (mut heard, into) = std::io::pipe()?;
    #[cfg(windows)]
    let mut shell = {
        let mut cmd = crate::command(std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd".into()));
        cmd.args(["/C", command]);
        cmd
    };
    #[cfg(not(windows))]
    let mut shell = {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", command]);
        cmd
    };
    shell
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(into.try_clone()?)
        .stderr(into);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    let child = shell.spawn()?;
    drop(shell);
    let said = Arc::new(Mutex::new(Vec::new()));
    let into = said.clone();
    let reader = std::thread::spawn(move || {
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = heard.read(&mut chunk) {
            let mut said = into.lock().unwrap_or_else(|e| e.into_inner());
            said.extend_from_slice(&chunk[..read]);
            let over = said.len().saturating_sub(KEPT);
            said.drain(..over);
        }
    });
    Ok(Job {
        child,
        said,
        reader,
    })
}

fn wait(mut job: Job) -> Result<(), String> {
    let status = job.child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(());
    }
    for _ in 0..50 {
        if job.reader.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let said = job.said.lock().unwrap_or_else(|e| e.into_inner());
    Err(format!("{status}\n{}", last_lines(&said)))
}

fn last_lines(said: &[u8]) -> String {
    let text = String::from_utf8_lossy(said);
    let lines: Vec<String> = text
        .lines()
        .map(|line| readable(line.trim_end().rsplit('\r').next().unwrap_or_default()))
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(SAID)..].join("\n")
}

fn failed(why: String, window: &mut Window, cx: &mut App) {
    let note = Notification::new()
        .title("The worktree setup command failed")
        .message(why)
        .with_type(NotificationType::Warning)
        .autohide(false);
    window.push_notification(note, cx);
}

impl Gray {
    pub fn set_up(
        &mut self,
        key: usize,
        from: PathBuf,
        made: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waits = self.known(key).is_some_and(|c| c.cwd == from && c.blank());
        let job = made.as_ref().ok().filter(|_| waits).and_then(|to| {
            let tree = worktree::of(to)?;
            let command = command_for(&self.prefs, &tree.project)?;
            Some((tree.root, command))
        });
        let Some((root, command)) = job else {
            return self.isolated(key, from, made, window, cx);
        };
        let job = match start(&root, &command) {
            Ok(job) => job,
            Err(e) => {
                failed(e.to_string(), window, cx);
                return self.isolated(key, from, made, window, cx);
            }
        };
        let pid = job.child.id();
        if let Some(conv) = self.by_key(key) {
            conv.setup = Some(Running {
                command,
                pid,
                skipped: false,
            });
        }
        let (done, ended) = async_channel::bounded(1);
        std::thread::spawn(move || done.send_blocking(wait(job)));
        cx.spawn_in(window, async move |this, cx| {
            let ended = ended.recv().await.unwrap_or(Ok(()));
            let _ = this.update_in(cx, |this, window, cx| {
                let running = this.by_key(key).and_then(|c| c.setup.take());
                if let Err(why) = ended
                    && !running.is_some_and(|r| r.skipped)
                {
                    failed(why, window, cx);
                }
                this.isolated(key, from, made, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn skip_setup(&mut self, key: usize, cx: &mut Context<Self>) {
        if let Some(running) = self.by_key(key).and_then(|c| c.setup.as_mut()) {
            running.skipped = true;
            running.kill();
        }
        cx.notify();
    }

    pub fn ask_setup(&mut self, cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let project = (!remote::far(&cwd))
            .then(|| git::top(&worktree::project_of(&cwd)))
            .flatten();
        let Some(project) = project else {
            let note = Notification::new()
                .message("Setup commands need a Git repository on this machine.");
            return window.push_notification(note, cx);
        };
        let Some(at) = project.to_str().map(str::to_string) else {
            return;
        };
        let now = command_for(&self.prefs, &project).unwrap_or_default();
        let name = project
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| at.clone());
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("pnpm install")
                .default_value(now)
        });
        let me = cx.weak_entity();
        let field = input.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, at, field) = (me.clone(), at.clone(), field.clone());
            let about = format!(
                "Runs in each new worktree of {name} before the first message is sent. \
                 Leave it empty to run nothing."
            );
            alert
                .confirm()
                .title("Worktree setup command")
                .description(about)
                .child(Input::new(&field))
                .ok_text("Save")
                .on_ok(move |_, window, cx| {
                    let typed: String = field
                        .read(cx)
                        .value()
                        .trim()
                        .chars()
                        .take(LONGEST)
                        .collect();
                    let value: Option<Value> = (!typed.is_empty()).then(|| json!(typed));
                    let _ = me.update(cx, |this, cx| this.save(&[KEY, &at], value, window, cx));
                    true
                })
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }
}

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::*;

use crate::app::{Act, Choice, Gray, Kinds, home, loose};
use crate::art::icons::GIcon;
use crate::code::git;

const MOST: usize = 100;
const PER_FILE: usize = 5;
const GROUP: &str = "In files";

#[derive(Default)]
struct Running {
    over: bool,
    child: Option<Child>,
}

pub struct Seek {
    running: Arc<Mutex<Running>>,
    _task: Task<()>,
}

impl Drop for Seek {
    fn drop(&mut self) {
        if let Ok(mut running) = self.running.lock() {
            running.over = true;
            if let Some(child) = &mut running.child {
                let _ = child.kill();
            }
        }
    }
}

struct Hit {
    path: String,
    line: usize,
    text: String,
}

fn find(cwd: &Path, query: &str, running: &Mutex<Running>) -> Vec<Hit> {
    let mut found: Vec<Hit> = Vec::new();
    if crate::system::remote::far(cwd) {
        return found;
    }
    let mut grep = crate::command("git");
    grep.arg("-C").arg(cwd).arg("grep");
    match git::top(cwd) {
        Some(_) => grep.arg("--untracked"),
        None if cwd == home() || cwd.parent().is_none() => return found,
        None => grep.args(["--no-index", "--exclude-standard"]),
    };
    grep.args(["-n", "-z", "-I", "-F", "--no-color", "--no-column"])
        .args(["--no-heading", "--no-break", "--no-full-name"]);
    if !query.chars().any(char::is_uppercase) {
        grep.arg("-i");
    }
    grep.arg("-e").arg(query).args(["--", "."]);
    grep.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let stdout = {
        let Ok(mut running) = running.lock() else {
            return found;
        };
        if running.over {
            return found;
        }
        let Ok(mut child) = grep.spawn() else {
            return found;
        };
        let stdout = child.stdout.take();
        running.child = Some(child);
        stdout
    };
    let Some(stdout) = stdout else { return found };
    let mut reader = BufReader::new(stdout);
    let mut row = Vec::new();
    while found.len() < MOST {
        row.clear();
        if reader.read_until(b'\n', &mut row).unwrap_or(0) == 0 {
            break;
        }
        let mut parts = row.splitn(3, |b| *b == 0).map(String::from_utf8_lossy);
        let (Some(path), Some(line), Some(text)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let same = found.iter().rev().take_while(|h| h.path == path).count();
        if let (Ok(line), true) = (line.parse(), same < PER_FILE) {
            found.push(Hit {
                path: path.into_owned(),
                line,
                text: text.trim().chars().take(200).collect(),
            });
        }
    }
    drop(reader);
    if let Ok(mut running) = running.lock()
        && let Some(mut child) = running.child.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
    found
}

impl Gray {
    pub fn seek(&mut self, query: &str, cx: &mut Context<Self>) {
        let cwd = self.conv().cwd.clone();
        let Some(picker) = &mut self.picking.picker else {
            return;
        };
        picker.seek = None;
        let query = query.trim().to_string();
        if picker.kind != Kinds::Everything || query.chars().count() < 2 {
            return;
        }
        let running = Arc::new(Mutex::new(Running::default()));
        let mine = running.clone();
        let _task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let (dir, text) = (cwd.clone(), query.clone());
            let hits = cx
                .background_executor()
                .spawn(async move { find(&dir, &text, &mine) })
                .await;
            let _ = this.update(cx, |this, cx| this.sought(&query, cwd, hits, cx));
        });
        picker.seek = Some(Seek { running, _task });
    }

    fn sought(&mut self, query: &str, cwd: PathBuf, hits: Vec<Hit>, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picking.picker else {
            return;
        };
        picker.seek = None;
        if !hits.is_empty() && picker.at == 0 {
            picker.shown.retain(|c| !loose(query, c));
        }
        picker.shown.extend(hits.into_iter().map(|hit| {
            let near = Path::new(&hit.path);
            let name = near.file_name().unwrap_or_default().to_string_lossy();
            let folder = near.parent().and_then(Path::file_name);
            let place = match folder {
                Some(folder) => format!("{}/{name}:{}", folder.to_string_lossy(), hit.line),
                None => format!("{name}:{}", hit.line),
            };
            Choice {
                icon: GIcon::File,
                title: hit.text,
                detail: place,
                group: GROUP,
                act: Act::Line(cwd.join(&hit.path), hit.line),
            }
        }));
        self.sync(cx);
    }
}

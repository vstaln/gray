use crate::app::{Act, Gray};
use gpui_kit::*;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub fn knock(said: &str) -> bool {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    let ask = || -> std::io::Result<String> {
        let mut stream = UnixStream::connect(Path::new(&dir).join("gray-gui.sock"))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(format!("{said}\n").as_bytes())?;
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer)?;
        Ok(answer)
    };
    ask().is_ok_and(|answer| !answer.is_empty())
}

const QUIET: u32 = 12;

struct Knock {
    said: String,
    reply: mpsc::Sender<bool>,
}

pub fn listen(window: &mut Window, cx: &mut Context<Gray>) {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return;
    };
    let path = dir.join("gray-gui.sock");
    let Some(listener) = bind(&path) else {
        return;
    };
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let _ = serve(stream, &tx);
        }
    });
    cx.spawn_in(window, async move |this, cx| {
        while let Ok(knock) = rx.recv().await {
            let Knock { said, reply } = knock;
            let done = this.update_in(cx, |this, window, cx| this.knocked(&said, window, cx));
            let Ok(done) = done else { break };
            let _ = reply.send(done);
        }
    })
    .detach();
}

fn bind(path: &Path) -> Option<UnixListener> {
    let _ = fs::remove_file(path);
    UnixListener::bind(path).ok()
}

fn serve(mut stream: UnixStream, tx: &async_channel::Sender<Knock>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut said = String::new();
    BufReader::new(stream.try_clone()?).read_line(&mut said)?;
    let (reply, answer) = mpsc::channel();
    let said = said.trim().to_string();
    let sent = tx.send_blocking(Knock { said, reply }).is_ok();
    let done = sent && answer.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
    stream.write_all(if done { b"ok\n" } else { b"no\n" })
}

impl Gray {
    fn knocked(&mut self, said: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match said.split_once(' ').unwrap_or((said, "")) {
            ("wake", "") if self.job.is_some() => true,
            ("voice", "") if self.job.is_some() => self.finish_job(false, cx),
            (word @ ("voice" | "wake"), "") => {
                self.start_job("plugin.voice.dictate", self.at, None, window, cx);
                if word == "wake" && self.job.is_some() {
                    self.doze(window, cx);
                }
                self.job.is_some()
            }
            ("open", id) if crate::chat::live::folder(id).is_some() => {
                self.act(Act::Tabbed(id.to_string()), window, cx);
                window.activate_window();
                true
            }
            ("visit", link) => self.visit(link, window, cx),
            _ => false,
        }
    }

    fn doze(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (mut quiet, mut spoke) = (0, false);
            while quiet < QUIET * 4 {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let loud = this.update(cx, |this, _| this.job.as_ref().and_then(|j| j.loud()));
                match loud {
                    Ok(Some(true)) => (quiet, spoke) = (0, true),
                    Ok(Some(false)) => quiet += 1,
                    _ => return,
                }
            }
            let _ = this.update(cx, |this, cx| {
                if spoke {
                    this.finish_job(false, cx);
                } else {
                    this.job = None;
                    this.sync(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

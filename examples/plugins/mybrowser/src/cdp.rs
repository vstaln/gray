use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Said;

const PATIENCE: Duration = Duration::from_secs(15);
const START: &str = r#"exec "$0" "$@" 3<&0 4>&1 </dev/null >/dev/null 2>&1"#;

type Waiting = Arc<Mutex<Option<HashMap<u64, mpsc::Sender<Said<Value>>>>>>;

pub struct Cdp {
    out: Mutex<ChildStdin>,
    waiting: Waiting,
    next: AtomicU64,
}

impl Cdp {
    pub fn start(
        binary: &Path,
        data: &Path,
        heard: impl Fn(Option<Value>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut folder = std::ffi::OsString::from("--user-data-dir=");
        folder.push(data);
        let mut child = Command::new("sh")
            .args(["-c", START])
            .arg(binary)
            .arg(folder)
            .args([
                "--remote-debugging-pipe",
                "--enable-automation",
                "--no-first-run",
                "--no-default-browser-check",
                "about:blank",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let gone = || std::io::Error::other("no pipe");
        let out = child.stdin.take().ok_or_else(gone)?;
        let mut rows = BufReader::new(child.stdout.take().ok_or_else(gone)?);
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let mine = waiting.clone();
        std::thread::spawn(move || {
            let mut row = Vec::new();
            while rows.read_until(0, &mut row).is_ok_and(|size| size > 0) {
                row.pop();
                let mut said: Value = serde_json::from_slice(&row).unwrap_or_default();
                row.clear();
                let Some(id) = said["id"].as_u64() else {
                    heard(Some(said));
                    continue;
                };
                let to = mine
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|all| all.remove(&id));
                if let Some(to) = to {
                    let _ = to.send(match said["error"]["message"].as_str() {
                        Some(why) => Err(why.into()),
                        None => Ok(said["result"].take()),
                    });
                }
            }
            *mine.lock().unwrap() = None;
            let _ = child.wait();
            heard(None);
        });
        Ok(Self {
            out: Mutex::new(out),
            waiting,
            next: AtomicU64::new(1),
        })
    }

    pub fn call(&self, session: &str, method: &str, params: Value) -> Said<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (to, answer) = mpsc::channel();
        match self.waiting.lock().unwrap().as_mut() {
            Some(waiting) => waiting.insert(id, to),
            None => return Err("The browser was closed.".into()),
        };
        let mut row = json!({"id": id, "method": method, "params": params});
        if !session.is_empty() {
            row["sessionId"] = json!(session);
        }
        let mut row = row.to_string().into_bytes();
        row.push(0);
        let mut out = self.out.lock().unwrap();
        out.write_all(&row)
            .and_then(|()| out.flush())
            .map_err(|_| "The browser was closed.")?;
        drop(out);
        answer.recv_timeout(PATIENCE).map_err(|why| match why {
            mpsc::RecvTimeoutError::Disconnected => "The browser was closed.",
            mpsc::RecvTimeoutError::Timeout => {
                "The page does not answer. It may be showing a message of its own, which is for the person."
            }
        })?
    }
}

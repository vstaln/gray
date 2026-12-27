use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::app::home;

const PATIENCE: Duration = Duration::from_secs(3);
const MARK: &str = "__gray_path__";
const USUAL: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

fn told() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let ask = format!("printf '{MARK}%s{MARK}' \"$PATH\"");
    let mut child = Command::new(shell)
        .args(["-ilc", &ask])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let began = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if began.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().ok()?;
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    said.split(MARK)
        .nth(1)
        .filter(|path| path.contains('/'))
        .map(String::from)
}

pub fn widen() {
    if !cfg!(target_os = "macos") || std::env::var_os("TERM").is_some() {
        return;
    }
    let now = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = told()
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let own = [".local/bin", ".cargo/bin"].map(|dir| home().join(dir));
    let more = std::env::split_paths(&now)
        .chain(USUAL.map(PathBuf::from))
        .chain(own);
    for dir in more {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if let Ok(path) = std::env::join_paths(dirs) {
        unsafe { std::env::set_var("PATH", path) }
    }
}

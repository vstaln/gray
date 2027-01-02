use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use crate::system::engine;

#[cfg(unix)]
pub type Stamp = Option<(SystemTime, u64, u64)>;

#[cfg(not(unix))]
pub type Stamp = Option<(SystemTime, u64)>;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Stamps {
    pub cli: Stamp,
    pub gui: Stamp,
}

pub fn find_binary(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        if direct.is_file() {
            return Some(direct.to_path_buf());
        }
        #[cfg(windows)]
        if direct.extension().is_none() {
            let exe = direct.with_extension("exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
        return None;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if !name.ends_with(".exe") {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

fn stamp(path: Option<PathBuf>) -> Stamp {
    let meta = path?.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Some((meta.modified().ok()?, meta.len(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Some((meta.modified().ok()?, meta.len()))
    }
}

pub fn check_background() {
    if std::env::var_os("GRAY_GUI_STATE").is_some()
        || std::env::var("GRAY_NO_UPDATE_CHECK").as_deref() == Ok("1")
        || std::env::var("GRAY_AUTO_UPDATE").as_deref() == Ok("0")
        || !crate::config::basics::on("auto_update", true)
    {
        return;
    }
    let mut command = crate::command(engine::binary());
    command
        .args(["update", "--auto", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    if let Ok(mut child) = command.spawn() {
        let _ = std::thread::Builder::new()
            .name("auto-update-reap".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

pub fn gui_stamp() -> Stamp {
    stamp(crate::program().cloned())
}

pub fn can_launch() -> bool {
    let Some(path) = crate::program() else {
        return false;
    };
    let Ok(mut child) = crate::command(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return status.success()
                    && child
                        .wait_with_output()
                        .is_ok_and(|out| out.stdout.starts_with(b"Gray "));
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub fn programs() -> Stamps {
    Stamps {
        cli: stamp(find_binary(&engine::binary())),
        gui: gui_stamp(),
    }
}

pub fn zip() -> String {
    let arch = std::env::consts::ARCH;
    format!("https://gray.alignment.id/dl/gray-gui-stable-{arch}-darwin.zip")
}

pub fn run() -> Result<Stamps, String> {
    let out = crate::command(engine::binary())
        .arg("update")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Gray did not start: {e}"))?;
    if out.status.success() {
        return Ok(programs());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    Err(last.map_or("Gray could not be updated".into(), |l| l.trim().into()))
}

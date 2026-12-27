use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use crate::engine;

pub fn programs() -> Vec<Option<SystemTime>> {
    let gray = PathBuf::from(engine::binary());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let gray = std::env::split_paths(&path)
        .map(|dir| dir.join(&gray))
        .find(|p| p.is_file());
    [gray, crate::program().cloned()]
        .into_iter()
        .map(|p| p?.metadata().ok()?.modified().ok())
        .collect()
}

pub fn zip() -> String {
    let arch = std::env::consts::ARCH;
    format!("https://gray.alignment.id/dl/gray-gui-stable-{arch}-darwin.zip")
}

pub fn run() -> Result<bool, String> {
    let before = programs();
    let out = Command::new(engine::binary())
        .arg("update")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Gray did not start: {e}"))?;
    if out.status.success() {
        return Ok(programs() != before);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    Err(last.map_or("Gray could not be updated".into(), |l| l.trim().into()))
}

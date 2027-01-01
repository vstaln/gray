use super::*;

pub(super) fn program_mtime(argv: &[String]) -> Option<std::time::SystemTime> {
    std::fs::metadata(argv.first()?).ok()?.modified().ok()
}

pub(super) fn binary_replaced(
    child: &Child,
    argv: &[String],
    spawned: Option<std::time::SystemTime>,
) -> bool {
    #[cfg(target_os = "linux")]
    if let Some(pid) = child.id()
        && let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe"))
        && exe.to_string_lossy().ends_with(" (deleted)")
    {
        return true;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = child;
    match (spawned, program_mtime(argv)) {
        (Some(then), Some(now)) => now != then,
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct RespawnState {
    pub(super) failures: u32,
    pub(super) retry_at: Option<tokio::time::Instant>,
}

pub(super) const RESPAWN_MAX_FAILURES: u32 = 5;

pub(super) fn respawn_backoff(failures: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1u64 << failures.saturating_sub(1).min(6)).min(60))
}

fn spawn_retrying_etxtbsy(
    mut spawn: impl FnMut() -> std::io::Result<Child>,
) -> std::io::Result<Child> {
    match spawn() {
        Err(e) if e.raw_os_error() == Some(26) => {
            std::thread::sleep(std::time::Duration::from_millis(25));
            spawn()
        }
        other => other,
    }
}

pub(super) fn knows_asks(protocol: Option<&str>) -> bool {
    let Some(version) = protocol else {
        return false;
    };
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor) >= (1, 1)
}

pub(super) fn spawn_child(argv: &[String]) -> anyhow::Result<(Child, ChildStdin, ChildStdout)> {
    let (prog, args) = argv
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("empty argv"))?;

    #[cfg(windows)]
    if prog.to_ascii_lowercase().ends_with(".sh") {
        let script = prog.replace('\\', "/");
        let sh = gray_tools::shell::shell_path()?;
        let mut cmd = Command::new(&sh);
        if let Some(bin) = sh.parent() {
            let mut paths = vec![bin.to_path_buf()];
            if let Some(cur) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&cur));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        cmd.arg("-c")
            .arg("exec \"$@\"")
            .arg("sh")
            .arg(script)
            .args(args)
            .env("GRAY_HOME", gray_core::paths::gray_home_or_temp())
            .env(
                "GRAY_BIN",
                gray_core::paths::gray_exe().unwrap_or_else(|| "gray".into()),
            )
            .creation_flags(0x0000_0200);
        let child = spawn_retrying_etxtbsy(|| {
            cmd.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(sidecar_stderr(prog))
                .kill_on_drop(true)
                .spawn()
        })
        .map_err(|e| anyhow::anyhow!("{prog}: {}", crate::friendly_spawn_error(&e)))?;
        return finish_spawn(child);
    }
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .env("GRAY_HOME", gray_core::paths::gray_home_or_temp())
        .env(
            "GRAY_BIN",
            gray_core::paths::gray_exe().unwrap_or_else(|| "gray".into()),
        );
    #[cfg(windows)]
    cmd.creation_flags(0x0000_0200);
    let child = spawn_retrying_etxtbsy(|| {
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(sidecar_stderr(prog))
            .kill_on_drop(true)
            .spawn()
    })
    .map_err(|e| anyhow::anyhow!("{prog}: {}", crate::friendly_spawn_error(&e)))?;
    finish_spawn(child)
}

const SIDECAR_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

pub fn sidecar_stderr_path() -> Option<std::path::PathBuf> {
    Some(
        gray_core::paths::gray_home()?
            .join("logs")
            .join("sidecar-stderr.log"),
    )
}

/// What this program wrote to the shared log after its last start here.
pub(crate) fn last_stderr(prog: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const READ: u64 = 16 * 1024;
    const SHOWN: usize = 800;
    let mut file = std::fs::File::open(sidecar_stderr_path()?).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(READ))).ok()?;
    let mut bytes = Vec::new();
    file.take(READ).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let (_, said) = text.rsplit_once(&spawn_mark(prog))?;
    let said = said.split("\n--- spawn ").next()?.trim();
    let skip = said.chars().count().saturating_sub(SHOWN);
    let said: String = said.chars().skip(skip).collect();
    (!said.is_empty()).then_some(said)
}

fn spawn_mark(prog: &str) -> String {
    format!("--- spawn {prog} (Gray pid {})\n", std::process::id())
}

fn sidecar_stderr(prog: &str) -> std::process::Stdio {
    use std::io::Write;
    let Some(path) = sidecar_stderr_path() else {
        return std::process::Stdio::inherit();
    };
    let Some(dir) = path.parent() else {
        return std::process::Stdio::inherit();
    };
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > SIDECAR_LOG_MAX_BYTES) {
        let _ = std::fs::rename(&path, dir.join("sidecar-stderr.log.1"));
    }
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(mut f) => {
            let _ = f.write_all(spawn_mark(prog).as_bytes());
            std::process::Stdio::from(f)
        }
        Err(_) => std::process::Stdio::inherit(),
    }
}

fn finish_spawn(mut child: Child) -> anyhow::Result<(Child, ChildStdin, ChildStdout)> {
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("no stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("no stdout"))?;
    Ok((child, stdin, stdout))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SidecarExit {
    Clean,
    Interrupted,
    Crashed,
}

impl SidecarExit {
    pub(super) fn of(status: &std::process::ExitStatus) -> Self {
        if status.success() {
            return Self::Clean;
        }
        if interrupted_by_signal_or_console(status) {
            Self::Interrupted
        } else {
            Self::Crashed
        }
    }
}

const STATUS_CONTROL_C_EXIT: i32 = -1073741510;

fn interrupted_by_signal_or_console(status: &std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if matches!(status.signal(), Some(2 | 15)) {
            return true;
        }
    }
    matches!(status.code(), Some(130 | 143 | STATUS_CONTROL_C_EXIT))
}

pub(super) fn short_exit_status(status: &std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal {sig}");
        }
    }
    "terminated".to_string()
}

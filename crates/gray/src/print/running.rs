pub(super) struct RunningGuard(pub(super) Option<std::path::PathBuf>);

#[cfg(unix)]
fn remove_dead_running_rows(dir: &std::path::Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(pid) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<libc::pid_t>().ok())
            .filter(|pid| *pid > 0)
        else {
            continue;
        };
        let gone = unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(not(unix))]
fn remove_dead_running_rows(_dir: &std::path::Path) {}

#[cfg(unix)]
fn parent_id() -> u32 {
    std::os::unix::process::parent_id()
}

#[cfg(not(unix))]
fn parent_id() -> u32 {
    0
}

impl RunningGuard {
    pub(super) fn register(
        session_id: &str,
        task: &str,
        model: &str,
        compact_ceiling: usize,
    ) -> Self {
        let Ok(home) = crate::setup::gray_home() else {
            return Self(None);
        };
        let dir = home.join("running");
        if std::fs::create_dir_all(&dir).is_err() {
            return Self(None);
        }
        remove_dead_running_rows(&dir);
        let pid = std::process::id();
        let path = dir.join(format!("{pid}.json"));
        let task: String = task.split_whitespace().collect::<Vec<_>>().join(" ");
        let task: String = task.chars().take(160).collect();
        let row = serde_json::json!({
            "pid": pid,
            "ppid": parent_id(),
            "session": session_id,
            "owner": std::env::var("GRAY_SESSION_ID").unwrap_or_default(),
            "name": std::env::var("GRAY_AGENT_NAME").unwrap_or_default(),
            "origin": std::env::var("GRAY_SESSION_ORIGIN").unwrap_or_default(),
            "model": model,
            "compact_ceiling": compact_ceiling,
            "cwd": std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "task": task,
            "started": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0),
        });
        if std::fs::write(&path, row.to_string()).is_err() {
            return Self(None);
        }
        Self(Some(path))
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

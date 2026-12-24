use std::path::Path;

pub fn atomic_write_json(path: &Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    let body = serde_json::to_string_pretty(value)?;
    std::fs::create_dir_all(parent_dir(path))?;
    replace_file(path, body)?;
    #[cfg(unix)]
    std::fs::File::open(parent_dir(path))?.sync_all()?;
    Ok(())
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

pub fn replace_file(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut tmp = tempfile::NamedTempFile::new_in(parent_dir(path))?;
    tmp.write_all(bytes.as_ref())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map(|_| ()).map_err(|e| e.error)
}

pub(crate) fn swap_json(path: &Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    use std::io::Write as _;
    let body = serde_json::to_vec(value)?;
    std::fs::create_dir_all(parent_dir(path))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent_dir(path))?;
    tmp.write_all(&body)?;
    tmp.persist(path)?;
    Ok(())
}

pub fn write_private(dir: &Path, name: &str, body: &str) -> anyhow::Result<()> {
    if !dir.is_dir() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir)?;
    }
    Ok(replace_file(&dir.join(name), body)?)
}

pub const USER_AGENT: &str = concat!("gray/", env!("CARGO_PKG_VERSION"));

pub fn http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_max_idle_per_host(0)
            .build()
            .unwrap_or_default()
    })
}

pub fn open_in_browser(url: &str) {
    let spawn = |prog: &str, args: &[&str]| {
        std::process::Command::new(prog)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    };
    if cfg!(target_os = "macos") {
        let _ = spawn("open", &[url]);
    } else if cfg!(target_os = "windows") {
        let _ = spawn("rundll32", &["url.dll,FileProtocolHandler", url]);
    } else {
        let _ = spawn("xdg-open", &[url]);
    }
}

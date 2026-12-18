use serde_json::Value;

use crate::Manifest;

pub fn cached_manifest(path: &std::path::Path, lock_name: &str) -> Option<Manifest> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let m = Manifest::from_result(&v);
    if m.name != lock_name || m.protocol.as_deref() == Some(crate::DYNAMIC_PROTOCOL) {
        return None;
    }
    Some(m)
}

pub fn manifest_path(plugins_dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    plugins_dir.join(format!("{name}-manifest.json"))
}

fn plugin_mtime(argv: &[String]) -> Option<std::time::SystemTime> {
    let prog = std::path::Path::new(argv.first()?);
    let mut newest = std::fs::metadata(prog).ok()?.modified().ok()?;
    if prog.file_name().is_some_and(|n| n == "plugin.sh")
        && let Some(dir) = prog.parent()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for leg in entries.flatten().filter(|e| e.path().is_dir()) {
            for file in std::fs::read_dir(leg.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                if let Ok(t) = file.metadata().and_then(|m| m.modified()) {
                    newest = newest.max(t);
                }
            }
        }
    }
    Some(newest)
}

pub fn cache_is_stale(cache: &std::path::Path, argv: &[String]) -> Option<bool> {
    let bin_mtime = plugin_mtime(argv)?;
    let cache_mtime = match std::fs::metadata(cache)
        .ok()
        .and_then(|m| m.modified().ok())
    {
        Some(t) => t,
        None => return Some(true),
    };
    Some(bin_mtime > cache_mtime)
}

pub fn persist_manifest(path: &std::path::Path, manifest: &Value) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    use std::io::Write;
    writeln!(tmp, "{manifest}")?;
    tmp.persist(path).map(|_| ()).map_err(|e| e.error)
}

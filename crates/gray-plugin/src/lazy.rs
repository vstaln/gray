use serde_json::Value;

use crate::Manifest;
use crate::builder::TARGET_TRIPLES;

pub fn cached_manifest(path: &std::path::Path) -> Option<Manifest> {
    let text = gray_core::paths::read_text(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let m = Manifest::from_result(&v);
    if m.protocol.as_deref() == Some(crate::DYNAMIC_PROTOCOL) {
        return None;
    }
    Some(m)
}

pub fn manifest_path(plugins_dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    plugins_dir.join(format!("{name}-manifest.json"))
}

const SCRIPTS: &[&str] = &[
    "sh", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "lua", "php",
];

const MAX_CODE_FILES: usize = 200;

/// The files a plugin's code is in: its command, scripts named in its arguments
/// and, for a `plugin.sh`, the scripts and builds beside it.
pub(crate) fn code_files(argv: &[String]) -> Vec<(std::path::PathBuf, std::fs::Metadata)> {
    let files_in = |dir: &std::path::Path| {
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
            .collect();
        paths.sort();
        paths
    };
    let is_script = |path: &std::path::Path| {
        path.extension()
            .is_some_and(|e| SCRIPTS.iter().any(|s| e.eq_ignore_ascii_case(s)))
    };
    let mut paths: Vec<std::path::PathBuf> = argv.iter().map(std::path::PathBuf::from).collect();
    let prog = paths.first().cloned().unwrap_or_default();
    if prog.file_name().is_some_and(|n| n == "plugin.sh")
        && let Some(dir) = prog.parent()
    {
        for path in files_in(dir) {
            if path.is_dir() {
                let target = TARGET_TRIPLES.iter().any(|t| path.ends_with(t));
                paths.extend(
                    files_in(&path)
                        .into_iter()
                        .filter(|p| target || is_script(p)),
                );
            } else if is_script(&path) {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| path.is_absolute() || path.components().count() > 1)
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
            Some((path, meta))
        })
        .take(MAX_CODE_FILES)
        .collect()
}

fn plugin_mtime(argv: &[String]) -> Option<std::time::SystemTime> {
    std::fs::metadata(argv.first()?).ok()?;
    code_files(argv)
        .iter()
        .filter_map(|(_, meta)| meta.modified().ok())
        .max()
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

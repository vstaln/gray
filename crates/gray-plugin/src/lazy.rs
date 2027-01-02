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

type CodeFile = (std::path::PathBuf, std::fs::Metadata);

/// The files a plugin's code is in: its command with the scripts named in its
/// arguments and, for a `plugin.sh`, the scripts and builds beside it.
pub(crate) struct CodeFiles {
    pub(crate) command: Vec<CodeFile>,
    pub(crate) beside: Vec<CodeFile>,
}

pub(crate) fn code_files(argv: &[String]) -> CodeFiles {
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
    let read = |path: std::path::PathBuf| {
        let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
        Some((path, meta))
    };
    let command: Vec<std::path::PathBuf> = argv
        .iter()
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute() || path.components().count() > 1)
        .collect();
    let mut beside = Vec::new();
    if let Some(prog) = command.first()
        && prog.file_name().is_some_and(|n| n == "plugin.sh")
        && let Some(dir) = prog.parent()
    {
        for path in files_in(dir) {
            if path.is_dir() {
                let target = TARGET_TRIPLES.iter().any(|t| path.ends_with(t));
                beside.extend(
                    files_in(&path)
                        .into_iter()
                        .filter(|p| target || is_script(p)),
                );
            } else if is_script(&path) {
                beside.push(path);
            }
        }
        beside.retain(|path| !command.contains(path));
    }
    CodeFiles {
        command: command.into_iter().filter_map(read).collect(),
        beside: beside
            .into_iter()
            .filter_map(read)
            .take(MAX_CODE_FILES)
            .collect(),
    }
}

fn plugin_mtime(argv: &[String]) -> Option<std::time::SystemTime> {
    std::fs::metadata(argv.first()?).ok()?;
    let files = code_files(argv);
    files
        .command
        .iter()
        .chain(&files.beside)
        .filter_map(|(_, meta)| meta.modified().ok())
        .max()
}

pub fn cache_is_stale(cache: &std::path::Path, argv: &[String]) -> Option<bool> {
    let parts_mtime = std::fs::metadata(cache.with_file_name("parts.json"))
        .and_then(|m| m.modified())
        .ok();
    let changed = plugin_mtime(argv)?.max(parts_mtime.unwrap_or(std::time::UNIX_EPOCH));
    let cache_mtime = match std::fs::metadata(cache)
        .ok()
        .and_then(|m| m.modified().ok())
    {
        Some(t) => t,
        None => return Some(true),
    };
    Some(changed > cache_mtime)
}

pub fn persist_manifest(path: &std::path::Path, manifest: &Value) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    use std::io::Write;
    writeln!(tmp, "{manifest}")?;
    tmp.persist(path).map(|_| ()).map_err(|e| e.error)
}

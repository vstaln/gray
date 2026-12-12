use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gray_pkg::index::{Index, fetch_index};
use gray_plugin::lock::{LockFile, lock_path};

pub const FALLBACK_DEFAULT_PROFILE: &[&str] =
    &["account", "essentials", "memory", "search", "subagents"];

const RETRY: Duration = Duration::from_secs(24 * 60 * 60);
const PROFILE_FILE: &str = "profile";
const SYNC_MARKER: &str = ".profile-sync-ver";

fn profile_path(home: &Path) -> PathBuf {
    home.join(PROFILE_FILE)
}

fn marker_path(home: &Path) -> PathBuf {
    home.join("plugins").join(SYNC_MARKER)
}

pub fn read_profile(home: &Path) -> String {
    if let Ok(raw) = std::fs::read_to_string(profile_path(home)) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(lock) = LockFile::load(&lock_path(home)) {
        let has_default = lock.plugins.keys().any(|installed| {
            let canonical = gray_pkg::ops::canonical_name(installed);
            FALLBACK_DEFAULT_PROFILE.contains(&installed.as_str())
                || FALLBACK_DEFAULT_PROFILE.contains(&canonical.as_ref())
        });
        if has_default {
            return "default".to_string();
        }
    }
    "bare".to_string()
}

pub fn write_profile(home: &Path, profile: &str) -> anyhow::Result<()> {
    let path = profile_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{profile}\n"))?;
    Ok(())
}

fn needed(home: &Path, name: &str) -> bool {
    let Ok(lock) = LockFile::load(&lock_path(home)) else {
        return true;
    };
    let canonical = gray_pkg::ops::canonical_name(name);
    [name, canonical.as_ref()]
        .iter()
        .all(|n| !lock.plugins.contains_key(*n) && !lock.is_tombstoned(n))
}

fn attempt_due(stamp: &Path) -> bool {
    let recent = std::fs::metadata(stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < RETRY);
    !recent
}

fn write_marker(path: &Path, state: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, state);
}

async fn load_profile_plugins(profile: &str) -> (Vec<String>, Option<Index>) {
    if matches!(profile, "bare" | "custom") {
        return (Vec::new(), None);
    }
    let fetched = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok();
    let index = match fetched {
        Some(client) => fetch_index(&client).await.ok(),
        None => None,
    };
    if let Some(ref idx) = index
        && let Some(list) = idx.profiles.get(profile)
    {
        return (list.clone(), index);
    }
    let fallback = if profile == "default" {
        FALLBACK_DEFAULT_PROFILE
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        Vec::new()
    };
    (fallback, index)
}

fn needs_upgrade_before_retire(
    installed: &gray_plugin::lock::LockEntry,
    index_entry: &gray_pkg::index::Entry,
) -> bool {
    if index_entry.version.is_empty() || installed.version == index_entry.version {
        return false;
    }
    if installed.version.eq_ignore_ascii_case("dev") {
        return false;
    }
    installed.ecosystem != "url"
        && (installed.source.starts_with("http://") || installed.source.starts_with("https://"))
}

fn plan_superseded_retirements(lock: &LockFile, index: &Index) -> Vec<(String, bool, Vec<String>)> {
    let mut plan = Vec::new();
    for (installed, lock_entry) in &lock.plugins {
        let canonical = gray_pkg::ops::canonical_name(installed);
        if installed.as_str() != canonical.as_ref() {
            continue;
        }
        let Some(entry) = index.plugins.get(installed) else {
            continue;
        };
        let mut olds = Vec::new();
        for old in &entry.supersedes {
            let candidate = old.as_str();
            if candidate != installed
                && lock.plugins.contains_key(candidate)
                && !olds.iter().any(|x: &String| x == candidate)
            {
                olds.push(candidate.to_string());
            }
        }
        if !olds.is_empty() {
            let upgrade = needs_upgrade_before_retire(lock_entry, entry);
            plan.push((installed.clone(), upgrade, olds));
        }
    }
    plan
}

async fn retire_superseded(home: &Path, index: &Index, yes: bool) -> (Vec<String>, bool) {
    let Ok(lock) = LockFile::load(&lock_path(home)) else {
        return (Vec::new(), true);
    };
    let plan = plan_superseded_retirements(&lock, index);
    let mut retired = Vec::new();
    let mut all_ok = true;
    let mut removed = std::collections::HashSet::new();
    for (canonical, upgrade, olds) in plan {
        if upgrade {
            let res = if yes {
                crate::plugin_cli::install_spec(home, &canonical, false, true, None).await
            } else {
                crate::plugin_cli::install_spec_default(home, &canonical).await
            };
            if let Err(e) = res {
                log::warn!("superseded retirement skipped: upgrading {canonical} failed: {e:#}");
                retired.push(format!(
                    "skipped retiring superseded plugins: upgrading {canonical} failed: {e:#}"
                ));
                all_ok = false;
                continue;
            }
            retired.push(format!(
                "updated {canonical} before retiring superseded plugins"
            ));
        }
        for old in olds {
            if !removed.insert(old.clone()) {
                continue;
            }
            let old_enabled = lock.plugins.get(&old).map(|e| e.enabled).unwrap_or(true);
            gray_pkg::ops::migrate_retired_alias(&canonical, &old, old_enabled);
            match gray_pkg::ops::remove(&old) {
                Ok(()) => {
                    let plugins_dir = home.join("plugins");
                    let _ = std::fs::remove_file(plugins_dir.join(format!("{old}-manifest.json")));
                    let _ =
                        std::fs::remove_file(plugins_dir.join(format!("{old}-completion.json")));
                    retired.push(format!("retired superseded plugin {old}"));
                }
                Err(e) => {
                    log::warn!("superseded plugin {old}: remove failed: {e:#}");
                    retired.push(format!("failed retiring superseded plugin {old}: {e:#}"));
                    all_ok = false;
                }
            }
        }
    }
    (retired, all_ok)
}

pub async fn sync_profile(
    home: &Path,
    profile_override: Option<&str>,
    yes: bool,
) -> anyhow::Result<Vec<String>> {
    let profile = match profile_override {
        Some(p) => {
            let trimmed = p.trim();
            anyhow::ensure!(!trimmed.is_empty(), "profile name cannot be empty");
            write_profile(home, trimmed)?;
            trimmed.to_string()
        }
        None => read_profile(home),
    };
    if matches!(profile.as_str(), "bare" | "custom") {
        return Ok(vec![format!("profile {profile}: nothing to sync")]);
    }
    let (plugins, index) = load_profile_plugins(&profile).await;
    let mut lines = Vec::new();
    let mut all_ok = true;
    for name in &plugins {
        if !needed(home, name) {
            continue;
        }
        let spec = gray_pkg::ops::canonical_name(name);
        let res = if yes {
            crate::plugin_cli::install_spec(home, &spec, false, true, None).await
        } else {
            crate::plugin_cli::install_spec_default(home, &spec).await
        };
        match res {
            Ok(()) => lines.push(format!("installed {spec}")),
            Err(e) => {
                lines.push(format!("failed {spec}: {e:#}"));
                all_ok = false;
            }
        }
    }
    if let Some(ref idx) = index {
        let (retired, retired_ok) = retire_superseded(home, idx, yes).await;
        lines.extend(retired);
        if !retired_ok {
            all_ok = false;
        }
    }
    if all_ok {
        write_marker(&marker_path(home), env!("CARGO_PKG_VERSION"));
    }
    Ok(lines)
}

pub(crate) async fn migrate_once() {
    let Ok(home) = crate::plugin_cli::home() else {
        return;
    };
    let profile = read_profile(&home);
    if matches!(profile.as_str(), "bare" | "custom") {
        return;
    }
    let marker = marker_path(&home);
    let version = env!("CARGO_PKG_VERSION");
    if std::fs::read_to_string(&marker)
        .ok()
        .is_some_and(|v| v.trim() == version)
    {
        return;
    }
    let (plugins, index) = load_profile_plugins(&profile).await;
    let mut all_ok = true;
    for name in &plugins {
        if !needed(&home, name) {
            continue;
        }
        let stamp = home
            .join("plugins")
            .join(format!(".default-{name}.attempt"));
        if !attempt_due(&stamp) {
            all_ok = false;
            continue;
        }
        if let Some(parent) = stamp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&stamp, gray_core::time::now_secs().to_string());
        let spec = gray_pkg::ops::canonical_name(name);
        match crate::plugin_cli::install_spec_default(&home, &spec).await {
            Ok(()) => {
                let _ = std::fs::remove_file(&stamp);
            }
            Err(e) => {
                log::warn!("profile plugin {name}: install failed: {e:#}");
                all_ok = false;
            }
        }
    }
    if let Some(ref idx) = index {
        let (_, retired_ok) = retire_superseded(&home, idx, false).await;
        if !retired_ok {
            all_ok = false;
        }
    }
    if all_ok && plugins.iter().all(|name| !needed(&home, name)) {
        write_marker(&marker, version);
    }
}

pub(crate) fn spawn_migrate() {
    tokio::spawn(migrate_once());
}

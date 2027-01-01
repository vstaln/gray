use super::*;

pub fn toggle_managed(target: &str, on: bool) -> anyhow::Result<String> {
    let home = home()?;
    let lock = load_lock(&home)?;
    if let Some((bundle, raw)) = target.split_once('/') {
        let bundle = installed_name(&lock, bundle);
        if lock.plugins.contains_key(&bundle) {
            let line = toggle_part(&home, &bundle, &resolve_part(&bundle, raw), on)?;
            return Ok(disabled_bundle_note(&lock, &bundle, line));
        }
    }
    if lock.plugins.contains_key(target) {
        gray_pkg::ops::set_enabled(target, on)?;
        return Ok(format!(
            "{} {target}",
            if on { "enabled" } else { "disabled" }
        ));
    }
    if let Some((bundle, _)) = gray_pkg::ops::alias_parts(target) {
        let installed = lock.plugins.contains_key(&bundle);
        anyhow::ensure!(
            installed,
            "{}",
            not_installed_message(&home, &gray_pkg::ops::canonical_name(target))
        );
        return Err(anyhow::anyhow!(
            "{}",
            multi_part_note(target, &bundle, true)
        ));
    }
    if let Some((bundle, part)) = gray_pkg::ops::part_of(target) {
        let line = toggle_part(&home, &bundle, &part, on)?;
        return Ok(disabled_bundle_note(&lock, &bundle, line));
    }
    let target = installed_name(&lock, target);
    if lock.plugins.contains_key(&target) {
        gray_pkg::ops::set_enabled(&target, on)?;
        return Ok(format!(
            "{} {target}",
            if on { "enabled" } else { "disabled" }
        ));
    }
    Err(anyhow::anyhow!("{}", not_installed_message(&home, &target)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedPlugin {
    pub name: String,
    pub entry: LockEntry,
    pub cli: bool,
}

pub fn installed_names(home: &Path) -> std::collections::BTreeSet<String> {
    list_managed(home)
        .map(|rows| rows.into_iter().map(|p| p.name).collect())
        .unwrap_or_default()
}

pub fn list_managed(home: &Path) -> anyhow::Result<Vec<ManagedPlugin>> {
    let lock = load_lock(home)?;
    Ok(lock
        .plugins
        .iter()
        .map(|(name, entry)| ManagedPlugin {
            name: name.clone(),
            entry: entry.clone(),
            cli: entry.cli_argv.is_some(),
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedRow {
    pub name: String,
    pub version: String,
    pub scope: String,
    pub ecosystem: String,
    pub on: bool,
    pub cli: bool,
    pub global: bool,
}

pub fn list_rows() -> anyhow::Result<Vec<ManagedRow>> {
    let Ok(home) = home() else {
        return Ok(gray_pkg::ops::list()?
            .into_iter()
            .map(|(name, e)| ManagedRow {
                cli: e.cli_argv.is_some(),
                name,
                version: e.version,
                scope: e.scope,
                ecosystem: e.ecosystem,
                on: e.enabled,
                global: e.global,
            })
            .collect());
    };
    Ok(list_managed(&home)?
        .into_iter()
        .map(|p| ManagedRow {
            on: enabled(&home, &p.name, &p.entry),
            name: p.name.clone(),
            version: p.entry.version.clone(),
            scope: p.entry.scope.clone(),
            ecosystem: p.entry.ecosystem.clone(),
            cli: p.cli,
            global: p.entry.global,
        })
        .collect())
}

pub fn remove_managed(name: &str) -> anyhow::Result<()> {
    let home = home()?;
    validate_removable_name(name)?;
    let name = &installed_name(&load_lock(&home)?, name);
    ensure_installed(&home, name)?;
    let removed = load_lock(&home)?.plugins.contains_key(name);
    if removed {
        gray_pkg::ops::remove(name)?;
    }
    let cli_root = home.join("plugins/cli");
    if cli_root.is_dir() {
        let prefix = format!("{name}-");
        for dir in std::fs::read_dir(&cli_root)?.flatten() {
            let dir = dir.path();
            if dir.is_dir()
                && dir
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(&prefix))
            {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    anyhow::ensure!(removed, "not installed: {name}");
    if crate::default_plugins::read_profile(&home) != "bare"
        || crate::default_plugins::FALLBACK_DEFAULT_PROFILE
            .iter()
            .any(|d| *d == name || gray_pkg::ops::canonical_name(d).as_ref() == name.as_str())
    {
        let lock_file = gray_plugin::lock::lock_path(&home);
        let mut lock = load_lock(&home)?;
        lock.tombstone(name);
        lock.save(&lock_file)?;
    }
    let _ = std::fs::remove_file(home.join("plugins").join(format!("{name}-manifest.json")));
    let _ = std::fs::remove_file(home.join("plugins").join(format!("{name}-completion.json")));
    let widgets = home.join("plugins/widgets.json");
    if let Ok(raw) = std::fs::read(&widgets)
        && serde_json::from_slice::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v["name"].as_str().map(str::to_string))
            == Some(name.to_string())
    {
        let _ = std::fs::remove_file(&widgets);
    }
    Ok(())
}

pub fn set_managed_enabled(name: &str, on: bool) -> anyhow::Result<()> {
    let home = home()?;
    let name = &installed_name(&load_lock(&home)?, name);
    ensure_installed(&home, name)?;
    gray_pkg::ops::set_enabled(name, on)
}

pub fn global_target(name: &str) -> String {
    match home() {
        Ok(home) => match load_lock(&home) {
            Ok(lock) if lock.plugins.contains_key(name) => name.to_string(),
            _ => gray_pkg::ops::canonical_name(name).to_string(),
        },
        Err(_) => name.to_string(),
    }
}

pub fn set_managed_global(name: &str, on: bool) -> anyhow::Result<()> {
    let home = home()?;
    let name = &installed_name(&load_lock(&home)?, name);
    ensure_installed(&home, name)?;
    gray_pkg::ops::set_global(name, on)
}

fn resolve_update_target(home: &Path, target: &str) -> String {
    if target == "all" {
        return target.to_string();
    }
    let Ok(lock) = load_lock(home) else {
        return target.to_string();
    };
    if lock.plugins.contains_key(target) {
        return target.to_string();
    }
    gray_pkg::ops::aliases_of(target)
        .into_iter()
        .find(|old| lock.plugins.contains_key(old))
        .unwrap_or_else(|| target.to_string())
}

pub async fn update_managed(target: &str) -> anyhow::Result<Vec<gray_pkg::ops::UpdateRow>> {
    let home = home()?;
    gray_pkg::index::ensure_cached().await;
    let target = resolve_update_target(&home, target);
    ensure_installed(&home, &target)?;
    let mut reports = gray_pkg::ops::update(&target).await?;
    for r in &mut reports {
        if !matches!(&r.action, gray_pkg::ops::UpdateAction::Installed(_)) {
            continue;
        }
        let Some(path) = r.path.clone() else {
            continue;
        };
        if let Err(e) = adopt_cli(&home, &r.name, &path, r.description.as_deref()).await {
            eprintln!(
                "warning: could not set up `gray {}` forwarding: {e:#}",
                r.name
            );
            r.action = gray_pkg::ops::UpdateAction::Failed(format!("not adopted: {e:#}"));
        }
    }
    if let Err(e) = crate::providers::ProviderRegistry::refresh(&home) {
        log::warn!("could not refresh providers after update: {e:#}");
    }
    Ok(reports)
}

pub async fn check_managed(target: &str) -> anyhow::Result<Vec<gray_pkg::ops::UpdateRow>> {
    let home = home()?;
    gray_pkg::index::ensure_cached().await;
    let target = resolve_update_target(&home, target);
    ensure_installed(&home, &target)?;
    gray_pkg::ops::check_update(&target).await
}

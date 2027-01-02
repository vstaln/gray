use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use anyhow::Context;
use gray_plugin::lock::{LockEntry, LockFile};
use serde_json::Value;

mod completions;
mod consent;
mod forward;
mod install;
mod manage;
mod native;
mod parts;
mod slash;
mod suggest;

pub(crate) use completions::{command_entries, completions};
use completions::{completion_entry, enabled_in};
pub(crate) use consent::grant_capability;
use consent::{confirm, consent_capabilities, interactive, provider_only_role_json};
pub use consent::{grant_all_capabilities, print_capabilities};
pub use forward::forward;
pub(crate) use forward::plugin_launch;
use forward::{alias_cli_target, lazy_adopt};
use install::{TrustGate, scan_or_block};
pub use install::{install, install_spec, install_spec_lines, install_specs};
pub(crate) use install::{install_spec_consent, install_spec_default};
pub use manage::{
    ManagedPlugin, ManagedRow, check_managed, global_target, installed_names, list_managed,
    list_rows, remove_managed, set_managed_enabled, set_managed_global, toggle_managed,
    update_managed,
};
pub(crate) use native::refresh_manifest;
pub use native::register_native;
use native::{adopt_cli, register_native_gated};
pub use parts::{PartInfo, part_count, parts_of, print_parts};
use parts::{
    apply_parts_after_install, disabled_bundle_note, jaro_winkler, multi_part_note, resolve_part,
    toggle_part, write_parts,
};
pub(crate) use slash::{capture_output, slash_commands_off};
pub use slash::{capture_slash, disable_slash_commands};
pub use suggest::{MissingPlugin, missing_plugin_for};
use suggest::{
    cli_plugin, command_conflict_note, command_suggestion, disabled_hint, ensure_installed,
    index_owner_hint, installed_name, not_installed_message, number_variant, owners_for_command,
    removed_builtin,
};

pub fn home() -> anyhow::Result<PathBuf> {
    Ok(crate::sys_prompt_path()?
        .parent()
        .context("cannot resolve gray home")?
        .to_path_buf())
}

fn load_lock(home: &Path) -> anyhow::Result<LockFile> {
    let lock = LockFile::load(&gray_plugin::lock::lock_path(home))?;
    anyhow::ensure!(lock.schema == 1, "unsupported plugin lock schema");
    Ok(lock)
}

fn validate_name(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "invalid plugin command name"
    );
    Ok(())
}

fn validate_removable_name(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !name.is_empty() && !name.contains('/') && !name.contains('\\') && !name.contains(".."),
        "invalid plugin name"
    );
    Ok(())
}

pub(crate) fn enabled(home: &Path, name: &str, entry: &LockEntry) -> bool {
    let Ok(user) = LockFile::load(&gray_plugin::lock::lock_path(home)) else {
        return false;
    };
    let project = std::env::current_dir()
        .ok()
        .and_then(|cwd| LockFile::load(&gray_plugin::lock::project_lock_path(&cwd)).ok());
    enabled_in(&user, project.as_ref(), name, entry)
}

pub(crate) fn declared_subcommands(home: &Path, name: &str) -> Vec<String> {
    metadata(home, name)
        .ok()
        .and_then(|m| m["completion"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| completion_entry(&v).map(|(arg, _)| arg))
        .collect()
}

pub(crate) fn declared_commands(home: &Path, name: &str) -> Vec<String> {
    metadata(home, name)
        .ok()
        .and_then(|m| m["commands"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

pub fn owner_of_command(home: &Path, command: &str) -> Option<String> {
    let lock = load_lock(home).ok()?;
    let slash = if command.starts_with('/') {
        command.to_string()
    } else {
        format!("/{command}")
    };
    let bare = slash.trim_start_matches('/');
    lock.plugins.iter().find_map(|(name, entry)| {
        if !entry.enabled || entry.argv.is_empty() {
            return None;
        }
        let claims = declared_commands(home, name)
            .iter()
            .any(|c| c == &slash || c == bare)
            || declared_subcommands(home, name).iter().any(|c| c == bare);
        claims.then(|| name.clone())
    })
}

pub(crate) fn command_description(home: &Path, name: &str, command: &str) -> Option<String> {
    description_in(&metadata(home, name).ok()?, command)
}

pub(crate) fn plugin_description(home: &Path, name: &str) -> Option<String> {
    blurb(&metadata(home, name).ok()?)
}

fn blurb(manifest: &serde_json::Value) -> Option<String> {
    manifest["description"]
        .as_str()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

fn description_in(manifest: &serde_json::Value, command: &str) -> Option<String> {
    let map = manifest["command_descriptions"].as_object()?;
    let bare = command.trim_start_matches('/');
    map.get(&format!("/{bare}"))
        .or_else(|| map.get(bare))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

fn metadata(home: &Path, name: &str) -> anyhow::Result<serde_json::Value> {
    validate_name(name)?;
    let path = home.join("plugins").join(format!("{name}-manifest.json"));
    Ok(serde_json::from_str(&gray_core::paths::read_text(&path)?)?)
}

fn user_home_lock(home: &Path) -> Option<(PathBuf, LockFile)> {
    let user = gray_core::paths::gray_user_home()
        .filter(|u| crate::providers::registry::differs(home, u))?;
    let lock = load_lock(&user).ok()?;
    Some((user, lock))
}

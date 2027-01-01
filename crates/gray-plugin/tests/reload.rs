//! Reloads that overlap, are interrupted or are asked for by the person.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gray_core::agent::{PluginReload, PluginState, ToolExecutor};
use gray_plugin::LiveRegistry;
use gray_plugin::builder::{active_plugins, spawn_outcomes};
use serde_json::json;

/// The Gray home is one for the whole process.
static HOME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn use_home(home: &Path) {
    // SAFETY: each test holds `HOME`, and nothing else here reads the environment.
    unsafe {
        std::env::set_var("GRAY_HOME", home);
        std::env::set_var("GRAY_USER_HOME", home);
    }
    std::fs::create_dir_all(home.join("plugins")).unwrap();
}

/// Answers every request with its manifest, which allows every command.
fn write_plugin(path: &Path, version: &str, hooks: &[&str], on_start: &str) {
    let manifest = json!({"name": "mine", "version": version, "protocol": "1.0",
        "tools": [{"name": version, "description": "x", "parameters": {}}], "hooks": hooks});
    let script = format!(
        r#"#!/bin/sh
{on_start}
while IFS= read -r line; do
  case "$line" in *plugin/shutdown*) exit ;; esac
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -n "$id" ] && echo "{{\"id\":$id,\"result\":"'{manifest}'"}}"
done
"#
    );
    let new = path.with_extension("new");
    std::fs::write(&new, script).unwrap();
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(new, path).unwrap();
}

fn write_lock(home: &Path, plugin: &Path, enabled: bool) {
    let lock = json!({"schema": 1, "plugins": {"mine": {"argv": [plugin], "enabled": enabled}}});
    std::fs::write(home.join("plugins/lock.json"), lock.to_string()).unwrap();
}

async fn registry(home: &Path) -> LiveRegistry {
    let (plugins, _) = active_plugins("none.yml", None, false).await.unwrap();
    LiveRegistry::new(plugins, home, "chat", Some(None))
}

fn tools(registry: &LiveRegistry) -> Vec<String> {
    let defs = registry.live_defs().unwrap();
    defs.into_iter().map(|d| d.name).collect()
}

fn states(reload: Option<PluginReload>) -> Vec<PluginState> {
    let changes = reload.map(|r| r.changes).unwrap_or_default();
    changes.into_iter().map(|c| c.state).collect()
}

fn temp() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    use_home(home.path());
    let plugin = home.path().join("gray-mine");
    (home, plugin)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_reload_does_not_lose_the_plugin() {
    let _home = HOME.lock().await;
    let (home, plugin) = temp();
    let registry = registry(home.path()).await;

    write_plugin(&plugin, "v1", &[], "sleep 0.5");
    write_lock(home.path(), &plugin, true);
    let first = tokio::time::timeout(Duration::from_millis(100), registry.reload_plugins(false));
    assert!(first.await.is_err(), "still starting");

    let reload = registry.reload_plugins(true).await.unwrap();
    assert_eq!(reload.hooks.len(), 1, "the agent gets what it missed");
    assert!(reload.changes.iter().any(|c| c.name == "mine"));
    assert_eq!(tools(&registry), ["bash", "v1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_person_turns_off_a_guard() {
    let _home = HOME.lock().await;
    let (home, plugin) = temp();
    write_plugin(&plugin, "v1", &["tool/before"], "");
    write_lock(home.path(), &plugin, true);
    let registry = registry(home.path()).await;

    write_lock(home.path(), &plugin, false);
    assert_eq!(
        states(registry.reload_plugins(false).await),
        [PluginState::Held]
    );
    assert!(registry.reload_plugins(false).await.is_none(), "said once");
    assert_eq!(tools(&registry), ["bash", "v1"], "it still runs");

    assert_eq!(
        states(registry.reload_plugins(true).await),
        [PluginState::Stopped]
    );
    assert_eq!(tools(&registry), ["bash"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_replaced_during_the_start_is_picked_up_next() {
    let _home = HOME.lock().await;
    let (home, plugin) = temp();
    let registry = registry(home.path()).await;
    write_plugin(&plugin, "v1", &[], "sleep 0.5");
    write_lock(home.path(), &plugin, true);

    let swap = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        write_plugin(&plugin, "v2", &[], "");
    };
    let (first, ()) = tokio::join!(registry.reload_plugins(false), swap);
    assert_eq!(states(first).len(), 1);
    assert_eq!(tools(&registry), ["bash", "v1"]);
    registry.reload_plugins(false).await;
    assert_eq!(tools(&registry), ["bash", "v2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn going_back_to_the_running_version_clears_the_failure() {
    let _home = HOME.lock().await;
    let (home, plugin) = temp();
    write_plugin(&plugin, "v1", &[], "");
    write_lock(home.path(), &plugin, true);
    let registry = registry(home.path()).await;
    let error = || spawn_outcomes().unwrap()[0].error.clone();

    let broken = home.path().join("broken");
    write_plugin(&broken, "v2", &[], "exit 1");
    write_lock(home.path(), &broken, true);
    let failed = states(registry.reload_plugins(false).await);
    assert!(
        matches!(failed[..], [PluginState::Failed { kept: true, .. }]),
        "{failed:?}"
    );
    assert!(error().is_some());

    write_lock(home.path(), &plugin, true);
    assert!(registry.reload_plugins(false).await.is_none());
    assert_eq!(error(), None);
    assert_eq!(tools(&registry), ["bash", "v1"]);
}

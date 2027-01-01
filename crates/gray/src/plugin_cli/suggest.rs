use super::*;

pub(super) fn number_variant(name: &str) -> Option<String> {
    match name.strip_suffix('s') {
        Some(stripped) if !stripped.is_empty() => Some(stripped.to_string()),
        Some(_) => None,
        None => Some(format!("{name}s")),
    }
}

pub(super) fn command_suggestion(home: &Path, lock: &LockFile, typed: &str) -> Option<String> {
    use clap::CommandFactory;
    let mut names: std::collections::BTreeSet<String> = lock.plugins.keys().cloned().collect();
    for sub in crate::Cli::command().get_subcommands() {
        names.insert(sub.get_name().to_string());
        names.extend(sub.get_all_aliases().map(str::to_string));
    }
    for owner in lock.plugins.keys() {
        if let Ok(m) = metadata(home, owner) {
            names.extend(
                m["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                    .map(|c| c.trim_start_matches('/').to_string()),
            );
        }
    }
    let mut scored: Vec<(String, f64)> = names
        .into_iter()
        .map(|n| {
            let s = jaro_winkler(typed, &n);
            (n, s)
        })
        .filter(|(n, s)| *s >= 0.87 && n != typed)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut it = scored.into_iter().take(3).map(|(n, _)| format!("'{n}'"));
    let first = it.next()?;
    let rest: Vec<String> = it.collect();
    Some(if rest.is_empty() {
        first
    } else {
        format!("{}, {}", first, rest.join(", "))
    })
}

pub(super) fn not_installed_message(home: &Path, name: &str) -> String {
    let names: Vec<String> = load_lock(home)
        .map(|l| l.plugins.keys().cloned().collect())
        .unwrap_or_default();
    if names.is_empty() {
        return format!("not installed: {name} (no plugins installed)");
    }
    let mut scored: Vec<(String, f64)> = names
        .iter()
        .map(|n| (n.clone(), jaro_winkler(name, n)))
        .filter(|(n, s)| *s >= 0.87 && n != name)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let near: Vec<String> = scored
        .into_iter()
        .take(3)
        .map(|(n, _)| format!("'{n}'"))
        .collect();
    if near.is_empty() {
        format!("not installed: {name} (installed: {})", names.join(", "))
    } else {
        format!("not installed: {name} — did you mean {}?", near.join(", "))
    }
}

pub(super) fn installed_name(lock: &LockFile, name: &str) -> String {
    if lock.plugins.contains_key(name) {
        return name.to_string();
    }
    let canonical = gray_pkg::ops::canonical_name(name);
    if canonical.as_ref() != name && lock.plugins.contains_key(canonical.as_ref()) {
        return canonical.into_owned();
    }
    name.to_string()
}

pub(super) fn ensure_installed(home: &Path, name: &str) -> anyhow::Result<()> {
    if name == "all" {
        return Ok(());
    }
    let lock = load_lock(home)?;
    let canonical = gray_pkg::ops::canonical_name(name);
    anyhow::ensure!(
        lock.plugins.contains_key(name) || lock.plugins.contains_key(canonical.as_ref()),
        "{}",
        not_installed_message(home, name)
    );
    Ok(())
}

#[derive(Debug)]
pub struct MissingPlugin {
    pub command: String,
    pub plugin: String,
}

impl std::fmt::Display for MissingPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`gray {}` needs the {} plugin, which is not installed: gray install plugin {}",
            self.command, self.plugin, self.plugin
        )
    }
}

impl std::error::Error for MissingPlugin {}

pub fn missing_plugin_for(error: anyhow::Error, command: &str) -> anyhow::Error {
    match error.downcast_ref::<MissingPlugin>() {
        Some(m) => MissingPlugin {
            command: command.to_string(),
            plugin: m.plugin.clone(),
        }
        .into(),
        None => error,
    }
}

pub(super) fn cli_plugin(name: &str) -> bool {
    matches!(name, "gateway")
}

pub(super) fn removed_builtin(name: &str) -> Option<&'static str> {
    match name {
        "view" => Some(
            "`gray view` was removed — `cat <path>` as the whole bash command \
             attaches the media to the turn",
        ),
        "login" | "whoami" | "logout" | "cloud" | "maker" => Some(
            "this moved to the account plugin — install or update it with: gray plugin install account",
        ),
        "cron" => Some(
            "this moved to the gateway plugin — install or update it with: gray plugin install gateway",
        ),
        _ => None,
    }
}

pub(super) async fn index_owner_hint(name: &str) -> Option<String> {
    let client = gray_pkg::fetch::client().ok()?;
    let index = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        gray_pkg::index::fetch_index(&client),
    )
    .await
    .ok()?
    .ok()?;
    index
        .plugins
        .iter()
        .find(|(owner, e)| {
            e.trusted()
                && (owner.as_str() == name
                    || e.commands
                        .iter()
                        .any(|c| c.trim_start_matches('/') == name))
        })
        .map(|(owner, _)| {
            format!(
                "'{name}' is provided by the {owner} plugin — install it with: gray install plugin {owner}"
            )
        })
}

pub(super) fn owners_for_command(
    home: &Path,
    name: &str,
    lock: &LockFile,
    global_only: bool,
) -> Vec<(PathBuf, String, LockEntry)> {
    lock.plugins
        .iter()
        .filter(|(_, entry)| !global_only || entry.global)
        .filter(|(owner, entry)| {
            entry.cli_argv.is_some()
                && metadata(home, owner)
                    .ok()
                    .and_then(|m| m["commands"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .any(|v| {
                        v.as_str()
                            .is_some_and(|cmd| cmd.trim_start_matches('/') == name)
                    })
        })
        .map(|(owner, entry)| (home.to_path_buf(), owner.clone(), entry.clone()))
        .collect()
}

pub(super) fn command_conflict_note<'a>(
    name: &str,
    claimers: impl Iterator<Item = &'a str>,
) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let owners = claimers.filter(|o| seen.insert(*o)).collect::<Vec<_>>();
    if owners.len() < 2 {
        return None;
    }
    Some(format!(
        "'{name}' is claimed by multiple plugins ({}) — using {}",
        owners.join(", "),
        owners[0]
    ))
}

pub(super) fn disabled_hint(
    home: &Path,
    entry_home: &Path,
    project: Option<&LockFile>,
    name: &str,
) -> String {
    if project
        .and_then(|p| p.plugins.get(name))
        .is_some_and(|e| !e.enabled)
    {
        return "remove the disable from this project's .gray/plugins.json".to_string();
    }
    if crate::providers::registry::differs(home, entry_home) {
        return format!(
            "the flag lives in {} — re-enable with: GRAY_HOME={} gray plugin enable {name}",
            entry_home.display(),
            entry_home.display()
        );
    }
    format!("re-enable with: gray plugin enable {name}")
}

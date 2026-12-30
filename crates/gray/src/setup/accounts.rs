use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde_json::{Value, json};

use super::catalog::{AuthEntry, PluginAuthPool};
use super::logins::{
    CMD_TIMEOUT, LIST_TIMEOUT, Logins, USAGE_TIMEOUT, cli_argvs, iso_epoch, run, run_json,
    vault_mutate,
};
use crate::providers::{InstalledProvider, ProviderRegistry};
use crate::usage_cache;

const STRATEGIES: [&str; 3] = ["auto", "fill_first", "least_used"];

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

fn cached(provider: &str, account: &str, serving: bool) -> (Vec<Value>, Option<i64>) {
    let now = usage_cache::now();
    let rows = usage_cache::for_row(provider, Some(account), serving);
    let checked = rows.iter().map(|w| w.seen_at).max();
    let windows = rows
        .iter()
        .filter_map(|w| {
            let lapsed = w.resets_at.is_some_and(|at| at <= now);
            let used = match lapsed {
                true => 0.0,
                false => w.last_seen_pct.or(w.limit.map(|_| 100.0))?,
            };
            Some(json!({
                "id": w.window,
                "label": w.label.as_deref().unwrap_or(&w.window),
                "used_percent": used,
                "resets_at": w.resets_at.filter(|_| !lapsed),
            }))
        })
        .collect();
    (windows, checked)
}

fn live(card: &Value) -> Vec<Value> {
    card["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| {
            let id = text(&w["id"]).or_else(|| text(&w["label"]))?;
            Some(json!({
                "id": id,
                "label": text(&w["label"]).unwrap_or(id),
                "used_percent": w["used_percent"].as_f64()?,
                "resets_at": text(&w["resets_at"]).and_then(iso_epoch),
            }))
        })
        .collect()
}

fn account(provider: &str, row: &Value, serving: bool, usage: Option<&Value>) -> Option<Value> {
    let label = text(&row["label"])?;
    let (mut windows, mut checked) = cached(provider, label, serving);
    let mut plan = None;
    let mut failed = None;
    if let Some(found) = usage {
        let card = &found["usage"];
        plan = text(&card["plan"]).map(str::to_string);
        let fresh = live(card);
        if !fresh.is_empty() {
            windows = fresh;
            checked = text(&card["checked_at"])
                .and_then(iso_epoch)
                .or_else(|| Some(usage_cache::now()));
        }
        failed = text(&found["error"]);
    }
    let limits: Vec<Value> = match serving {
        true => usage_cache::free_limits(provider)
            .into_iter()
            .map(|(label, at)| json!({"label": label, "resets_at": at}))
            .collect(),
        false => Vec::new(),
    };
    let cooling = row["cooling"] == true;
    let partly_cooling = row["cooldowns"].as_object().is_some_and(|c| !c.is_empty());
    let spent = windows
        .iter()
        .any(|w| w["used_percent"].as_f64().is_some_and(|used| used >= 90.));
    let known = !cooling && partly_cooling && spent;
    let error = failed.or_else(|| text(&row["last_error"]).filter(|_| !known));
    let now = usage_cache::now();
    let until = row["cooldown_until"]
        .as_i64()
        .or_else(|| text(&row["cooldown_until"]).and_then(iso_epoch))
        .or_else(|| row["health"]["until"].as_i64())
        .filter(|at| *at > now);
    Some(json!({
        "label": label,
        "email": text(&row["email"]),
        "org": text(&row["org"]),
        "plan": plan,
        "serving": serving,
        "pinned": row["pinned"] == true,
        "cooling": cooling,
        "partly_cooling": partly_cooling,
        "cooling_until": until,
        "signed_out": row["health"]["state"] == "signed_out",
        "error": error,
        "windows": windows,
        "limits": limits,
        "checked_at": checked,
    }))
}

fn from_cli(
    installed: &InstalledProvider,
    argv: &[String],
    fresh: bool,
    known: bool,
) -> Option<Value> {
    let head = json!({
        "id": installed.plugin,
        "provider": installed.provider_id(),
        "name": installed.provider.name,
        "add": true,
    });
    let usage = fresh.then(|| run_json(argv, &["account", "usage", "--json"], USAGE_TIMEOUT));
    if matches!(&usage, Some(Err(e)) if e.starts_with("bad account json")) {
        return None;
    }
    let doc = match run_json(argv, &["account", "list", "--json"], LIST_TIMEOUT) {
        Ok(doc) if doc["accounts"].is_array() => doc,
        Err(e) if e == "timed out" && known => {
            let mut out = head;
            out["error"] = json!("The plugin did not answer");
            out["accounts"] = json!([]);
            return Some(out);
        }
        _ => return None,
    };
    let key = text(&doc["provider"])
        .or_else(|| text(&doc["plugin"]))
        .unwrap_or(&installed.plugin);
    usage_cache::record_health(key, &doc["accounts"]);
    let mut out = head;
    let usage = match usage {
        Some(Ok(said)) => {
            let key = text(&said["provider"])
                .or_else(|| text(&said["plugin"]))
                .unwrap_or(key);
            usage_cache::record_usage(key, &said["accounts"]);
            said
        }
        Some(Err(e)) => {
            out["error"] = json!(e);
            Value::Null
        }
        None => Value::Null,
    };
    let serving = Logins::serving(&doc);
    let rows = doc["accounts"].as_array().into_iter().flatten();
    let accounts: Vec<Value> = rows
        .filter_map(|row| {
            let label = text(&row["label"])?;
            let used = usage["accounts"].as_array().into_iter().flatten();
            let used = used.into_iter().find(|u| u["label"] == label);
            account(key, row, serving.as_deref() == Some(label), used)
        })
        .collect();
    out["pinned"] = json!(accounts.iter().any(|a| a["pinned"] == true));
    out["strategy"] = json!(text(&doc["strategy"]));
    out["strategies"] = doc["strategies"].clone();
    out["ambient"] = json!(doc["ambient"] == true);
    out["per_chat"] = json!(doc["per_chat"] == true);
    out["accounts"] = json!(accounts);
    Some(out)
}

pub(crate) fn any_free(provider: &str) -> Option<bool> {
    let plugin = provider.split(':').next()?;
    let found = read(false, Some(plugin)).ok()?;
    let row = found
        .iter()
        .find(|p| p["provider"] == provider && p["add"] == true)?;
    let accounts = row["accounts"].as_array().filter(|a| !a.is_empty())?;
    Some(
        accounts.iter().any(|a| {
            a["cooling"] != true && a["partly_cooling"] != true && a["signed_out"] != true
        }),
    )
}

fn from_vault(installed: &InstalledProvider, pool: &PluginAuthPool) -> Value {
    let pinned = pool.selected.as_deref();
    let serving = pinned.or_else(|| pool.accounts.first().map(|a| a.label.as_str()));
    let accounts: Vec<Value> = pool
        .accounts
        .iter()
        .filter_map(|a| {
            let row = json!({
                "label": a.label,
                "email": a.email,
                "pinned": pinned == Some(a.label.as_str()),
            });
            account(
                &installed.provider_id(),
                &row,
                serving == Some(&a.label),
                None,
            )
        })
        .collect();
    json!({
        "id": installed.auth_ref(),
        "provider": installed.provider_id(),
        "name": installed.provider.name,
        "add": false,
        "pinned": pinned.is_some(),
        "strategy": pool.strategy,
        "ambient": false,
        "per_chat": true,
        "accounts": accounts,
    })
}

fn vault(home: &Path) -> BTreeMap<String, PluginAuthPool> {
    crate::auth::CredentialStore::new(home.join("auth.json"))
        .load()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| match v {
            AuthEntry::PluginPool(pool) => Some((k, pool)),
            _ => None,
        })
        .collect()
}

pub(crate) fn read(fresh: bool, only: Option<&str>) -> Result<Vec<Value>, String> {
    let home = super::catalog::gray_home().map_err(|e| e.to_string())?;
    let argvs: HashMap<String, Vec<String>> = cli_argvs();
    let pools = vault(&home);
    let known: BTreeSet<String> = usage_cache::load()
        .into_iter()
        .map(|w| w.provider)
        .collect();
    let mut seen = BTreeSet::new();
    let installed: Vec<InstalledProvider> = ProviderRegistry::load_cached(&home)
        .installed()
        .into_iter()
        .filter(|i| seen.insert(i.plugin.clone()))
        .filter(|i| only.is_none_or(|id| id == i.plugin || id == i.auth_ref()))
        .collect();
    Ok(std::thread::scope(|scope| {
        let asked: Vec<_> = installed
            .iter()
            .map(|i| {
                let argv = argvs.get(&i.plugin);
                let pool = pools.get(&i.auth_ref());
                let tracked =
                    only.is_some() || known.contains(&i.provider.id) || known.contains(&i.plugin);
                scope.spawn(move || {
                    argv.and_then(|argv| from_cli(i, argv, fresh, tracked))
                        .or_else(|| pool.map(|pool| from_vault(i, pool)))
                })
            })
            .collect();
        asked
            .into_iter()
            .filter_map(|t| t.join().ok().flatten())
            .collect()
    }))
}

pub(crate) fn change(id: &str, action: &str, value: Option<&str>) -> Result<Vec<Value>, String> {
    apply(id, action, value)?;
    let rows = read(false, Some(id))?;
    let row = rows.first().unwrap_or(&Value::Null);
    let has = |key: &str| {
        let mut accounts = row["accounts"].as_array().into_iter().flatten();
        accounts.any(|a| a["label"].as_str() == value && (key == "label" || a[key] == true))
    };
    let done = match action {
        "use" => has("pinned"),
        "auto" => row["pinned"] == false,
        "strategy" => row["strategy"].as_str() == value,
        _ => row["accounts"].is_array() && !has("label"),
    };
    match done {
        true => Ok(rows),
        false => Err(format!(
            "{} did not make this change. Update its plugin.",
            row["name"].as_str().unwrap_or(id)
        )),
    }
}

fn apply(id: &str, action: &str, value: Option<&str>) -> Result<(), String> {
    let named = || {
        value
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| format!("{action} needs a label"))
    };
    let next = match action {
        "use" | "remove" => named()?,
        "auto" => "--clear",
        "strategy" => value
            .filter(|v| STRATEGIES.contains(v))
            .ok_or_else(|| format!("strategy is one of {}", STRATEGIES.join(", ")))?,
        _ => return Err(format!("unknown account action {action:?}")),
    };
    if let Some(argv) = cli_argvs().get(id) {
        let verb = if action == "auto" { "use" } else { action };
        return run(argv, &["account", verb, next], CMD_TIMEOUT).map(|_| ());
    }
    vault_mutate(id, |pool| {
        if matches!(action, "use" | "remove") {
            anyhow::ensure!(
                pool.accounts.iter().any(|a| a.label == next),
                "no account {next:?}"
            );
        }
        match action {
            "use" => pool.selected = Some(next.to_string()),
            "auto" => pool.selected = None,
            "strategy" => pool.strategy = next.to_string(),
            _ => {
                pool.accounts.retain(|a| a.label != next);
                if pool.selected.as_deref() == Some(next) {
                    pool.selected = None;
                }
            }
        }
        Ok(())
    })
    .map_err(|e| e.to_string())
}

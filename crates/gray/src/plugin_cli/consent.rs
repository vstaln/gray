use super::*;

pub(super) fn provider_only_role_json(manifest: &serde_json::Value) -> Option<String> {
    let empty = |key: &str| {
        manifest
            .get(key)
            .and_then(serde_json::Value::as_array)
            .is_none_or(|items| items.is_empty())
    };
    let provider_only = manifest.get("protocol").and_then(Value::as_str) == Some("1.2")
        && manifest
            .get("providers")
            .and_then(Value::as_array)
            .is_some_and(|providers| !providers.is_empty())
        && empty("tools")
        && empty("commands")
        && empty("hooks");
    provider_only.then(|| "provider_only".to_string())
}

pub(super) fn interactive() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

pub(super) fn confirm(prompt: &str) -> anyhow::Result<bool> {
    use std::io::Write as _;
    print!("{prompt}");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line)? == 0 {
        return Ok(false);
    }
    let answer = line.trim().to_ascii_lowercase();
    Ok(answer == "y" || answer == "yes")
}

pub(super) async fn consent_capabilities(
    name: &str,
    declared: &[String],
    gate: TrustGate,
) -> (Vec<String>, Option<String>, Vec<String>) {
    if declared.is_empty() {
        return (Vec::new(), None, Vec::new());
    }
    let hash = gray_plugin::capabilities::consent_hash(declared);
    let mut lines = vec![format!(
        "'{name}' declares {} capability(ies):",
        declared.len()
    )];
    for id in declared {
        let what = gray_plugin::capabilities::spec(id)
            .map(|s| s.description)
            .unwrap_or("(unknown to this build)");
        lines.push(format!("  - {id}: {what}"));
    }
    if matches!(gate, TrustGate::Lines) {
        lines.push(format!(
            "  not granted (deferred). Grant later: gray plugin capabilities {name} --all"
        ));
        return (Vec::new(), Some(hash), lines);
    }
    if matches!(gate, TrustGate::Consent) {
        let reply = crate::ask::handle_ask(serde_json::json!({
            "questions": [{
                "id": "capabilities",
                "header": "Plugin",
                "question": format!("Grant {} capability(ies) to '{name}'?", declared.len()),
                "detail": lines[1..].join("\n"),
                "options": [
                    {"label": "Grant", "description": "let the plugin use them"},
                    {"label": "Not now", "description": format!("grant later with: gray plugin capabilities {name} --all")}
                ],
                "no_other": true
            }]
        }))
        .await;
        let granted = reply["answers"]["capabilities"]["answers"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("Grant")));
        lines.push(if granted {
            "  granted".to_string()
        } else {
            format!("  not granted; grant later with: gray plugin capabilities {name} --all")
        });
        return (
            if granted {
                declared.to_vec()
            } else {
                Vec::new()
            },
            Some(hash),
            lines,
        );
    }
    for line in &lines {
        println!("{line}");
    }
    if matches!(gate, TrustGate::Quiet) {
        println!("  granted (--yes)");
        return (declared.to_vec(), Some(hash), Vec::new());
    }
    if !interactive() {
        println!(
            "  not granted (non-interactive session). Grant later: gray plugin capabilities {name} --all"
        );
        return (Vec::new(), Some(hash), Vec::new());
    }
    let granted = confirm("Grant these to this plugin? [y/N] ").unwrap_or(false);
    if granted {
        println!("  granted");
        (declared.to_vec(), Some(hash), Vec::new())
    } else {
        println!("  not granted; the plugin will run without them");
        (Vec::new(), Some(hash), Vec::new())
    }
}

pub fn print_capabilities(only: Option<&str>) -> anyhow::Result<()> {
    let home = home()?;

    let rows = list_managed(&home)?;
    let mut shown = 0usize;
    for row in &rows {
        if let Some(want) = only
            && row.name != want
        {
            continue;
        }
        shown += 1;
        let entry = &row.entry;
        let declared = metadata(&home, &row.name)
            .ok()
            .and_then(|m| {
                m["capabilities"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        let (granted, hash) = (
            declared
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            entry.capabilities_hash.clone(),
        );
        println!(
            "{} ({}, {})",
            row.name, row.entry.ecosystem, row.entry.version
        );
        if declared.is_empty() {
            println!("  declares: none");
        } else {
            for id in &declared {
                let mark = if granted.contains(id) {
                    "granted"
                } else {
                    "not granted"
                };
                println!("  - {id}: {mark}");
            }
        }
        match hash {
            None if !declared.is_empty() => println!(
                "  consent: never asked (grandfathered). Grant: gray plugin capabilities {} --all",
                row.name
            ),
            Some(h) => {
                let drift = gray_plugin::capabilities::needs_reconsent(entry, &declared);
                if drift {
                    println!(
                        "  consent: hash {h} no longer matches the manifest — re-run `gray plugin update {}`",
                        row.name
                    );
                }
            }
            _ => {}
        }
    }
    if shown == 0 {
        if let Some(want) = only {
            anyhow::bail!("no plugin named '{want}'");
        }
        println!("no plugins installed");
    }
    Ok(())
}

pub(crate) fn grant_capability(home: &Path, name: &str, capability: &str) -> anyhow::Result<bool> {
    let declared = gray_plugin::capabilities::parse_declared(
        &metadata(home, name)
            .context("no cached manifest — is the plugin installed?")?
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    if !declared.iter().any(|d| d == capability) {
        return Ok(false);
    }
    let _guard = gray_pkg::ops::hold_registry_lock_in(&home.join("plugins"))?;
    let mut lock = load_lock(home)?;
    let entry = lock
        .plugins
        .get_mut(name)
        .with_context(|| format!("no plugin named '{name}'"))?;
    if entry.granted_capabilities.iter().any(|g| g == capability) {
        return Ok(false);
    }
    entry.granted_capabilities.push(capability.to_string());
    entry.capabilities_hash = Some(gray_plugin::capabilities::consent_hash(&declared));
    lock.save(&gray_plugin::lock::lock_path(home))?;
    crate::providers::ProviderRegistry::refresh(home)?;
    Ok(true)
}

pub fn grant_all_capabilities(name: &str) -> anyhow::Result<()> {
    let home = home()?;
    let declared = gray_plugin::capabilities::parse_declared(
        &metadata(&home, name)
            .context("no cached manifest — is the plugin installed?")?
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    anyhow::ensure!(
        !declared.is_empty(),
        "'{name}' declares no capabilities — nothing to grant"
    );
    let _guard = gray_pkg::ops::hold_registry_lock_in(&home.join("plugins"))?;
    let mut lock = load_lock(&home)?;
    let entry = lock
        .plugins
        .get_mut(name)
        .with_context(|| format!("no plugin named '{name}'"))?;
    entry.granted_capabilities = declared.clone();
    entry.capabilities_hash = Some(gray_plugin::capabilities::consent_hash(&declared));
    lock.save(&gray_plugin::lock::lock_path(&home))?;
    crate::providers::ProviderRegistry::refresh(&home)?;
    println!("{name}: granted {}", declared.join(", "));
    Ok(())
}

use super::*;

async fn cli_manifest(binary: &Path) -> anyhow::Result<Option<Value>> {
    let launch = plugin_launch(&binary.to_string_lossy(), &["manifest".to_string()])?;
    let mut command = tokio::process::Command::new(&launch.program);
    command.args(&launch.args);
    if let Some((key, value)) = launch.path {
        command.env(key, value);
    }
    command.env("GRAY_HOME", gray_core::paths::gray_home_or_temp());
    let output = tokio::time::timeout(std::time::Duration::from_secs(10), command.output())
        .await
        .context("plugin manifest probe timed out")??;
    if !output.status.success() {
        return Ok(None);
    }
    match serde_json::from_slice::<Value>(&output.stdout)
        .ok()
        .filter(|m| m["name"].is_string())
    {
        Some(manifest) => Ok(Some(manifest)),
        None => anyhow::bail!("`{} manifest` printed no plugin manifest", binary.display()),
    }
}

pub(crate) fn refresh_manifest(home: &Path, name: &str) {
    let argv = load_lock(home)
        .ok()
        .and_then(|lock| lock.plugins.get(name)?.cli_argv.clone());
    let Some(binary) = argv.and_then(|argv| argv.into_iter().next()) else {
        return;
    };
    let manifest = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?
            .block_on(cli_manifest(Path::new(&binary)))
            .ok()?
    })
    .join()
    .ok()
    .flatten();
    let Some(manifest) = manifest.filter(|m| m["name"] == name) else {
        return;
    };
    let path = gray_plugin::lazy::manifest_path(&home.join("plugins"), name);
    if let Err(e) = gray_plugin::lazy::persist_manifest(&path, &manifest) {
        log::debug!("could not refresh the manifest of {name:?}: {e}");
    }
}

pub async fn register_native(
    home: &Path,
    expected: Option<&str>,
    binary: &Path,
    force: bool,
) -> anyhow::Result<String> {
    Ok(
        register_native_gated(home, expected, binary, force, TrustGate::Ask)
            .await?
            .pop()
            .unwrap_or_default(),
    )
}

pub(super) async fn register_native_gated(
    home: &Path,
    expected: Option<&str>,
    binary: &Path,
    force: bool,
    gate: TrustGate,
) -> anyhow::Result<Vec<String>> {
    let binary = std::fs::canonicalize(binary)?;
    let cli_probe = cli_manifest(&binary).await.ok().flatten();
    let (manifest, wire_only) = match cli_probe {
        Some(m) => (m, false),
        None => {
            use gray_plugin::Plugin as _;
            let bin = binary.to_string_lossy().into_owned();
            let plugin = gray_plugin::SidecarPlugin::spawn(vec![bin]).await?;
            let manifest = serde_json::to_value(plugin.manifest())?;
            plugin.shutdown(std::time::Duration::from_secs(2)).await;
            (manifest, true)
        }
    };
    let name = match expected {
        Some(name) => {
            validate_name(name)?;
            anyhow::ensure!(
                manifest["name"].as_str() == Some(name),
                "manifest name does not match requested plugin"
            );
            name.to_string()
        }
        None => {
            let name = manifest["name"]
                .as_str()
                .context("plugin manifest has no name")?;
            validate_name(name)?;
            name.to_string()
        }
    };

    let mut lines = if binary.is_dir() {
        scan_or_block(binary.as_ref(), force, gate)?
    } else {
        Vec::new()
    };
    let declared = manifest["capabilities"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let (granted, capabilities_hash, consent_lines) =
        consent_capabilities(&name, &declared, gate).await;
    let runtime_role = provider_only_role_json(&manifest);
    std::fs::create_dir_all(home.join("plugins"))?;
    let _guard = gray_pkg::ops::hold_registry_lock_in(&home.join("plugins"))?;
    if manifest["widget"].as_bool() == Some(true) && !wire_only {
        let path = home.join("plugins/widgets.json");
        if path.exists() {
            let old: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
            anyhow::ensure!(
                old["name"].as_str() == Some(name.as_str()),
                "another plugin owns the widget slot"
            );
        }
    }
    let mut lock = load_lock(home)?;
    lock.plugins.insert(
        name.clone(),
        LockEntry {
            runtime_role,
            ecosystem: "gray-native".into(),
            version: manifest["version"].as_str().unwrap_or("unknown").into(),
            hash: String::new(),
            source: binary.to_string_lossy().into_owned(),

            argv: std::iter::once(binary.to_string_lossy().into_owned())
                .chain(
                    manifest["sidecar_args"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(str::to_string)),
                )
                .collect(),
            cli_argv: (!wire_only).then(|| vec![binary.to_string_lossy().into_owned()]),
            adapter_version: manifest["protocol"].as_str().unwrap_or("1").to_string(),
            installed_at: gray_core::time::now_secs().to_string(),
            scope: "user".into(),
            enabled: true,
            global: lock.plugins.get(&name).is_some_and(|e| e.global),
            removed: false,
            granted_capabilities: granted.clone(),
            capabilities_hash,
            extra: lock
                .plugins
                .get(&name)
                .map(|e| e.extra.clone())
                .unwrap_or_default(),
        },
    );

    gray_plugin::lazy::persist_manifest(
        &gray_plugin::lazy::manifest_path(&home.join("plugins"), &name),
        &manifest,
    )?;
    lock.save(&gray_plugin::lock::lock_path(home))?;
    if !(manifest["widget"].as_bool() == Some(true) && !wire_only) {
        let widgets = home.join("plugins/widgets.json");
        if let Ok(raw) = std::fs::read(&widgets)
            && serde_json::from_slice::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v["name"].as_str().map(str::to_string))
                == Some(name.clone())
        {
            let _ = std::fs::remove_file(&widgets);
        }
    }

    crate::providers::ProviderRegistry::refresh(home)?;
    if manifest["widget"].as_bool() == Some(true) && !wire_only {
        let mut tmp = tempfile::NamedTempFile::new_in(home.join("plugins"))?;
        use std::io::Write;
        writeln!(
            tmp,
            "{}",
            serde_json::json!({"name":name,"argv":[binary,"widget"]})
        )?;
        tmp.persist(home.join("plugins/widgets.json"))?;
    }
    lines.push(if wire_only {
        format!("Registered '{name}' from {}", binary.display())
    } else {
        format!(
            "Registered '{name}' from {}. Run: gray {name} --help",
            binary.display()
        )
    });
    lines.extend(consent_lines);
    Ok(lines)
}

pub(crate) async fn adopt_cli(
    home: &Path,
    name: &str,
    dir: &Path,
    description: Option<&str>,
) -> anyhow::Result<bool> {
    validate_name(name)?;
    let exe = gray_plugin::builder::resolve_argv(dir)
        .ok()
        .and_then(|argv| argv.into_iter().next());
    let manifest = match exe.as_deref() {
        Some(exe) => cli_manifest(Path::new(exe)).await?,
        None => None,
    };
    let plugins = home.join("plugins");
    let _guard = gray_pkg::ops::hold_registry_lock_in(&plugins)?;
    let lock_path = gray_plugin::lock::lock_path(home);
    let mut lock = load_lock(home)?;
    let Some(entry) = lock.plugins.get_mut(name) else {
        return Ok(false);
    };
    match manifest {
        Some(mut manifest) => {
            let exe = exe.expect("a manifest implies an executable");
            if blurb(&manifest).is_none()
                && let Some(description) = description
            {
                manifest["description"] = Value::String(description.to_string());
            }

            entry.argv = std::iter::once(exe.clone())
                .chain(
                    manifest["sidecar_args"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(str::to_string)),
                )
                .collect();
            entry.cli_argv = Some(vec![exe]);

            gray_plugin::lazy::persist_manifest(
                &gray_plugin::lazy::manifest_path(&plugins, name),
                &manifest,
            )?;
            lock.save(&lock_path)?;

            crate::providers::ProviderRegistry::refresh(home)?;
            Ok(true)
        }
        None => {
            if !entry.hash.is_empty() && entry.cli_argv.take().is_some() {
                lock.save(&lock_path)?;
                crate::providers::ProviderRegistry::refresh(home)?;
            }
            Ok(false)
        }
    }
}

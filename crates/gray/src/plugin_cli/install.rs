use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrustGate {
    Ask,

    Quiet,

    Lines,

    Consent,
}

fn native_on_path(name: &str) -> Option<PathBuf> {
    let file = format!("gray-{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

async fn index_entry(name: &str) -> Option<gray_pkg::index::Entry> {
    let client = gray_pkg::fetch::client().ok()?;
    if let Ok(Ok(index)) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        gray_pkg::index::fetch_hub_index(&client),
    )
    .await
        && let Ok(entry) = gray_pkg::index::lookup(&index, name)
    {
        return Some(entry.clone());
    }
    let index = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        gray_pkg::index::fetch_index(&client),
    )
    .await
    .ok()?
    .ok()?;
    gray_pkg::index::lookup(&index, name).ok().cloned()
}

pub async fn install_spec_lines(
    home: &Path,
    spec: &str,
    force: bool,
) -> anyhow::Result<Vec<String>> {
    install_spec_gated(home, spec, force, TrustGate::Lines, None).await
}

fn alias_install_target(
    spec: &str,
    before: &BTreeSet<String>,
    explicit: bool,
) -> Option<(String, String, Vec<String>)> {
    if explicit {
        return None;
    }
    let gray_pkg::ops::NameOrUrl::Name(name) = gray_pkg::ops::parse_spec(spec) else {
        return None;
    };
    let bundle = gray_pkg::ops::canonical_name(&name).to_string();
    if bundle == name || before.contains(&bundle) {
        return None;
    }
    let mut wanted: Vec<String> = gray_pkg::ops::alias_part_names(&name)
        .into_iter()
        .map(|(_, part)| part.to_string())
        .collect();
    wanted.dedup();
    Some((name, bundle, wanted))
}

fn apply_alias_parts(
    home: &Path,
    bundle: &str,
    alias: &str,
    wanted: &[String],
) -> anyhow::Result<String> {
    let parts = parts_of(home, bundle);
    let on: Vec<&str> = parts
        .iter()
        .filter(|p| wanted.contains(&p.name))
        .map(|p| p.name.as_str())
        .collect();
    if on.is_empty() {
        return Ok(format!(
            "note: '{alias}' is now part of '{bundle}' — installing {bundle}"
        ));
    }
    let mut chosen = BTreeMap::new();
    for p in &parts {
        chosen.insert(p.name.clone(), on.contains(&p.name.as_str()));
    }
    write_parts(home, bundle, &parts, &chosen, false)?;
    Ok(format!(
        "note: '{alias}' is now part of '{bundle}': installed {bundle} with only {} turned on (gray plugin parts {bundle} to add more)",
        on.join(", ")
    ))
}

async fn install_spec_gated(
    home: &Path,
    spec: &str,
    force: bool,
    gate: TrustGate,
    parts: Option<Vec<String>>,
) -> anyhow::Result<Vec<String>> {
    gray_pkg::index::ensure_cached().await;
    let before: BTreeSet<String> = load_lock(home)
        .map(|l| l.plugins.into_keys().collect())
        .unwrap_or_default();
    let renamed_from = alias_install_target(spec, &before, parts.is_some());
    let mut lines = install_spec_body(home, spec, force, gate).await?;
    let Ok(after) = load_lock(home) else {
        return Ok(lines);
    };
    let mut wanted: Vec<String> = after
        .plugins
        .keys()
        .filter(|k| !before.contains(*k))
        .cloned()
        .collect();
    if wanted.is_empty()
        && let gray_pkg::ops::NameOrUrl::Name(name) = gray_pkg::ops::parse_spec(spec)
    {
        let canonical = gray_pkg::ops::canonical_name(&name).to_string();
        if after.plugins.contains_key(&canonical) {
            wanted.push(canonical);
        }
    }
    if let gray_pkg::ops::NameOrUrl::Name(name) = gray_pkg::ops::parse_spec(spec) {
        let canonical = gray_pkg::ops::canonical_name(&name);
        if wanted.iter().any(|w| w.as_str() == canonical.as_ref()) {
            wanted.retain(|w| w.as_str() == canonical.as_ref());
        }
    }
    let mut parts_failed: Option<String> = None;
    let mut note: Option<String> = None;
    for name in wanted {
        if !after.plugins.contains_key(&name) {
            continue;
        }
        let applied = match &renamed_from {
            Some((alias, bundle, only)) if *bundle == name => {
                match apply_alias_parts(home, &name, alias, only) {
                    Ok(line) => {
                        note = Some(line);
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
            _ => apply_parts_after_install(
                home,
                &name,
                parts.as_deref(),
                matches!(gate, TrustGate::Quiet),
            ),
        };
        if let Err(e) = applied {
            parts_failed.get_or_insert(format!("{e:#}"));
        }
    }
    if let Some(first) = parts_failed.into_iter().next() {
        for line in &lines {
            println!("{line}");
        }
        anyhow::bail!("{first}");
    }
    if let Some(line) = note {
        lines.insert(0, line);
    }
    Ok(lines)
}

async fn install_spec_body(
    home: &Path,
    spec: &str,
    force: bool,
    gate: TrustGate,
) -> anyhow::Result<Vec<String>> {
    if let Some(path) = std::env::var_os("GRAY_PLUGIN_PATH") {
        anyhow::ensure!(!path.is_empty(), "GRAY_PLUGIN_PATH is set but empty");
        return register_native_gated(home, Some(spec), Path::new(&path), force, gate).await;
    }
    let path = Path::new(spec);

    let path_like = path.is_absolute()
        || spec.starts_with('.')
        || spec.contains(std::path::MAIN_SEPARATOR)
        || spec.contains('/');
    if path_like && path.exists() {
        return register_native_gated(home, None, path, force, gate).await;
    }
    if validate_name(spec).is_ok()
        && let Some(candidate) = native_on_path(spec)
        && index_entry(spec).await.is_none()
    {
        return register_native_gated(home, Some(spec), &candidate, force, gate).await;
    }
    let mut parsed = gray_pkg::ops::parse_spec(spec);
    let mut lines = Vec::new();
    if let gray_pkg::ops::NameOrUrl::Name(ref mut name) = parsed {
        let canonical = gray_pkg::ops::canonical_name(name).into_owned();
        if canonical != *name {
            let installed = load_lock(home)
                .map(|l| l.plugins.contains_key(&canonical))
                .unwrap_or(false);
            if installed && let Some((bundle, part)) = gray_pkg::ops::part_of(name) {
                let line = toggle_part(home, &bundle, &part, true)?;
                let line = match load_lock(home) {
                    Ok(lock) => disabled_bundle_note(&lock, &bundle, line),
                    Err(_) => line,
                };
                for l in line.lines() {
                    lines.push(l.to_string());
                }
                lines.push(format!("{bundle} is already installed — no reinstall"));
                return Ok(lines);
            }
            if installed && let Some((bundle, _)) = gray_pkg::ops::alias_parts(name) {
                lines.push(multi_part_note(name, &bundle, true));
                lines.push(format!("{bundle} is already installed — no reinstall"));
                return Ok(lines);
            }
            *name = canonical;
        }
    }

    let (name, unverified) = match &parsed {
        gray_pkg::ops::NameOrUrl::Name(name) => {
            let entry = index_entry(name).await;
            (name, entry.is_some_and(|entry| !entry.trusted()))
        }
        gray_pkg::ops::NameOrUrl::Url(url) => {
            (url, matches!(gate, TrustGate::Lines | TrustGate::Consent))
        }
    };
    if unverified {
        let warning = format!(
            "warning: '{name}' is an unverified community plugin — installing runs third-party code with your permissions"
        );
        match gate {
            TrustGate::Lines => anyhow::bail!(
                "'{name}' is an unverified community plugin and nothing was installed. It would run third-party code with your permissions; to accept that, run `gray plugin install --yes {name}` on the command line"
            ),
            TrustGate::Quiet => eprintln!("{warning}"),
            TrustGate::Consent => {
                let reply = crate::ask::handle_ask(serde_json::json!({
                    "questions": [{
                        "id": "install",
                        "header": "Plugin",
                        "question": format!("A plugin wants to install '{name}', an unverified community plugin. Install it?"),
                        "options": [
                            {"label": "Install", "description": "runs third-party code with your permissions"},
                            {"label": "Cancel", "description": "leave it uninstalled"}
                        ],
                        "no_other": true
                    }]
                }))
                .await;
                let granted = reply["answers"]["install"]["answers"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("Install")));
                anyhow::ensure!(
                    granted,
                    "install cancelled: '{name}' is an unverified community plugin"
                );
            }
            TrustGate::Ask => {
                eprintln!("{warning}");

                if interactive() {
                    let granted = confirm("Install anyway? [y/N] ")?;
                    anyhow::ensure!(
                        granted,
                        "install cancelled: '{name}' is an unverified community plugin"
                    );
                }
            }
        }
    }
    let r = gray_pkg::ops::install(
        parsed,
        gray_pkg::ops::InstallOpts {
            force,
            ..Default::default()
        },
    )
    .await?;
    if !r.deps.is_empty() {
        lines.push(format!(
            "auto-installed plugin dependencies: {}",
            r.deps.join(", ")
        ));
    }
    for dep in &r.deps {
        if let Err(e) = adopt_cli(home, dep, &home.join("plugins").join(dep), None).await {
            lines.push(format!(
                "warning: could not set up `gray {dep}` forwarding: {e:#}"
            ));
        }
    }

    match adopt_cli(home, &r.name, &r.path, r.description.as_deref()).await {
        Ok(true) => lines.push(format!(
            "installed {} {} at {}. Run: gray {} --help",
            r.name,
            r.version,
            r.path.display(),
            r.name
        )),
        Ok(false) => lines.push(format!(
            "installed {} {} at {}",
            r.name,
            r.version,
            r.path.display()
        )),
        Err(e) => {
            lines.push(format!(
                "installed {} {} at {}",
                r.name,
                r.version,
                r.path.display()
            ));
            lines.push(format!(
                "warning: could not set up `gray {}` forwarding: {e:#}",
                r.name
            ));
        }
    }
    Ok(lines)
}

pub(crate) async fn install_spec_default(home: &Path, spec: &str) -> anyhow::Result<()> {
    install_spec_gated(home, spec, false, TrustGate::Lines, None)
        .await
        .map(|_| ())
}

pub(crate) async fn install_spec_consent(home: &Path, spec: &str) -> anyhow::Result<Vec<String>> {
    install_spec_gated(home, spec, false, TrustGate::Consent, None).await
}

pub async fn install_spec(
    home: &Path,
    spec: &str,
    force: bool,
    yes: bool,
    parts: Option<Vec<String>>,
) -> anyhow::Result<()> {
    let gate = if yes {
        TrustGate::Quiet
    } else {
        TrustGate::Ask
    };
    for line in install_spec_gated(home, spec, force, gate, parts).await? {
        println!("{line}");
    }
    Ok(())
}

pub async fn install(home: &Path, name: &str) -> anyhow::Result<()> {
    validate_name(name)?;
    if let Some(path) = std::env::var_os("GRAY_PLUGIN_PATH") {
        let line = register_native(home, Some(name), Path::new(&path), false).await?;
        if !line.is_empty() {
            println!("{line}");
        }
        return Ok(());
    }
    if name == "background" {
        install_spec(home, name, false, false, None).await?;
        return Ok(());
    }
    if index_entry(name).await.is_some() {
        install_spec(home, name, false, false, None).await?;
        return Ok(());
    }
    if let Some(candidate) = native_on_path(name) {
        let line = register_native(home, Some(name), &candidate, false).await?;
        if !line.is_empty() {
            println!("{line}");
        }
        return Ok(());
    }
    anyhow::bail!(
        "Unknown plugin '{name}'. For a local native plugin, put gray-{name} on PATH or set GRAY_PLUGIN_PATH to its executable"
    )
}

pub async fn install_specs(
    home: &Path,
    specs: &[String],
    force: bool,
    yes: bool,
    parts: Option<Vec<String>>,
) -> anyhow::Result<()> {
    if let [spec] = specs {
        return install_spec(home, spec, force, yes, parts).await;
    }
    let mut failed = Vec::new();
    for spec in specs {
        if let Err(e) = install_spec(home, spec, force, yes, parts.clone()).await {
            eprintln!("{spec}: {e:#}");
            failed.push(spec.as_str());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        anyhow::bail!("{} install(s) failed: {}", failed.len(), failed.join(", "))
    }
}

pub(super) fn scan_or_block(
    root: &Path,
    force: bool,
    gate: TrustGate,
) -> anyhow::Result<Vec<String>> {
    use gray_plugin::scan::{Verdict, scan_tree};
    let report = scan_tree(root)?;
    let to_lines = matches!(gate, TrustGate::Lines);
    let mut out = Vec::new();
    let mut note = |s: String| {
        if to_lines {
            out.push(s);
        } else {
            crate::repl::say(None, &s);
        }
    };
    match report.verdict() {
        Verdict::Safe => {
            note(format!(
                "  plugin scan: {} — {}",
                report.summary(),
                Verdict::Safe.label()
            ));
        }
        Verdict::Caution => {
            if to_lines {
                anyhow::ensure!(
                    force,
                    "plugin scan reported caution ({}) and this surface cannot ask; \
                     re-run `gray plugin install` on the command line to review the findings",
                    report.summary()
                );
                note(format!("  plugin scan: caution — {}", report.summary()));
                for line in report.render().lines() {
                    note(line.to_string());
                }
                note("  continuing (--force)".to_string());
                return Ok(out);
            }
            note(format!("  plugin scan: caution — {}", report.summary()));
            crate::repl::say(None, report.render().trim_end());
            if force {
                note("  continuing (--force)".to_string());
                return Ok(out);
            }
            if !interactive() {
                anyhow::bail!(
                    "plugin scan reported caution ({}) and this session cannot ask; \
                     re-run interactively, or pass --force to accept the findings",
                    report.summary()
                );
            }
            let granted = confirm("Review the findings above. Install anyway? [y/N] ")?;
            anyhow::ensure!(granted, "install cancelled after a caution scan");
        }
        Verdict::Dangerous => {
            let critical: Vec<String> = report
                .criticals()
                .iter()
                .map(|f| format!("{} ({}:{})", f.rule, f.path, f.line))
                .collect();
            if !to_lines {
                crate::repl::say(None, report.render().trim_end());
            }
            anyhow::bail!(
                "plugin scan blocked the install: {} critical of {} findings ({}); \
                 --force does not override a dangerous verdict",
                critical.len(),
                report.findings.len(),
                critical.join(", ")
            );
        }
    }
    Ok(out)
}

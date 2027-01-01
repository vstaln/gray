use super::*;

fn sidecar_usage(home: &Path, name: &str) -> String {
    if let Err(e) = gray_plugin::builder::resolve_argv(&home.join("plugins").join(name)) {
        return format!("plugin '{name}' cannot start: {e:#}");
    }
    format!(
        "'{name}' runs inside a Gray session, not as `gray {name}`: start `gray` and type /{name}, or run it headless with `gray cmd run {name} [args]`"
    )
}

pub(super) async fn lazy_adopt(home: &Path, name: &str, lock: &mut LockFile) {
    let needs_probe = lock
        .plugins
        .get(name)
        .is_some_and(|e| e.cli_argv.is_none() && enabled(home, name, e));
    if needs_probe
        && adopt_cli(home, name, &home.join("plugins").join(name), None)
            .await
            .unwrap_or(false)
        && let Ok(fresh) = load_lock(home)
    {
        *lock = fresh;
    }
}

pub(super) fn alias_cli_target(
    home: &Path,
    lock: &LockFile,
    user_home: Option<&(PathBuf, LockFile)>,
    name: &str,
) -> Option<(PathBuf, String, LockEntry, String)> {
    if lock.plugins.contains_key(name)
        || user_home.is_some_and(|(_, l)| l.plugins.contains_key(name))
    {
        return None;
    }
    let (bundle, part) = gray_pkg::ops::part_of(name)?;
    let (bundle_home, entry) = match lock.plugins.get(&bundle) {
        Some(entry) => (home.to_path_buf(), entry.clone()),
        None => {
            let (u, l) = user_home?;
            (u.clone(), l.plugins.get(&bundle)?.clone())
        }
    };
    entry.cli_argv.as_ref()?;
    let parts = parts_of(&bundle_home, &bundle);
    if !parts.is_empty() && !parts.iter().any(|p| p.name == part) {
        return None;
    }
    Some((bundle_home, bundle, entry, part))
}

pub async fn forward(home: &Path, name: &str, rest: &[String]) -> anyhow::Result<()> {
    validate_name(name)?;
    let mut lock = load_lock(home)?;
    let project = std::env::current_dir()
        .ok()
        .and_then(|cwd| LockFile::load(&gray_plugin::lock::project_lock_path(&cwd)).ok());
    let mut user_home = user_home_lock(home);

    let alt = number_variant(name);
    let is_part_alias =
        gray_pkg::ops::part_of(name).is_some() || gray_pkg::ops::alias_parts(name).is_some();
    let installed = installed_name(&lock, name);
    let aliased = (!is_part_alias && installed != name).then_some(installed);
    let names: Vec<&str> = std::iter::once(name)
        .chain(aliased.as_deref())
        .chain(alt.as_deref())
        .collect();
    for n in &names {
        lazy_adopt(home, n, &mut lock).await;
        if let Some((u, l)) = user_home.as_mut() {
            lazy_adopt(u, n, l).await;
        }
    }

    let mut sidecar_named = false;
    let mut direct = None;
    'scan: for (h, l, global_only) in std::iter::once((home.to_path_buf(), &lock, false))
        .chain(user_home.iter().map(|(u, l)| (u.clone(), l, true)))
    {
        for n in &names {
            match l.plugins.get(*n) {
                Some(e) if e.cli_argv.is_some() && (!global_only || e.global) => {
                    direct = Some((e.clone(), h, (*n).to_string()));
                    break 'scan;
                }
                Some(e) if !e.cli_argv.is_some() && (!global_only || e.global) => {
                    sidecar_named = true;
                }
                _ => {}
            }
        }
    }
    let (entry, entry_home, entry_name, prepend) = match direct {
        Some((e, u, resolved)) => (e, u, resolved, None),
        None => {
            let mut claimers = Vec::new();
            for n in &names {
                claimers.extend(
                    owners_for_command(home, n, &lock, false)
                        .into_iter()
                        .map(|(h, o, e)| (h, o, e, (*n).to_string())),
                );
            }
            if let Some((u, l)) = &user_home {
                for n in &names {
                    claimers.extend(
                        owners_for_command(u, n, l, true)
                            .into_iter()
                            .map(|(h, o, e)| (h, o, e, (*n).to_string())),
                    );
                }
            }
            let (ready, dead): (Vec<_>, Vec<_>) = claimers
                .into_iter()
                .partition(|(h, o, e, _)| enabled(h, o, e));
            if let Some(note) =
                command_conflict_note(name, ready.iter().map(|(_, o, _, _)| o.as_str()))
            {
                eprintln!("{note}");
            }
            match ready.into_iter().next() {
                Some((u, owner, e, matched)) => (e, u, owner, Some(matched)),
                None if !dead.is_empty() => {
                    let (dead_home, owner, _, _) = &dead[0];
                    return Err(anyhow::anyhow!(
                        "plugin '{owner}' is disabled — {}",
                        disabled_hint(home, dead_home, project.as_ref(), owner)
                    ));
                }
                None if let Some((h, owner, e, part)) =
                    alias_cli_target(home, &lock, user_home.as_ref(), name) =>
                {
                    (e, h, owner, Some(part))
                }
                None => {
                    return Err(anyhow::anyhow!(if sidecar_named {
                        sidecar_usage(home, name)
                    } else {
                        if let Some((bundle, _)) = gray_pkg::ops::alias_parts(name) {
                            let installed = lock.plugins.contains_key(&bundle)
                                || user_home
                                    .as_ref()
                                    .is_some_and(|(_, l)| l.plugins.contains_key(&bundle));
                            return Err(anyhow::anyhow!(
                                "{}",
                                multi_part_note(name, &bundle, installed)
                            ));
                        }
                        if let Some((bundle, _)) = gray_pkg::ops::part_of(name) {
                            return Err(anyhow::anyhow!(
                                "'{name}' is now a part of the {bundle} bundle — install it with: gray plugin install {bundle}"
                            ));
                        }
                        if cli_plugin(name) {
                            return Err(MissingPlugin {
                                command: name.to_string(),
                                plugin: name.to_string(),
                            }
                            .into());
                        }
                        match index_owner_hint(name).await {
                            Some(hint) => hint,
                            None => removed_builtin(name).map(str::to_string).unwrap_or_else(
                                || match command_suggestion(home, &lock, name) {
                                    Some(s) => {
                                        format!("no plugin command '{name}' — did you mean {s}?")
                                    }
                                    None => format!(
                                        "no plugin command '{name}' — install it with: gray install plugin {name}"
                                    ),
                                },
                            ),
                        }
                    }));
                }
            }
        }
    };
    anyhow::ensure!(
        enabled(&entry_home, &entry_name, &entry),
        "plugin '{entry_name}' is disabled — {}",
        disabled_hint(home, &entry_home, project.as_ref(), &entry_name)
    );
    let argv = entry
        .cli_argv
        .with_context(|| sidecar_usage(&entry_home, name))?;
    let (program, args) = argv
        .split_first()
        .context("plugin command has no entry point")?;
    anyhow::ensure!(
        !program.is_empty(),
        "plugin command has an empty executable"
    );
    let launch = plugin_launch(program, args)?;
    let mut command = Command::new(&launch.program);
    command.args(&launch.args);
    if let Some((key, value)) = launch.path {
        command.env(key, value);
    }
    if let Some(arg0) = prepend {
        command.arg(arg0);
    }
    command
        .args(rest)
        .env("GRAY_BIN", crate::update::exe_watch::on_disk_exe()?)
        .env("GRAY_HOME", gray_core::paths::gray_home_or_temp());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec()).context("could not start installed plugin command")
    }
    #[cfg(not(unix))]
    {
        let status = command
            .status()
            .context("could not start installed plugin command")?;
        std::process::exit(status.code().unwrap_or(1));
    }
}

pub(crate) struct PluginLaunch {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) path: Option<(std::ffi::OsString, std::ffi::OsString)>,
}

pub(crate) fn plugin_launch(program: &str, args: &[String]) -> anyhow::Result<PluginLaunch> {
    #[cfg(windows)]
    if program.to_ascii_lowercase().ends_with(".sh") {
        let sh = gray_tools::shell::shell_path()?;
        let mut wrapped = vec![
            "-c".to_string(),
            "exec \"$@\"".to_string(),
            "sh".to_string(),
            program.replace('\\', "/"),
        ];
        wrapped.extend(args.iter().cloned());
        let path = sh.parent().and_then(|bin| {
            let mut paths = vec![bin.to_path_buf()];
            if let Some(cur) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&cur));
            }
            std::env::join_paths(paths)
                .ok()
                .map(|joined| (std::ffi::OsString::from("PATH"), joined))
        });
        return Ok(PluginLaunch {
            program: sh,
            args: wrapped,
            path,
        });
    }
    Ok(PluginLaunch {
        program: PathBuf::from(program),
        args: args.to_vec(),
        path: None,
    })
}

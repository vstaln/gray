use clap::{CommandFactory, Parser};
use gray::Cli;
use gray::config::Config;
use gray::print::run_print_mode_with_session;
use gray::repl::run_repl_mode;
use gray_core::input::{InputEnvelope, InputError, MAX_INPUT_BYTES};
use std::io::Read;
use std::io::Write as _;
use std::path::Path;

fn read_structured_input(path: &Path) -> Result<Vec<u8>, InputError> {
    let mut bytes = Vec::new();
    if path == Path::new("-") {
        std::io::stdin()
            .take((MAX_INPUT_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| InputError::Io)?;
    } else {
        std::fs::File::open(path)
            .map_err(|_| InputError::Io)?
            .take((MAX_INPUT_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| InputError::Io)?;
    }
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(InputError::TooLarge);
    }
    Ok(bytes)
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("gray-main".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(run_tokio)?
            .join()
            .map_err(|_| anyhow::anyhow!("main thread panicked"))?
    }
    #[cfg(not(windows))]
    {
        run_tokio()
    }
}

fn run_tokio() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()?
        .block_on(gray_main())
}

async fn gray_main() -> anyhow::Result<()> {
    let result = Box::pin(run()).await;

    if let Err(e) = &result
        && let Some(gray_sessions::session_store::SessionError::Locked { id, pid }) =
            e.downcast_ref::<gray_sessions::session_store::SessionError>()
    {
        eprintln!("{}", gray::resume::locked_session_card(id, *pid));
        std::process::exit(1);
    }
    result
}

async fn run() -> anyhow::Result<()> {
    gray::turn_caps::init_process_start();
    gray_sessions::session_store::capture_inherited_session_env();
    gray::logging::init();
    install_panic_hook();
    let _ = crossterm::terminal::disable_raw_mode();
    let mut cli = Cli::parse();
    if cli.print.as_deref() == Some("-")
        && let Some(gray::Commands::External(words)) = &cli.command
    {
        cli.print = Some(words.join(" "));
        cli.command = None;
    }

    if cli.command.is_some()
        && (cli.print.is_some() || cli.input_json.is_some() || cli.json || cli.stdio)
    {
        Cli::command()
            .error(
                clap::error::ErrorKind::UnknownArgument,
                "-p/--input-json/--json don't combine with a subcommand or plugin command",
            )
            .exit();
    }

    if let Some(gray::Commands::Spill { cmd }) = &cli.command {
        return gray::spill::run_cli(cmd);
    }
    #[cfg(unix)]
    if let Some(gray::Commands::Serve { cmd }) = &cli.command {
        return gray::serve::run_cli(cmd.as_ref()).await;
    }
    if cli.dump_protocol {
        print!("{}", gray::stdio::protocol::render());
        return Ok(());
    }
    if cli.dump_customization {
        print!("{}", include_str!("../../../docs/customization.md"));
        return Ok(());
    }
    if cli.dump_manifest {
        if cli.is_bare() {
            println!("[]");
            return Ok(());
        }
        match gray::build_registry().await {
            Ok((_registry, manifests, fallback)) => {
                if fallback {
                    eprintln!(
                        "note: gray.yml profile missing/unresolvable — showing builtin manifests"
                    );
                }
                for w in gray::take_profile_warnings() {
                    eprintln!("warning: {w}");
                }
                println!("{}", serde_json::to_string_pretty(&manifests)?);
                return Ok(());
            }
            Err(e) => {
                eprintln!("error: gray.yml: {e:#}");
                std::process::exit(1);
            }
        }
    }

    if let Some(gray::Commands::Send {
        session,
        text,
        attach,
        from,
        wait,
        reply_to,
        status,
        status_of,
    }) = &cli.command
    {
        let mut argv: Vec<String> = vec!["session".into(), "send".into()];
        let answering = reply_to.is_some() || status_of.is_some();
        if let Some(id) = reply_to {
            argv.extend(["--reply-to".into(), id.clone()]);
        }
        if let Some(s) = status {
            argv.extend(["--status".into(), s.clone()]);
        }
        if let Some(id) = status_of {
            argv.extend(["--status-of".into(), id.clone()]);
        }
        for p in attach {
            argv.push("--attach".into());
            argv.push(p.to_string_lossy().into_owned());
        }
        if let Some(f) = from {
            argv.push("--from".into());
            argv.push(f.clone());
        }
        if let Some(w) = wait {
            argv.push("--wait".into());
            argv.push(w.to_string());
        }
        if status_of.is_none() {
            argv.push("--".into());
            match (answering, session) {
                (true, Some(first)) if text.is_empty() => argv.push(first.clone()),
                (true, Some(first)) => argv.push(format!("{first} {text}")),
                (true, None) => argv.push(text.clone()),
                (false, _) => argv.extend([session.clone().unwrap_or_default(), text.clone()]),
            }
        }
        return gray::plugin_cli::forward(&gray::plugin_cli::home()?, "gateway", &argv)
            .await
            .map_err(|e| gray::plugin_cli::missing_plugin_for(e, "send"));
    }

    if let Some(gray::Commands::Read {
        session,
        live,
        last,
        json,
    }) = &cli.command
    {
        let mut argv: Vec<String> = vec!["session".into(), "read".into()];
        if *live {
            argv.push("--live".into());
        }
        argv.extend(["--last".into(), last.to_string()]);
        if *json {
            argv.push("--json".into());
        }
        if let Some(id) = session {
            argv.extend(["--".into(), id.clone()]);
        }
        return gray::plugin_cli::forward(&gray::plugin_cli::home()?, "gateway", &argv)
            .await
            .map_err(|e| gray::plugin_cli::missing_plugin_for(e, "read"));
    }

    if let Some(gray::Commands::Kit { args }) = &cli.command {
        return gray::kit_cli::run(args);
    }

    if let Some(gray::Commands::Gateway { args }) = &cli.command {
        return gray::plugin_cli::forward(&gray::plugin_cli::home()?, "gateway", args).await;
    }

    if let Some(gray::Commands::Install {
        cmd: gray::InstallCmd::Plugin { name },
    }) = &cli.command
    {
        return gray::plugin_cli::install(&gray::plugin_cli::home()?, name).await;
    }
    if let Some(gray::Commands::External(args)) = &cli.command {
        let (name, rest) = args
            .split_first()
            .expect("clap external command is nonempty");
        return gray::plugin_cli::forward(&gray::plugin_cli::home()?, name, rest).await;
    }
    let structured_input = if let Some(path) = cli.input_json.as_deref() {
        let bytes = match read_structured_input(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                gray::print::write_structured_input_error(&error);
                std::process::exit(1);
            }
        };
        match InputEnvelope::from_json(&bytes) {
            Ok(input) => Some(input),
            Err(error) => {
                gray::print::write_structured_input_error(&error);
                std::process::exit(1);
            }
        }
    } else {
        None
    };

    let borrows = gray::config::borrows(&cli);
    let model_given = borrows || cli.model.is_some() || std::env::var_os("GRAY_MODEL").is_some();
    let pinned_model = cli
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            std::env::var("GRAY_MODEL")
                .ok()
                .filter(|m| !m.trim().is_empty())
        });
    let mut config = Config::resolve(&cli)?;
    if let Some(provider) = cli.provider.as_deref()
        && let Err(e) = gray::setup::select_cli_provider(
            &mut config,
            provider,
            pinned_model.as_deref(),
            cli.model_parts.is_some() || std::env::var_os("GRAY_MODEL_PARTS").is_some(),
        )
    {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
    if borrows {
        gray::config::borrow_connection(&config);
    }
    if let Some(mode) = cli.dump_models {
        match serde_json::to_string_pretty(&gray::setup::dump_model_catalog_json(&config, mode)) {
            Ok(out) => println!("{out}"),
            Err(e) => {
                eprintln!("error: {e:#}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    log::debug!(target: "gray_timing", "spawn config_loaded elapsed_ms={}", gray::turn_caps::process_start().elapsed().as_millis());
    if config.bare {
        gray::plugin_cli::disable_slash_commands();
    }
    if !config.bare {
        let saved_theme = gray::setup::saved_config_path()
            .ok()
            .and_then(|p| gray::setup::load_saved_config_at(&p).theme);
        gray::theme::init_from_saved(saved_theme.as_deref());
        gray::statusline::init_from_saved_config();
        if let Ok(home) = gray::setup::gray_home() {
            for w in gray::keymap::load_into_active(&home) {
                eprintln!("gray: keybindings.json: {w}");
            }
        }
    }
    gray::setup::context::hold_limits(cli.context_window.is_some(), cli.compact_at.is_some());
    gray::setup::set_user_context_window(config.context_window);
    gray::setup::set_user_reserve_tokens(config.context_reserve);
    gray::setup::set_user_keep_recent_tokens(config.context_keep);

    if cli.stdio {
        gray::update::auto::spawn_background(config.bare);
        let resume_last = cli.continue_last || matches!(&cli.resume, Some(None));
        let session_arg = cli
            .resume
            .as_ref()
            .and_then(|r| r.as_deref())
            .or(cli.session.as_deref());
        let result = Box::pin(gray::stdio::run_stdio_mode(
            &mut config,
            resume_last,
            session_arg,
            model_given,
        ))
        .await;
        exit_after_print(result);
    }

    if let Some(cmd) = cli.command {
        match cmd {
            gray::Commands::Resume {
                session_id,
                last,
                all,
            } => {
                return run_resume_subcommand(&mut config, session_id.as_deref(), last, all).await;
            }
            gray::Commands::Update { auto, everything } => {
                if let Some(v) = auto.as_deref() {
                    return gray::update::auto::auto_cli(v).await;
                }
                if everything {
                    let home = gray::plugin_cli::home()?;
                    let owner = gray::plugin_cli::owner_of_command(&home, "update")
                        .ok_or_else(|| anyhow::anyhow!("no installed plugin handles `update`"))?;
                    return gray::plugin_cli::forward(&home, &owner, &["update".to_string()]).await;
                }
                return gray::update::update_now().await;
            }
            gray::Commands::Plugin { cmd } => {
                return run_plugin(cmd).await;
            }
            gray::Commands::Machines { machine } => {
                match machine {
                    Some(machine) => gray::machines::open(&machine)?,
                    None => gray::machines::list(),
                }
                return Ok(());
            }
            gray::Commands::Trust { dir, revoke } => {
                return gray::project_trust::run_cli(dir, revoke);
            }
            gray::Commands::Sessions { cmd } => {
                return run_sessions(cmd, config.model.clone()).await;
            }
            gray::Commands::Cmd { cmd } => {
                return gray::cmd::run_cli(cmd, &mut config).await;
            }
            gray::Commands::Send { .. }
            | gray::Commands::Read { .. }
            | gray::Commands::External(_)
            | gray::Commands::Install { .. }
            | gray::Commands::Kit { .. }
            | gray::Commands::Gateway { .. }
            | gray::Commands::Spill { .. } => unreachable!("dispatched before configuration"),
            #[cfg(unix)]
            gray::Commands::Serve { .. } => unreachable!("dispatched before configuration"),
        }
    }

    if let Some(None) = &cli.resume {
        return run_resume_subcommand(&mut config, None, false, false).await;
    }
    let session_arg = cli
        .resume
        .as_ref()
        .and_then(|r| r.as_deref())
        .or(cli.session.as_deref());

    if let Some(prompt) = cli.print.as_deref() {
        gray::update::auto::spawn_background(config.bare);
        let piped;
        let prompt = if prompt == "-" {
            if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                eprintln!("gray: -p needs a prompt argument or piped stdin");
                std::process::exit(2);
            }
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes)?;
            piped = gray_core::paths::decode_text(&bytes)?;
            piped.as_str()
        } else {
            prompt
        };
        if prompt.trim().is_empty() {
            eprintln!("gray: -p got an empty prompt");
            std::process::exit(2);
        }
        let prompt = match gray::parse_command(prompt) {
            gray::ReplCommand::Prompt(expanded) => expanded,
            gray::ReplCommand::Empty => {
                eprintln!("gray: -p got an empty prompt");
                std::process::exit(2);
            }
            _ => {
                let word = prompt.split_whitespace().next().unwrap_or(prompt);
                eprintln!(
                    "gray: `{word}` is a slash command — it only runs in an interactive session; start `gray` and type it there"
                );
                std::process::exit(2);
            }
        };
        let prompt = prompt.as_str();
        let limits = gray::print::PrintLimits {
            max_requests: cli.max_requests,
            input_price: cli.input_price,
            output_price: cli.output_price,
        };
        let result = if cli.json {
            gray::print::run_print_mode_json(
                &config,
                prompt,
                session_arg,
                cli.continue_last,
                limits,
            )
            .await
        } else {
            run_print_mode_with_session(&config, prompt, session_arg, cli.continue_last, limits)
                .await
        };
        exit_after_print(result);
    } else if let Some(input) = structured_input.as_ref() {
        gray::update::auto::spawn_background(config.bare);
        let limits = gray::print::PrintLimits {
            max_requests: cli.max_requests,
            input_price: cli.input_price,
            output_price: cli.output_price,
        };
        let result = gray::print::run_print_mode_json_input(
            &config,
            input,
            session_arg,
            cli.continue_last,
            limits,
        )
        .await;
        exit_after_print(result);
    } else {
        if !config.bare {
            gray::update::startup_check().await;
        }
        run_repl_mode(&mut config, cli.continue_last, session_arg).await?;

        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        log::logger().flush();
        std::process::exit(0);
    }
}

fn exit_after_print(result: anyhow::Result<()>) -> ! {
    let code = match result {
        Ok(()) => 0,
        Err(error) => {
            if let Some(gray_sessions::session_store::SessionError::Locked { id, pid }) =
                error.downcast_ref::<gray_sessions::session_store::SessionError>()
            {
                eprintln!("{}", gray::resume::locked_session_card(id, *pid));
            } else if error.is::<gray::print::SavedPrintFailure>() {
                eprintln!("Error: {error}");
            } else {
                eprintln!("Error: {error:?}");
            }
            1
        }
    };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    log::logger().flush();
    std::process::exit(code);
}

async fn run_resume_subcommand(
    config: &mut Config,
    session_id: Option<&str>,
    last: bool,
    all: bool,
) -> anyhow::Result<()> {
    use gray_sessions::session_store::{JsonlSessionStore, default_root};
    let Some(root) = default_root() else {
        anyhow::bail!("cannot resolve home");
    };
    let store = JsonlSessionStore::new(root);
    let target_id = if let Some(raw) = session_id {
        gray::resume::resolve_session_strict(&store, raw, all).await?
    } else if last {
        let cwd = std::env::current_dir().ok();

        if !all
            && let Some(c) = cwd.as_deref()
            && let Some(rid) = store.recall_validated(c).await
            && store.exists_on_disk(&rid).await
        {
            rid
        } else {
            let cwd_filter = if all { None } else { cwd.as_deref() };
            match gray::resume::latest_session(&store, cwd_filter, None).await {
                Some(s) => s.id.clone(),
                None => {
                    if all {
                        anyhow::bail!("no saved sessions")
                    } else {
                        anyhow::bail!("no saved sessions in this directory (try --all)")
                    }
                }
            }
        }
    } else {
        use std::io::IsTerminal as _;
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            let summaries = gray::resume::recent_summaries(&store, all).await;
            if summaries.is_empty() {
                if all {
                    anyhow::bail!("no saved sessions")
                } else {
                    anyhow::bail!("no saved sessions in this directory (try --all)")
                }
            }
            for s in &summaries {
                println!("{}", gray::resume::format_summary_row(s));
            }
            return Ok(());
        }
        match gray::resume::run_resume_picker(all, gray::resume::SessionWindow::DEFAULT, None, None)
            .await?
        {
            Some(id) => id,
            None => return Ok(()),
        }
    };

    let _open_guard = store.acquire_open(&target_id).await?;

    {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            println!(
                "{}",
                gray::resume::resumed_session_line(&store, &target_id).await?
            );
        }
    }
    let _ = crossterm::terminal::disable_raw_mode();

    run_repl_mode(config, false, Some(target_id.as_str())).await?;

    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    log::logger().flush();
    std::process::exit(0);
}

async fn run_plugin(cmd: gray::PluginCmd) -> anyhow::Result<()> {
    let res = run_plugin_inner(cmd).await;
    if let Err(e) = res {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
    Ok(())
}

async fn run_plugin_inner(cmd: gray::PluginCmd) -> anyhow::Result<()> {
    use gray::PluginCmd;
    match cmd {
        PluginCmd::Check { dir } => {
            gray::plugin_cli::forward(
                &gray::plugin_cli::home()?,
                "plugin-dev",
                &["check".to_string(), dir],
            )
            .await
        }
        PluginCmd::Capabilities { name, all } => {
            if all {
                let name = name.as_deref().ok_or_else(|| {
                    anyhow::anyhow!(
                        "--all needs a plugin name: gray plugin capabilities <name> --all"
                    )
                })?;
                gray::plugin_cli::grant_all_capabilities(name)?;
            } else {
                gray::plugin_cli::print_capabilities(name.as_deref())?;
            }
            Ok(())
        }
        PluginCmd::Docs => {
            print!("{}", include_str!("../../../docs/plugins.md"));
            Ok(())
        }
        PluginCmd::List => {
            let rows = gray::plugin_cli::list_rows()?;
            if rows.is_empty() {
                println!("no plugins installed");
            }
            let home = gray::plugin_cli::home()?;
            for r in &rows {
                let state = if r.on { "" } else { " [disabled]" };
                let kind = if r.cli { " [command]" } else { "" };
                let global = if r.global { " [global]" } else { "" };
                let parts = gray::plugin_cli::part_count(&home, &r.name)
                    .map(|(on, all)| format!(" ({on}/{all} parts on)"))
                    .unwrap_or_default();
                println!(
                    "{} {} ({}){state}{kind}{global}{parts}",
                    r.name, r.version, r.scope
                );
            }
            Ok(())
        }
        PluginCmd::Parts { bundle, json } => {
            gray::plugin_cli::print_parts(&gray::plugin_cli::home()?, &bundle, json)
        }
        PluginCmd::Install {
            specs,
            force,
            yes,
            parts,
        } => {
            let parts = parts
                .as_deref()
                .map(|p| {
                    p.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .filter(|v| !v.is_empty());
            gray::plugin_cli::install_specs(&gray::plugin_cli::home()?, &specs, force, yes, parts)
                .await
        }
        PluginCmd::Remove { name } => {
            gray::plugin_cli::remove_managed(&name)?;
            println!("removed {name}");
            Ok(())
        }
        PluginCmd::Update { target, check } => {
            let reports = if check {
                gray::plugin_cli::check_managed(&target).await?
            } else {
                gray::plugin_cli::update_managed(&target).await?
            };
            let mut printed = false;
            for r in &reports {
                if matches!(r.action, gray_pkg::ops::UpdateAction::Current) {
                    continue;
                }
                printed = true;
                println!("{}: {}", r.name, r.detail());
            }
            if !printed {
                println!("up to date");
            }
            let obstructed: Vec<&str> = reports
                .iter()
                .filter(|r| r.obstructed())
                .map(|r| r.name.as_str())
                .collect();
            anyhow::ensure!(
                obstructed.is_empty(),
                "{} plugin(s) could not be updated: {}",
                obstructed.len(),
                obstructed.join(", ")
            );
            Ok(())
        }
        PluginCmd::Enable { name, global } => {
            let line = gray::plugin_cli::toggle_managed(&name, true)?;
            if global {
                gray::plugin_cli::set_managed_global(
                    &gray::plugin_cli::global_target(&name),
                    true,
                )?;
                println!("{line} [global]");
            } else {
                println!("{line}");
            }
            Ok(())
        }
        PluginCmd::Disable { name } => {
            println!("{}", gray::plugin_cli::toggle_managed(&name, false)?);
            Ok(())
        }
        PluginCmd::Sync { profile, yes } => {
            let home = gray::plugin_cli::home()?;
            let lines = gray::default_plugins::sync_profile(&home, profile.as_deref(), yes).await?;
            for line in lines {
                println!("{line}");
            }
            Ok(())
        }
    }
}

async fn run_sessions(cmd: gray::SessionsCmd, default_model: Option<String>) -> anyhow::Result<()> {
    match cmd {
        gray::SessionsCmd::List { all, limit } => {
            let root = gray_sessions::session_store::default_root()
                .ok_or_else(|| anyhow::anyhow!("cannot resolve home"))?;
            let store = gray_sessions::session_store::JsonlSessionStore::new(root);
            let cwd = if all {
                None
            } else {
                Some(std::env::current_dir()?)
            };
            let sessions = store
                .latest_chats(cwd, limit, |s| {
                    !gray::resume::is_empty_session(s) && !gray::resume::is_auxiliary_session(s)
                })
                .await;
            for s in &sessions {
                let when = chrono::DateTime::from_timestamp_millis(s.last_message_at as i64)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let text = s
                    .title
                    .as_deref()
                    .or(s.first_user_text.as_deref())
                    .or(s.last_user_text.as_deref())
                    .unwrap_or("");
                let text: String = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(60)
                    .collect();
                println!("{}  {when}  {}  {text}", s.id.as_str(), s.cwd.display());
            }
            Ok(())
        }
        gray::SessionsCmd::Keep {
            session,
            new: _,
            name,
            by,
            provider,
            model,
            effort,
            paused,
        } => {
            use gray_sessions::session_store as store;
            let root =
                store::default_root().ok_or_else(|| anyhow::anyhow!("cannot resolve home"))?;
            let id = match session {
                Some(session) => store::SessionId::new(session),
                None => {
                    let meta = store::SessionMeta {
                        id: store::SessionId::generate(),
                        timestamp: chrono::Utc::now().timestamp_millis().max(0) as u64,
                        cwd: std::env::current_dir()?,
                        model: model.clone().or(default_model).unwrap_or_default(),
                        origin: None,
                    };
                    store::JsonlSessionStore::new(root.clone())
                        .create(meta)
                        .await?
                }
            };
            let change = store::StandingChange {
                by,
                provider,
                model,
                effort,
                paused,
            };
            let set = store::keep_standing(&root, &id, change)?;
            if let Some(name) = name {
                store::write_title(&root, &id, &name)?;
            }
            let mut said = serde_json::Value::Object(set);
            said["session"] = id.as_str().into();
            println!("{said}");
            Ok(())
        }
        gray::SessionsCmd::Release { session } => {
            use gray_sessions::session_store as store;
            let root =
                store::default_root().ok_or_else(|| anyhow::anyhow!("cannot resolve home"))?;
            let id = store::SessionId::new(session);
            anyhow::ensure!(
                store::release_standing(&root, &id)?,
                "{} is not a standing chat",
                id.as_str()
            );
            println!("released {}", id.as_str());
            Ok(())
        }
        gray::SessionsCmd::Prune { older_than_days } => {
            let root = gray_sessions::session_store::default_root()
                .ok_or_else(|| anyhow::anyhow!("cannot resolve home"))?;
            let store = gray_sessions::session_store::JsonlSessionStore::new(root);
            let cutoff_ms = chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub((older_than_days as i64).saturating_mul(86_400_000))
                .max(0) as u64;
            let removed = store.prune_before(cutoff_ms).await?;
            println!(
                "pruned {} session(s) older than {older_than_days}d",
                removed.len()
            );
            Ok(())
        }
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| l.to_string())
            .unwrap_or_else(|| "unknown".into());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".into()
        };
        if payload.starts_with("failed printing to stdout") && payload.contains("Broken pipe") {
            std::process::exit(141);
        }
        log::error!("panic at {location}: {payload}");
        default(info);
    }));
}

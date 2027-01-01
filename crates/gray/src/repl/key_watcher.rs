type Cancel = tokio_util::sync::CancellationToken;
type Stop = std::sync::Arc<std::sync::atomic::AtomicBool>;
type TuiOpt = Option<crate::composer::SharedTui>;

pub(crate) struct ModelSlot {
    pub config: crate::config::Config,
    pub picked: bool,
    pub removed: bool,
    pub connect: Option<String>,
}

pub(crate) struct TurnLocalCommands {
    pub model: std::sync::Arc<std::sync::Mutex<ModelSlot>>,
    pub tui: crate::composer::SharedTui,
    pub cwd: std::path::PathBuf,
    pub session_id: Option<String>,
    pub executor: Option<std::sync::Arc<dyn gray_core::agent::ToolExecutor>>,
    pub hooks: Vec<std::sync::Arc<dyn gray_core::agent::PluginHooks>>,
}

pub(crate) fn plugin_turn_local_args(
    text: &str,
    hooks: &[std::sync::Arc<dyn gray_core::agent::PluginHooks>],
) -> Option<(String, Vec<String>, String)> {
    let (name, args, raw) = super::split_plugin_command(text)?;
    let cmd = hooks
        .iter()
        .flat_map(|h| h.commands())
        .find(|c| c.name == name)?;
    let verb = args.first().map(String::as_str).unwrap_or("");
    cmd.turn_local_verbs
        .iter()
        .any(|v| v == "*" || v == verb)
        .then_some((name, args, raw))
}

pub(crate) fn is_turn_local_command(
    text: &str,
    hooks: &[std::sync::Arc<dyn gray_core::agent::PluginHooks>],
) -> bool {
    match super::parse_command(text) {
        super::ReplCommand::Jobs
        | super::ReplCommand::Help
        | super::ReplCommand::Settings
        | super::ReplCommand::Copy(_)
        | super::ReplCommand::Theme(_)
        | super::ReplCommand::Model(_)
        | super::ReplCommand::ModelPanes(_) => true,

        super::ReplCommand::Plugins | super::ReplCommand::Reload | super::ReplCommand::Hehe => true,
        super::ReplCommand::Unknown(_) => plugin_turn_local_args(text, hooks).is_some(),
        _ => false,
    }
}

fn replaces_conversation(text: &str) -> bool {
    matches!(super::parse_command(text), super::ReplCommand::New(_))
}

fn refuse_mid_turn(t: &mut crate::composer::Tui, text: &str) {
    let word = text.split_whitespace().next().unwrap_or("/new");
    t.push_dim(format!(
        "  {word} can't run while a turn is running — press esc to interrupt first"
    ));
    t.ensure_gap();
}

pub(crate) async fn stop_watcher(handle: tokio::task::JoinHandle<()>) {
    let wait = if crate::composer::input::stdin_gone() {
        std::time::Duration::from_millis(100)
    } else {
        std::time::Duration::from_secs(2)
    };
    if tokio::time::timeout(wait, handle).await.is_err() {
        log::warn!(target: "gray_turn", "key watcher did not stop within {wait:?}");
    }
}

fn run_turn_local_command(ctx: &TurnLocalCommands, text: &str) {
    let tui = Some(&ctx.tui);
    match super::parse_command(text) {
        super::ReplCommand::Jobs => match crate::setup::gray_home() {
            Ok(home) => super::jobs::show(
                tui,
                &home,
                ctx.executor.clone(),
                &ctx.hooks,
                super::jobs::session_ctx(&ctx.cwd, ctx.session_id.as_deref()),
            ),
            Err(e) => super::say_err(tui, &format!("jobs dashboard failed: {e}")),
        },
        super::ReplCommand::Copy(arg) => {
            let messages: Vec<gray_core::message::Message> =
                gray_sessions::session_store::default_root()
                    .zip(ctx.session_id.as_deref())
                    .and_then(|(root, sid)| {
                        let store = gray_sessions::session_store::JsonlSessionStore::new(root);
                        let sid = gray_sessions::session_store::SessionId::new(sid);
                        tokio::task::block_in_place(|| {
                            tokio::runtime::Handle::current().block_on(store.read_transcript(&sid))
                        })
                        .ok()
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .map(|entry| entry.message)
                    .collect();
            super::handlers::copy_reply(&messages, arg.as_deref(), tui);
        }
        super::ReplCommand::Settings => {
            crate::settings::run_settings_picker(tui, &ctx.cwd);
        }
        super::ReplCommand::Theme(arg) => {
            super::dispatch::run_theme(tui, arg);
        }
        super::ReplCommand::Model(id) => {
            let mut next = lock_tui(&ctx.model).config.clone();
            match super::handlers::apply_model_selection(&mut next, &id, None, None) {
                Ok(applied) => {
                    let mut slot = lock_tui(&ctx.model);
                    slot.config = next;
                    slot.picked = true;
                    drop(slot);
                    super::say(
                        tui,
                        &format!("Model set to {} for the next turn", applied.model),
                    );
                }
                Err(msg) => super::say(tui, &msg),
            }
        }
        super::ReplCommand::ModelPanes(focus) => {
            use crate::setup::PanesOutcome;
            let mut next = lock_tui(&ctx.model).config.clone();
            let bg = lock_tui(&ctx.tui).snapshot();
            let result = super::with_modal_sync(tui, || {
                crate::setup::run_model_panes(&mut next, Some(&bg), focus.as_deref())
            });
            match result {
                Ok(PanesOutcome::Picked) => {
                    let mut slot = lock_tui(&ctx.model);
                    slot.config = next;
                    slot.picked = true;
                    drop(slot);
                    super::say(tui, "Model change applies to the next turn");
                }
                Ok(PanesOutcome::Removed(name)) => {
                    let mut slot = lock_tui(&ctx.model);
                    slot.config = next;
                    slot.removed = true;
                    drop(slot);
                    super::say(tui, &format!("removed {name}"));
                }
                Ok(PanesOutcome::Connect(id)) => {
                    lock_tui(&ctx.model).connect = Some(id);
                    super::say(tui, "Sign-in opens when the turn ends");
                }
                Ok(PanesOutcome::Install(_)) => {
                    super::say(tui, "Install the provider plugin after the turn ends");
                }
                Ok(PanesOutcome::Dismissed) => {
                    let _ = lock_tui(&ctx.tui).draw();
                }
                Err(e) => super::say_err(tui, &format!("model picker failed: {e}")),
            }
        }
        super::ReplCommand::Help => {
            if let Some(name) = super::dispatch::help_picker(&ctx.tui, &ctx.hooks) {
                let mut t = ctx.tui.lock().expect("tui lock");
                t.queued_inputs.push_back((name, Vec::new()));
                let _ = t.draw();
            }
        }
        super::ReplCommand::Plugins => {
            let tui = Some(&ctx.tui);
            let bg = ctx.tui.lock().expect("tui lock").snapshot();
            match super::with_modal_sync(tui, || crate::setup::run_plugins_manager(Some(&bg))) {
                Ok(true) => super::say(tui, "plugins updated"),

                Ok(false) => {
                    let _ = ctx.tui.lock().expect("tui lock").draw();
                }
                Err(e) => super::say_err(tui, &format!("plugins manager failed: {e}")),
            }
        }
        super::ReplCommand::Reload => {
            super::customize::handle_reload(Some(&ctx.tui));
            gray_plugin::request_reload();
        }
        super::ReplCommand::Hehe => {
            let reverting = crate::mascot::mascot_shown();
            let shown = {
                let mut t = ctx.tui.lock().expect("tui lock");
                if reverting {
                    t.pop_mascot()
                } else {
                    t.push_mascot()
                }
            };
            if !shown && !reverting {
                super::say(
                    Some(&ctx.tui),
                    "graychan needs a truecolor terminal and at least 20x10 cells",
                );
            }
        }
        super::ReplCommand::Unknown(cmd) => {
            let Some((name, argv, raw)) = super::split_plugin_command(&cmd) else {
                return;
            };
            use gray_core::agent::CommandOutcome;
            let run = |argv: Vec<String>, raw: String| {
                tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current().block_on(super::run_plugin_command(
                        &ctx.hooks,
                        &name,
                        argv,
                        Some(raw),
                    ))
                })
            };
            let mut outcome = run(argv.clone(), raw.clone());
            while let Some(oc) = outcome.take() {
                match oc {
                    CommandOutcome::Say(text) => super::say(tui, &text),
                    CommandOutcome::Card { spec, .. } => super::say_spec_card(tui, &spec),
                    CommandOutcome::Prompt(prompt) => {
                        let prompt = crate::composer::transcript::command_prompt(&cmd, &prompt);
                        let mut t = ctx.tui.lock().expect("tui lock");
                        t.queued_inputs.push_back((prompt, Vec::new()));
                        let _ = t.draw();
                    }
                    CommandOutcome::Picker(spec) if !spec.items.is_empty() => {
                        match super::picker::run_spec_picker(&ctx.tui, &spec) {
                            Ok(Some(id)) => {
                                outcome = run(
                                    super::picker::pick_argv(&argv, &id),
                                    format!("{raw} --pick {id}").trim_start().to_string(),
                                );
                            }
                            Ok(None) => {
                                let _ = ctx.tui.lock().expect("tui lock").draw();
                            }
                            Err(_) => super::say_lines(tui, super::picker::spec_lines(&spec)),
                        }
                    }
                    CommandOutcome::Picker(spec) => {
                        super::say_lines(tui, super::picker::spec_lines(&spec))
                    }
                    CommandOutcome::HostPicker { kind, arg, .. }
                        if kind == "slash" && is_turn_local_command(&arg, &ctx.hooks) =>
                    {
                        run_turn_local_command(ctx, &arg);
                    }
                    CommandOutcome::HostPicker { kind, .. } if kind == "theme" => {
                        super::dispatch::theme_picker(&ctx.tui)
                    }
                    CommandOutcome::HostPicker { kind, arg, text } if kind == "action" => {
                        super::dispatch::composer_action(tui, &arg, text)
                    }
                    CommandOutcome::HostPicker { .. }
                    | CommandOutcome::Panel(_)
                    | CommandOutcome::Terminal { .. } => {
                        let mut t = ctx.tui.lock().expect("tui lock");
                        t.queued_inputs.push_back((cmd.clone(), Vec::new()));
                        let _ = t.draw();
                    }
                }
            }
        }
        _ => {}
    }
}

fn try_lock_tui<T>(
    shared: &std::sync::Arc<std::sync::Mutex<T>>,
) -> Option<std::sync::MutexGuard<'_, T>> {
    match shared.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

fn lock_tui<T>(shared: &std::sync::Arc<std::sync::Mutex<T>>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn spawn_key_watcher_with_typing(
    watch_cancel: Cancel,
    watcher_stopped: Stop,
    watcher_tui: TuiOpt,
    cwd_for_watcher: std::path::PathBuf,
    turn_locals: Option<TurnLocalCommands>,
) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_blocking(move || {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, poll};

        let _keyboard_enhancement =
            crate::composer::input::LockedEnhancement::push(watcher_tui.clone());
        crate::composer::input::watch_dead_stdin();
        let mut paste_burst = crate::composer::input::PasteBurst::default();
        loop {
            if watcher_stopped.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }

            if crate::composer::input::stdin_gone_confirmed() {
                return;
            }
            if crate::ask::is_ask_live() {
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }
            if crate::host::wake_requested()
                && let Some(shared) = watcher_tui.as_ref()
                && let Some(answer) = crate::host::take_side_answer()
            {
                super::say_block(Some(shared), answer);
            }
            if !paste_burst.has_pending() {
                match poll(std::time::Duration::from_millis(50)) {
                    Ok(true) => {}
                    _ => {
                        if let Some(shared) = watcher_tui.as_ref() {
                            let mut t = lock_tui(shared);
                            let fresh = crate::composer::input::mention::take_fresh();
                            if fresh {
                                crate::composer::input::sync_completion(&mut t, &cwd_for_watcher);
                            }
                            if t.action_tick().running || fresh {
                                let _ = t.draw();
                            }
                        }
                        continue;
                    }
                }
            }
            let Ok(event) = paste_burst.next() else {
                continue;
            };

            let passthrough = matches!(event, Event::Resize(..))
                || matches!(
                    event,
                    Event::Key(KeyEvent {
                        code: KeyCode::Char('c') | KeyCode::Char('C'),
                        modifiers,
                        ..
                    }) if modifiers.contains(KeyModifiers::CONTROL)
                );
            if crate::ask::is_ask_live() && !passthrough {
                continue;
            }
            match event {
                Event::Resize(cols, rows) => {
                    if let Some(shared) = watcher_tui.as_ref()
                        && let Some(mut t) = try_lock_tui(shared)
                        && (cols != t.last_width || rows != t.last_height)
                    {
                        t.pending_resize = Some((
                            cols,
                            std::time::Instant::now() + std::time::Duration::from_millis(75),
                        ));
                    }
                }
                Event::Key(ev) => {
                    if ev.kind == KeyEventKind::Release {
                        continue;
                    }
                    if matches!(ev.code, KeyCode::Esc)
                        && crate::composer::input::esc_is_sequence_head()
                    {
                        continue;
                    }

                    if matches!(ev.code, KeyCode::Char('c') | KeyCode::Char('C'))
                        && ev.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        log::info!(target: "gray_repl", "turn cancelled by key {ev:?}");
                        watch_cancel.cancel();
                        return;
                    }
                    if matches!(ev.code, KeyCode::Char('b') | KeyCode::Char('B'))
                        && ev.modifiers.contains(KeyModifiers::CONTROL)
                        && turn_locals
                            .as_ref()
                            .and_then(|l| l.executor.as_ref())
                            .is_some_and(|e| e.background_foreground_commands())
                    {
                        log::info!(target: "gray_repl", "running commands sent to the background");
                        continue;
                    }
                    let bindings = crate::keymap::resolve_event(&ev);
                    let interrupts = bindings.contains(&crate::keymap::Binding::Action(
                        crate::keymap::Action::Interrupt,
                    ));
                    if interrupts {
                        log::info!(target: "gray_repl", "turn interrupt key {ev:?}");
                    }
                    let Some(shared) = watcher_tui.as_ref() else {
                        if interrupts {
                            watch_cancel.cancel();
                            return;
                        }
                        continue;
                    };

                    let mut t = if interrupts {
                        match try_lock_tui(shared) {
                            Some(t) => t,
                            None => {
                                watch_cancel.cancel();
                                return;
                            }
                        }
                    } else {
                        lock_tui(shared)
                    };
                    if !interrupts && !t.is_task_running {
                        continue;
                    }
                    if ev.code == KeyCode::PageUp && ev.modifiers.is_empty() {
                        drop(t);
                        if let Err(e) = super::with_modal_sync(Some(shared), || {
                            crate::composer::scroll_view::run(shared)
                        }) {
                            log::warn!(target: "gray_repl", "transcript scroll: {e}");
                        }
                        continue;
                    }
                    use crate::composer::input::keys::{KeyOutcome, dispatch_bindings};
                    match dispatch_bindings(&mut t, &ev, &bindings) {
                        KeyOutcome::Edited => {
                            crate::composer::input::sync_completion(&mut t, &cwd_for_watcher);
                            let _ = t.draw();
                        }
                        KeyOutcome::Ignored
                        | KeyOutcome::Exit
                        | KeyOutcome::OpenEditor
                        | KeyOutcome::Scroll => {}
                        KeyOutcome::Clear => {
                            watch_cancel.cancel();
                            return;
                        }
                        KeyOutcome::Interrupt => {
                            let mut text = t.textarea.text().to_string();
                            for (ph, full) in &t.pending_pastes {
                                text = text.replace(ph, full);
                            }
                            let text = text.trim().to_string();
                            if text.starts_with('/') && !text.contains('\n') {
                                t.local_command = Some(text);
                                crate::composer::input::clear_draft(&mut t);
                                let _ = t.draw();
                            }
                            watch_cancel.cancel();
                            return;
                        }
                        KeyOutcome::InlineCommand(cmd) => {
                            if replaces_conversation(&cmd) {
                                refuse_mid_turn(&mut t, &cmd);
                                t.matches.clear();
                                t.sel = 0;
                                let _ = t.draw();
                                continue;
                            }
                            let local = turn_locals
                                .as_ref()
                                .filter(|l| is_turn_local_command(&cmd, &l.hooks));
                            if local.is_none() {
                                t.queued_inputs.push_back((cmd.clone(), Vec::new()));
                            }
                            crate::composer::input::sync_completion(&mut t, &cwd_for_watcher);
                            let _ = t.draw();
                            drop(t);
                            if let Some(locals) = local {
                                run_turn_local_command(locals, &cmd);
                            }
                        }
                        KeyOutcome::Command(cmd) => {
                            if replaces_conversation(&cmd) {
                                refuse_mid_turn(&mut t, &cmd);
                                t.matches.clear();
                                t.sel = 0;
                                let _ = t.draw();
                                continue;
                            }
                            if t.attachments.is_empty()
                                && let Some(locals) = turn_locals.as_ref()
                                && is_turn_local_command(&cmd, &locals.hooks)
                            {
                                t.flush_markdown();
                                t.end_thinking();
                                t.textarea.set_text("");
                                t.pending_pastes.clear();
                                t.history_idx = None;
                                t.matches.clear();
                                t.sel = 0;
                                let _ = t.draw();
                                drop(t);
                                run_turn_local_command(locals, &cmd);
                                continue;
                            }
                            t.queued_inputs.push_back((cmd, Vec::new()));
                            t.matches.clear();
                            t.sel = 0;
                            let _ = t.draw();
                        }
                        KeyOutcome::Submit => {
                            let mut text = t.textarea.text().to_string();
                            for (ph, full) in &t.pending_pastes {
                                text = text.replace(ph, full);
                            }
                            let text = text.trim().to_string();
                            if text.is_empty() && t.attachments.is_empty() {
                                continue;
                            }
                            if !crate::composer::input::attachments_ready(&mut t, &text) {
                                continue;
                            }
                            if t.attachments.is_empty() && replaces_conversation(&text) {
                                refuse_mid_turn(&mut t, &text);
                                t.matches.clear();
                                t.sel = 0;
                                let _ = t.draw();
                                continue;
                            }
                            let local = t.attachments.is_empty()
                                && turn_locals
                                    .as_ref()
                                    .is_some_and(|l| is_turn_local_command(&text, &l.hooks));
                            if local {
                                t.flush_markdown();
                                t.end_thinking();
                                t.textarea.set_text("");
                                t.pending_pastes.clear();
                                t.history_idx = None;
                                t.matches.clear();
                                t.sel = 0;
                                let _ = t.draw();
                                drop(t);
                                run_turn_local_command(
                                    turn_locals.as_ref().expect("checked above"),
                                    &text,
                                );
                                continue;
                            }
                            let attached: Vec<std::path::PathBuf> =
                                std::mem::take(&mut t.attachments);

                            let steer = attached.is_empty()
                                && matches!(
                                    super::parse_command(&text),
                                    super::ReplCommand::Prompt(_)
                                );
                            crate::prompt_history::record(&mut t.history, &text, &attached);
                            t.queued_inputs.push_back((text, attached));
                            if steer
                                && let Some(executor) =
                                    turn_locals.as_ref().and_then(|l| l.executor.as_ref())
                            {
                                executor.background_foreground_commands();
                            }
                            t.textarea.set_text("");
                            t.pending_pastes.clear();
                            t.history_idx = None;
                            t.draft = crate::composer::KilledDraft::default();
                            t.matches.clear();
                            t.sel = 0;
                            let _ = t.draw();
                        }
                    }
                }
                Event::Paste(data) => {
                    let Some(shared) = watcher_tui.as_ref() else {
                        continue;
                    };
                    let mut t = lock_tui(shared);
                    if !t.is_task_running {
                        continue;
                    }
                    t.search = None;
                    t.handle_paste(data);
                    crate::composer::input::sync_completion(&mut t, &cwd_for_watcher);
                    let _ = t.draw();
                }
                _ => {}
            }
        }
    })
}

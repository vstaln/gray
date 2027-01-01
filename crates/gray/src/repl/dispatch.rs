use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Break,
}

pub(crate) fn help_entries(hooks: &[Arc<dyn PluginHooks>]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = REGISTRY
        .iter()
        .map(|d| {
            let aliases = d
                .aliases
                .iter()
                .map(|a| format!("/{a}"))
                .collect::<Vec<_>>()
                .join(", ");
            let desc = if aliases.is_empty() {
                d.desc.to_string()
            } else {
                format!("{} ({aliases})", d.desc)
            };
            (format!("/{}", d.name), desc)
        })
        .collect();
    let mut seen: std::collections::HashSet<String> =
        REGISTRY.iter().map(|d| d.name.to_string()).collect();
    let mut entries = crate::plugin_cli::completions("");
    entries.extend(plugin_help_entries(hooks));
    for (name, description) in entries {
        if seen.insert(name.clone()) {
            out.push((format!("/{name}"), description));
        }
    }
    out
}

pub(crate) fn help_text(hooks: &[Arc<dyn PluginHooks>]) -> String {
    help_entries(hooks)
        .into_iter()
        .map(|(name, desc)| format!("  {name:<12} {desc}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn help_picker(
    shared: &crate::composer::SharedTui,
    hooks: &[Arc<dyn PluginHooks>],
) -> Option<String> {
    let items: Vec<(String, String)> = help_entries(hooks)
        .into_iter()
        .map(|(name, desc)| {
            let label = format!("{name:<12} {desc}");
            (name, label)
        })
        .collect();
    let bg = shared.lock().expect("tui lock").snapshot();
    let mut picker = super::picker::ListPicker {
        title: "Commands",
        items: &items,
        label: Box::new(|(_, label): &(String, String)| label.as_str()),
        trailing: None,
        footer: None,
        on_highlight: None,
        gap_before: None,
        selected: 0,
        current: None,
    };
    let picked = with_modal_sync(Some(shared), || {
        super::picker::run_list_picker(&mut picker, &bg)
    });
    let _ = shared.lock().expect("tui lock").draw();
    picked.ok().flatten().map(|i| items[i].0.clone())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn dispatch_command(
    cmd: ReplCommand,
    agent: &mut Option<Agent>,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &TuiOpt,
    session_state: &mut Option<SessionState>,
    session_totals: &mut SessionTotals,
    pending_command: &mut Option<ReplCommand>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    unconfigured: &mut bool,
    hide_thinking: &mut bool,
) -> anyhow::Result<Flow> {
    Dispatch {
        agent,
        config,
        cwd,
        tui,
        session_state,
        session_totals,
        pending_command,
        pending_history,
        unconfigured,
        hide_thinking,
    }
    .dispatch(cmd)
    .await
}

struct Dispatch<'a> {
    agent: &'a mut Option<Agent>,
    config: &'a mut Config,
    cwd: &'a std::path::Path,
    tui: &'a TuiOpt,
    session_state: &'a mut Option<SessionState>,
    session_totals: &'a mut SessionTotals,
    pending_command: &'a mut Option<ReplCommand>,
    pending_history: &'a mut std::sync::Arc<Vec<Message>>,
    unconfigured: &'a mut bool,
    hide_thinking: &'a mut bool,
}

struct SlashInvocation {
    hooks: Vec<Arc<dyn PluginHooks>>,
    name: String,
    argv: Vec<String>,
    raw: String,
    label: String,
}

impl Dispatch<'_> {
    async fn dispatch(&mut self, cmd: ReplCommand) -> anyhow::Result<Flow> {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        let sid = self.session_state.as_ref().map(|s| s.session_id.as_str());
        match cmd {
            ReplCommand::Empty | ReplCommand::Prompt(_) => {}
            ReplCommand::Quit => return Ok(self.quit().await),
            ReplCommand::Sys(action) => {
                handle_sys(self.config, self.cwd, action, self.agent, shared, sid).await
            }
            ReplCommand::Model(direct) => {
                handle_model(
                    self.config,
                    self.cwd,
                    direct,
                    self.agent,
                    shared,
                    sid,
                    self.hide_thinking,
                )
                .await
            }
            ReplCommand::ModelPanes(focus) => {
                if let Some(id) = super::handlers::handle_model_panes(
                    self.config,
                    self.cwd,
                    self.agent,
                    shared,
                    sid,
                    self.hide_thinking,
                    focus.as_deref(),
                )
                .await
                {
                    *self.pending_command = Some(ReplCommand::ProviderLogin(id));
                }
            }
            ReplCommand::Help => self.help(),
            ReplCommand::Hehe => self.toggle_mascot(),
            ReplCommand::Resume(args) => {
                handle_resume(
                    self.config,
                    self.cwd,
                    args,
                    self.agent,
                    self.session_state,
                    self.session_totals,
                    shared,
                    self.hide_thinking,
                )
                .await
            }
            ReplCommand::Machines(machine) => self.machines(machine),
            ReplCommand::New(initial_prompt) => self.new_session(initial_prompt).await,
            ReplCommand::Carry(note) => {
                if super::session::start_over(
                    &note,
                    self.agent.as_mut(),
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
                {
                    *self.pending_command = Some(ReplCommand::Prompt(note));
                }
            }
            ReplCommand::Control(wanted) => self.control(wanted).await,
            ReplCommand::Undo | ReplCommand::Retry => {
                if let Some(text) = handle_undo(
                    matches!(cmd, ReplCommand::Retry),
                    self.agent,
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
                {
                    *self.pending_command = Some(ReplCommand::Prompt(text));
                }
            }
            ReplCommand::UndoPick => {
                super::handlers::handle_undo_pick(
                    self.agent,
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
            }
            ReplCommand::Copy(arg) => {
                super::handlers::copy_reply(self.messages(), arg.as_deref(), shared)
            }
            ReplCommand::Export(path) => export_conversation(
                self.messages(),
                path,
                self.cwd,
                self.session_state.as_ref(),
                shared,
            ),
            ReplCommand::Last => show_last_turn(self.messages(), shared),
            ReplCommand::Cd(dir) => self.change_directory(dir),
            ReplCommand::Find(query) => {
                find_in_transcript(self.messages(), query.as_deref(), shared)
            }
            ReplCommand::Effort(level) => {
                handle_effort(
                    self.config,
                    self.cwd,
                    level,
                    self.agent,
                    shared,
                    sid,
                    self.hide_thinking,
                )
                .await
            }
            ReplCommand::Theme(arg) => run_theme(shared, arg),
            ReplCommand::Fork => self.fork().await,
            ReplCommand::Redo => {
                handle_redo(self.agent, self.session_state, self.pending_history, shared).await
            }
            ReplCommand::Compact(instructions) => {
                handle_compact(
                    self.config,
                    self.cwd,
                    instructions,
                    self.agent,
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
            }
            ReplCommand::ContextWindow(val) => {
                handle_context_window(self.config, self.cwd, self.agent, val, shared).await;
                if let Some(agent) = self.agent.as_mut()
                    && !self.config.bare
                {
                    crate::sync_context_budget(agent, self.config);
                }
            }
            ReplCommand::Settings => crate::settings::run_settings_picker(shared, self.cwd),
            ReplCommand::Jobs => self.jobs()?,
            ReplCommand::Update(arg) => {
                if arg.as_deref().map(str::trim) == Some("everything") {
                    *self.pending_command = Some(ReplCommand::Unknown("/qol update".to_string()));
                } else {
                    super::maintenance::handle_update(self.tui, arg).await;
                }
            }
            ReplCommand::Restart => super::maintenance::handle_restart(self.tui).await,
            ReplCommand::Reload => {
                super::customize::handle_reload(shared);
                if let Some(agent) = self.agent.as_mut() {
                    super::customize::reload_plugins(agent, shared).await;
                }
            }
            ReplCommand::ProviderCommand {
                cmd,
                argv,
                raw,
                provider_id,
            } => self.provider_command(cmd, argv, raw, provider_id).await,
            ReplCommand::ProviderLogin(id) => self.provider_login(id).await,
            ReplCommand::Plugin(raw) => handle_plugin_command(&raw, shared).await,
            ReplCommand::Plugins => self.plugins().await,
            ReplCommand::Unknown(cmd) => self.run_slash(cmd).await,
        }
        Ok(Flow::Continue)
    }

    async fn quit(&self) -> Flow {
        let sid = self.session_state.as_ref().map(|s| s.session_id.as_str());
        let ctx = super::jobs::session_ctx(self.cwd, sid);
        let exec = self.agent.as_ref().map(|a| a.executor_handle());
        if let Some(warning) = super::jobs::confirm_quit(exec.as_deref(), &ctx) {
            say(self.tui.as_ref().map(|(s, _)| s), &warning);
            return Flow::Continue;
        }
        if let Some((shared, stop)) = self.tui {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            shared.lock().expect("tui lock").shutdown();
        }
        print_exit_hint(self.session_state);
        crate::ask::shutdown();
        if let Some(exec) = &exec {
            super::jobs::stop_all(exec.as_ref(), &ctx).await;
        }
        shutdown_hooks(self.agent.as_ref()).await;
        Flow::Break
    }

    fn help(&mut self) {
        let hooks = self.agent.as_ref().map(|a| a.hooks()).unwrap_or_default();
        if let Some((shared, _)) = self.tui {
            shared.lock().expect("tui lock").retract_slash_echo("/help");
            if let Some(name) = help_picker(shared, hooks) {
                *self.pending_command = Some(super::parse_command(&name));
            }
        } else if crate::stdio::is_active() {
            let items = help_entries(hooks)
                .into_iter()
                .map(|(name, desc)| gray_core::agent::PickerItem {
                    id: name.clone(),
                    label: name,
                    description: Some(desc),
                    gap_before: false,
                    capture_key: None,
                })
                .collect();
            let spec = gray_core::agent::PickerSpec {
                title: "Commands".to_string(),
                items,
                selected_id: None,
                footer: None,
                enter: Some("run".to_string()),
                keys: Vec::new(),
                cursor_only: false,
            };
            crate::stdio::emit_picker("/help", &[], &spec);
        } else {
            let out = help_text(hooks);
            say(None, &crate::rule("commands"));
            say(None, &out);
        }
    }

    fn toggle_mascot(&self) {
        let tui_shared = self.tui.as_ref().map(|(s, _)| s);
        let reverting = crate::mascot::mascot_shown();
        let shown = match tui_shared {
            Some(shared) => {
                let mut t = shared.lock().expect("tui lock");
                if reverting {
                    t.pop_mascot()
                } else {
                    t.push_mascot()
                }
            }
            None => crate::mascot::print_banner(),
        };
        if !shown && !reverting {
            say(
                tui_shared,
                "graychan needs a truecolor terminal and at least 20x10 cells",
            );
        }
    }

    fn machines(&self, machine: Option<String>) {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        let picked = match (machine, shared) {
            (Some(machine), _) => Ok(Some(machine)),
            (None, Some(shared)) => with_modal_sync(Some(shared), || crate::machines::pick(shared)),
            (None, None) => {
                crate::machines::list();
                Ok(None)
            }
        };
        let done = picked.and_then(|machine| match machine {
            Some(machine) => {
                if let Some(shared) = shared {
                    shared.lock().expect("tui lock").set_modal_open(true);
                }
                let done = super::maintenance::with_terminal(shared, || {
                    let done = crate::machines::open(&machine);
                    let _ = crossterm::execute!(
                        std::io::stdout(),
                        crossterm::event::EnableBracketedPaste
                    );
                    done
                });
                if let Some(shared) = shared {
                    shared.lock().expect("tui lock").set_modal_open(false);
                }
                if done.is_ok() {
                    say(shared, &format!("Back on this computer, from {machine}"));
                }
                done
            }
            None => Ok(()),
        });
        if let Err(e) = done {
            super::say_err(shared, &format!("{e:#}"));
        }
    }

    async fn new_session(&mut self, initial_prompt: Option<String>) {
        shutdown_hooks(self.agent.as_ref()).await;
        *self.pending_history = std::sync::Arc::new(Vec::new());
        *self.session_totals = SessionTotals::default().with_pricing(self.config);
        *self.session_state = None;
        super::session::ensure_session_state(self.session_state, self.config, self.cwd).await;
        let short_id = self
            .session_state
            .as_ref()
            .map(|s| crate::resume::short_id(&s.session_id))
            .unwrap_or_default();
        let new_sid = self.session_state.as_ref().map(|s| s.session_id.clone());

        *self.agent =
            match build_agent(self.config, self.cwd, new_sid.as_ref().map(|s| s.as_str())).await {
                Ok(built) => Some(built),
                Err(e) if self.config.model.is_some() => {
                    *self.agent = None;
                    say(
                        self.tui.as_ref().map(|(s, _)| s),
                        &format!("new conversation failed: {e:#}"),
                    );
                    return;
                }
                Err(_) => None,
            };

        if let Some((shared, _)) = self.tui {
            let mut t = shared.lock().expect("tui lock");
            t.reset_usage();
            t.start_fresh_conversation();
            let detail = if !short_id.is_empty() {
                Some(format!("({short_id})"))
            } else {
                None
            };
            t.push_action("New conversation started", detail.as_deref());
            t.ensure_gap();
        } else {
            if !short_id.is_empty() {
                say(None, &format!("✓ New conversation started ({short_id})"));
            } else {
                say(None, "✓ New conversation started");
            }
        }

        if let Some(prompt_text) = initial_prompt {
            if let Some((shared, _)) = self.tui {
                shared.lock().expect("tui lock").push_user_prompt(
                    &prompt_text,
                    &[],
                    !prompt_text.starts_with('/'),
                );
            } else {
                say(
                    None,
                    &format!("{} {prompt_text}", crate::tui::arrow_glyph()),
                );
            }
            *self.pending_command = Some(ReplCommand::Prompt(prompt_text));
        }
    }

    async fn control(&mut self, wanted: Control) {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        let sid = self
            .session_state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string());
        let mut failed = None;
        if wanted.model.is_some() || wanted.effort.is_some() {
            failed = super::handlers::pick_for_chat(
                self.config,
                self.cwd,
                wanted.model.as_deref(),
                wanted.effort.as_deref(),
                self.agent,
                shared,
                sid.as_deref(),
                self.hide_thinking,
            )
            .await
            .err();
        }
        let mut asked = None;
        match wanted.step {
            ControlStep::Stay => {}
            ControlStep::Compact => {
                handle_compact(
                    self.config,
                    self.cwd,
                    None,
                    self.agent,
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
            }
            ControlStep::StartOver => {
                if !super::session::start_over(
                    &wanted.then,
                    self.agent.as_mut(),
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await
                {
                    return;
                }
            }
            ControlStep::Back => {
                asked = handle_undo(
                    true,
                    self.agent,
                    self.session_state,
                    self.pending_history,
                    shared,
                )
                .await;
                if asked.is_none() {
                    return;
                }
            }
        }
        if wanted.then.is_empty() && asked.is_none() {
            return;
        }
        let mut note = format!(
            "Your own note from before you changed this chat (the user did not write it):\n{}",
            wanted.then
        );
        if let Some(error) = failed {
            note.push_str(&format!(
                "\n\nThe model and effort stayed as they were: {error}"
            ));
        }
        use crate::composer::transcript::{command_prompt, prompt_part, typed_part};
        let prompt = match &asked {
            Some(asked) => command_prompt(
                typed_part(asked),
                &format!("{}\n\n{note}", prompt_part(asked)),
            ),
            None => command_prompt("Continuing by itself", &note),
        };
        if let Some(shared) = shared {
            shared
                .lock()
                .expect("tui lock")
                .push_user_prompt(&prompt, &[], true);
        }
        *self.pending_command = Some(ReplCommand::Prompt(prompt));
    }

    fn change_directory(&self, dir: Option<String>) {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        let Some(arg) = dir else {
            say(shared, &self.cwd.display().to_string());
            return;
        };
        let target = match arg.strip_prefix('~') {
            Some(rest) => match gray_core::paths::user_home() {
                Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
                None => std::path::PathBuf::from(&arg),
            },
            None => {
                let path = std::path::PathBuf::from(&arg);
                if path.is_absolute() {
                    path
                } else {
                    self.cwd.join(path)
                }
            }
        };
        let target = target.canonicalize().unwrap_or(target);
        if !target.is_dir() {
            say_err(shared, &format!("not a directory: {}", target.display()));
            return;
        }
        match crate::host::request_cwd(target.clone()) {
            Ok(()) => say(shared, &format!("moving to {}…", target.display())),
            Err(e) => say_err(shared, &e),
        }
    }

    async fn fork(&mut self) {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        let messages = self.messages().to_vec();
        if messages.is_empty() {
            say(shared, "nothing to fork (no conversation yet)");
            return;
        }
        let mut forked = None;
        super::session::ensure_session_state(&mut forked, self.config, self.cwd).await;
        let saved = match forked.as_ref() {
            Some(state) => {
                let mut saved = Ok(());
                for message in &messages {
                    if let Err(e) = state.store.append(&state.session_id, message).await {
                        saved = Err(e.to_string());
                        break;
                    }
                }
                saved
            }
            None => Err("no session storage available".to_string()),
        };
        if let Err(e) = saved {
            if self.session_state.is_some() {
                super::session::ensure_session_state(self.session_state, self.config, self.cwd)
                    .await;
            }
            say_err(shared, &format!("fork failed: {e}"));
            return;
        }
        *self.session_state = forked;
        let Some(state) = self.session_state.as_ref() else {
            return;
        };
        let sid = state.session_id.as_str();
        if let Some(agent) = self.agent.as_ref() {
            agent.repin_session_id(sid);
            if shared.is_some() {
                crate::host::set_background_source(Some((
                    agent.executor_handle(),
                    super::jobs::session_ctx(self.cwd, Some(sid)),
                    agent.hooks().to_vec(),
                )));
            }
        }
        let short_id = crate::resume::short_id(&state.session_id);
        if let Some(shared) = shared {
            crate::host::set_live_session(Some(sid));
            let mut t = shared.lock().expect("tui lock");
            t.push_action("Forked into a new session", Some(&format!("({short_id})")));
            t.ensure_gap();
        } else {
            say(None, &format!("✓ Forked into a new session ({short_id})"));
        }
    }

    fn jobs(&self) -> anyhow::Result<()> {
        let tui_shared = self.tui.as_ref().map(|(s, _)| s);
        let sid = self.session_state.as_ref().map(|s| s.session_id.as_str());
        let ctx = super::jobs::session_ctx(self.cwd, sid);
        let home = crate::setup::gray_home()?;
        let exec = self.agent.as_ref().map(|a| a.executor_handle());
        let hooks = self
            .agent
            .as_ref()
            .map(|a| a.hooks().to_vec())
            .unwrap_or_default();
        super::jobs::show(tui_shared, &home, exec, &hooks, ctx);
        Ok(())
    }

    async fn provider_command(
        &mut self,
        cmd: String,
        argv: Vec<String>,
        raw: String,
        provider_id: String,
    ) {
        *self.pending_command = Some(
            match super::plugin_cmds::provider_command_outcome(&provider_id, &cmd, argv, Some(raw))
                .await
            {
                Some(CommandOutcome::HostPicker { kind, arg, .. }) if kind == "model" => {
                    ReplCommand::ModelPanes(Some(arg))
                }
                Some(CommandOutcome::Prompt(prompt)) => ReplCommand::Prompt(prompt),
                Some(CommandOutcome::Panel(_))
                | Some(CommandOutcome::Picker(_))
                | Some(CommandOutcome::HostPicker { .. })
                | Some(CommandOutcome::Terminal { .. })
                | None => ReplCommand::ProviderLogin(provider_id),
                Some(CommandOutcome::Say(text)) => {
                    say(self.tui.as_ref().map(|(s, _)| s), &text);
                    return;
                }
                Some(CommandOutcome::Card { spec, .. }) => {
                    super::say_spec_card(self.tui.as_ref().map(|(s, _)| s), &spec);
                    return;
                }
            },
        );
    }

    async fn provider_login(&mut self, id: String) {
        if crate::stdio::is_active() {
            say(
                self.tui.as_ref().map(|(s, _)| s),
                "provider sign-in needs Gray in a terminal: sign in there once, then choose the model here",
            );
            return;
        }
        let preselect = Some(id);
        let bg = self
            .tui
            .as_ref()
            .map(|(shared, _)| shared.lock().expect("tui lock").snapshot());
        let result = with_modal_sync(self.tui.as_ref().map(|(s, _)| s), || {
            crate::setup::run_connect_modal_for(self.config, bg.as_ref(), preselect.as_deref())
        });
        match result {
            Ok(crate::setup::ConnectOutcome::Connected) => {
                *self.unconfigured = false;
                push_provider_connected(self.config, self.tui, Some(self.hide_thinking));
                super::handlers::switch_agent_model(
                    self.agent,
                    self.config,
                    self.cwd,
                    self.session_state.as_ref().map(|s| s.session_id.as_str()),
                    self.tui.as_ref().map(|(s, _)| s),
                )
                .await;
            }

            Ok(crate::setup::ConnectOutcome::Removed(name)) => {
                reload_agent(
                    self.agent,
                    self.config,
                    self.cwd,
                    self.session_state.as_ref().map(|s| s.session_id.as_str()),
                    self.tui.as_ref().map(|(s, _)| s),
                )
                .await;
                say(
                    self.tui.as_ref().map(|(s, _)| s),
                    &format!("removed {name}"),
                );
            }
            Ok(crate::setup::ConnectOutcome::Dismissed) => {
                if let Some((shared, _)) = self.tui {
                    let mut t = shared.lock().expect("tui lock");

                    t.ensure_gap();
                    let _ = t.draw();
                }
            }
            Err(e) => {
                super::notice::tell(
                    self.tui.as_ref().map(|(shared, _)| shared),
                    "Provider error",
                    &e.to_string(),
                    true,
                    &format!("provider error: {e}"),
                );
            }
        }
    }

    async fn plugins(&self) {
        let tui_shared = self.tui.as_ref().map(|(s, _)| s);
        if tui_shared.is_none() {
            say(tui_shared, &crate::plugin_status::table().await);
        } else {
            let bg = tui_shared.map(|s| s.lock().expect("tui lock").snapshot());
            let changed = with_modal_sync(tui_shared, || {
                crate::setup::run_plugins_manager(bg.as_ref())
            });
            match changed {
                Ok(true) => say(tui_shared, "plugins updated"),
                Ok(false) => {
                    if let Some(shared) = tui_shared {
                        let mut t = shared.lock().expect("tui lock");
                        if !t.retract_slash_echo("/plugins") {
                            let _ = t.draw();
                        }
                    }
                }
                Err(e) => say_err(tui_shared, &format!("plugins manager failed: {e}")),
            }
        }
    }

    fn messages(&self) -> &[Message] {
        self.agent
            .as_ref()
            .map_or(self.pending_history.as_slice(), |a| a.messages())
    }

    async fn prepare_plugin_agent(&mut self) -> bool {
        if self.agent.is_none() && self.config.model.is_some() {
            super::session::ensure_session_state(self.session_state, self.config, self.cwd).await;
            let sid = self.session_state.as_ref().map(|s| s.session_id.as_str());
            match build_agent(self.config, self.cwd, sid).await {
                Ok(built) => {
                    if self.tui.is_some() || crate::stdio::is_active() {
                        crate::host::set_live_session(sid);
                        crate::host::set_live_provider(Some(built.provider_handle()));
                    }
                    *self.agent = Some(
                        built.with_messages(super::take_pending_history(self.pending_history)),
                    );
                }
                Err(e) => {
                    say(self.tui.as_ref().map(|(s, _)| s), &format!("{e:#}"));
                    return false;
                }
            }
        }
        if let Some(a) = self.agent.as_ref() {
            super::session::ensure_session_state(self.session_state, self.config, self.cwd).await;
            if let Some(state) = self.session_state.as_ref() {
                a.repin_session_id(state.session_id.as_str());
            }
        }
        true
    }

    async fn run_slash(&mut self, cmd: String) {
        if !self.prepare_plugin_agent().await {
            return;
        }
        let hooks: Vec<Arc<dyn PluginHooks>> = self
            .agent
            .as_ref()
            .map(|a| a.hooks().to_vec())
            .unwrap_or_default();
        let Some((name, argv, raw)) = split_plugin_command(&cmd) else {
            say(
                self.tui.as_ref().map(|(s, _)| s),
                "invalid plugin command: check quotes and escapes",
            );
            return;
        };
        let mut handled = name == "/btw" && super::key_watcher::is_turn_local_command(&cmd, &hooks);
        let label = format!("Running {name}");
        let mut outcome = match super::with_busy(
            self.tui.as_ref().map(|(s, _)| s),
            &label,
            self.cwd,
            run_plugin_command(&hooks, &name, argv.clone(), Some(raw.clone())),
        )
        .await
        {
            Some(outcome) => outcome,
            None => {
                say(self.tui.as_ref().map(|(s, _)| s), "cancelled");
                return;
            }
        };
        if matches!(
            outcome,
            Some(
                CommandOutcome::Panel(_)
                    | CommandOutcome::Picker(_)
                    | CommandOutcome::HostPicker { .. }
            )
        ) && let Some((shared, _)) = self.tui.as_ref()
        {
            shared
                .lock()
                .expect("tui lock")
                .retract_slash_echo(cmd.trim());
        }

        let invocation = SlashInvocation {
            hooks,
            name,
            argv,
            raw,
            label,
        };
        while let Some(oc) = outcome.take() {
            outcome = self.apply_outcome(&cmd, &invocation, oc).await;
            handled = true;
        }
        if !handled {
            self.fallback(&cmd, &invocation).await;
        }
    }

    async fn apply_outcome(
        &mut self,
        cmd: &str,
        invocation: &SlashInvocation,
        oc: CommandOutcome,
    ) -> Option<CommandOutcome> {
        match oc {
            CommandOutcome::Say(text) => {
                say(self.tui.as_ref().map(|(s, _)| s), &text);
            }

            CommandOutcome::Card { spec, .. } => {
                super::say_spec_card(self.tui.as_ref().map(|(s, _)| s), &spec);
            }

            CommandOutcome::Prompt(prompt) => {
                *self.pending_command = Some(ReplCommand::Prompt(
                    crate::composer::transcript::command_prompt(cmd, &prompt),
                ));
            }

            CommandOutcome::HostPicker { kind, arg, .. } if kind == "model" => {
                *self.pending_command = Some(ReplCommand::ModelPanes(Some(arg)));
            }

            CommandOutcome::HostPicker { kind, arg, .. } if kind == "slash" => {
                let typed = |note: String| crate::composer::transcript::command_prompt(cmd, &note);
                *self.pending_command = Some(match super::parse_command(&arg) {
                    ReplCommand::Carry(note) => ReplCommand::Carry(typed(note)),
                    ReplCommand::New(note) => ReplCommand::New(note.map(typed)),
                    command => command,
                });
            }

            CommandOutcome::Terminal {
                argv: cmd_argv,
                text,
            } => self.run_terminal(&invocation.name, cmd_argv, text).await,
            CommandOutcome::HostPicker { kind, text, .. } if kind == "theme" => {
                let tui_shared = self.tui.as_ref().map(|(s, _)| s);
                if let Some(shared) = tui_shared {
                    theme_picker(shared);
                } else if let Some(text) = text {
                    say(None, &text);
                }
            }

            CommandOutcome::HostPicker { kind, arg, text } if kind == "action" => {
                composer_action(self.tui.as_ref().map(|(s, _)| s), &arg, text);
            }

            CommandOutcome::HostPicker { kind, text, .. } => {
                let msg = text.unwrap_or_else(|| format!("unknown host picker `{kind}`"));
                say(self.tui.as_ref().map(|(s, _)| s), &msg);
            }

            CommandOutcome::Panel(spec) => self.show_panel(invocation, spec),
            CommandOutcome::Picker(spec) => return self.pick(invocation, spec).await,
        }
        None
    }

    async fn run_terminal(&mut self, name: &str, cmd_argv: Vec<String>, text: Option<String>) {
        let shared = self.tui.as_ref().map(|(s, _)| s);
        use std::io::IsTerminal as _;
        match cmd_argv.split_first() {
            Some((prog, rest))
                if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() =>
            {
                let before =
                    gray_core::paths::gray_home().map(|h| crate::plugin_cli::installed_names(&h));
                let modal = shared.is_some() && rest.iter().any(|a| a == "--gray-modal");
                let bg = modal
                    .then(|| shared.map(|s| s.lock().expect("tui lock").snapshot()))
                    .flatten();
                let status = if modal {
                    with_modal_sync(shared, || {
                        super::maintenance::run_modal_child(prog, rest, bg.as_ref())
                    })
                } else {
                    with_modal_sync(shared, || {
                        super::maintenance::with_terminal(shared, || {
                            let mut child = std::process::Command::new(prog);
                            child
                                .args(rest)
                                .env("GRAY_MODAL_THEME", super::maintenance::modal_theme_env());
                            if let Ok(exe) = crate::update::exe_watch::on_disk_exe() {
                                child.env("GRAY_EXE", exe);
                            }
                            child.status()
                        })
                    })
                };
                match status {
                    Ok(s) if s.success() => {}
                    Ok(s) => say(shared, &format!("{name} exited: {s}")),
                    Err(e) => say(shared, &format!("{name}: {e}")),
                }
                if gray_core::paths::gray_home().map(|h| crate::plugin_cli::installed_names(&h))
                    != before
                {
                    let sid = self.session_state.as_ref().map(|s| s.session_id.as_str());
                    if reload_agent(self.agent, self.config, self.cwd, sid, shared).await {
                        say(shared, "plugins changed, reloaded");
                    }
                }
                self.resume_pending().await;
            }
            _ => say(
                shared,
                &text.unwrap_or_else(|| format!("{name} needs an interactive terminal")),
            ),
        }
    }

    async fn resume_pending(&mut self) {
        let pending = gray_sessions::session_store::default_root()
            .and_then(|r| r.parent().map(|h| h.join("pending-resume")));
        if let Some(path) = pending
            && let Ok(sid) = std::fs::read_to_string(&path)
        {
            let _ = std::fs::remove_file(&path);
            let sid = sid.trim().to_string();
            if !sid.is_empty() {
                handle_resume(
                    self.config,
                    self.cwd,
                    ResumeArgs {
                        target: Some(sid),
                        last: false,
                        all: true,
                        window: None,
                    },
                    self.agent,
                    self.session_state,
                    self.session_totals,
                    self.tui.as_ref().map(|(s, _)| s),
                    self.hide_thinking,
                )
                .await;
            }
        }
    }

    fn show_panel(&self, invocation: &SlashInvocation, spec: gray_core::agent::PanelSpec) {
        let SlashInvocation {
            hooks,
            name,
            argv,
            raw,
            ..
        } = invocation;
        let tui_shared = self.tui.as_ref().map(|(s, _)| s);
        if let Some(shared) = tui_shared {
            let pages = super::pager::pages_from_spec(&spec);
            if pages.is_empty() {
                say_lines(tui_shared, super::pager::spec_lines(&spec));
            } else {
                let bg = shared.lock().expect("tui lock").snapshot();
                let mut refresh: Option<Box<dyn FnMut() -> Vec<super::pager::PagerPage>>> =
                    spec.refreshable.then(|| {
                        let hooks = hooks.clone();
                        let name = name.clone();
                        let argv = argv.clone();
                        let raw = raw.clone();
                        Box::new(move || {
                            let out = tokio::task::block_in_place(|| {
                                tokio::runtime::Handle::current().block_on(run_plugin_command(
                                    &hooks,
                                    &name,
                                    argv.clone(),
                                    Some(raw.clone()),
                                ))
                            });
                            super::pager::pages_from_outcome(out)
                        })
                            as Box<dyn FnMut() -> Vec<super::pager::PagerPage>>
                    });
                let r = {
                    let refresh = refresh.as_deref_mut();
                    with_modal_sync(tui_shared, move || {
                        super::pager::run_pager(pages, refresh, &bg, false)
                    })
                };
                if r.is_err() {
                    say_lines(tui_shared, super::pager::spec_lines(&spec));
                }
            }
        } else if crate::stdio::is_active() {
            let base_argv = super::picker::strip_pick_argv(argv);
            crate::stdio::emit_panel(name, &base_argv, &spec);
        } else {
            say_lines(None, super::pager::spec_lines(&spec));
        }
    }

    async fn pick(
        &self,
        invocation: &SlashInvocation,
        spec: gray_core::agent::PickerSpec,
    ) -> Option<CommandOutcome> {
        let SlashInvocation {
            hooks,
            name,
            argv,
            raw,
            label,
        } = invocation;
        let tui_shared = self.tui.as_ref().map(|(s, _)| s);
        if let Some(shared) = tui_shared {
            if spec.items.is_empty() {
                say_lines(tui_shared, super::picker::spec_lines(&spec));
            } else {
                match super::picker::run_spec_picker(shared, &spec) {
                    Ok(Some(id)) => {
                        let picked = super::picker::pick_argv(argv, &id);
                        let picked_raw = format!("{raw} --pick {id}").trim_start().to_string();
                        return super::with_busy(
                            tui_shared,
                            label,
                            self.cwd,
                            run_plugin_command(hooks, name, picked.clone(), Some(picked_raw)),
                        )
                        .await
                        .flatten();
                    }
                    Ok(None) => {}
                    Err(_) => {
                        say_lines(tui_shared, super::picker::spec_lines(&spec));
                    }
                }
            }
        } else if crate::stdio::is_active() && !spec.items.is_empty() {
            let base_argv = super::picker::strip_pick_argv(argv);
            crate::stdio::emit_picker(name, &base_argv, &spec);
        } else {
            say_lines(None, super::picker::spec_lines(&spec));
        }
        None
    }

    async fn fallback(&self, cmd: &str, invocation: &SlashInvocation) {
        let SlashInvocation {
            label, name, argv, ..
        } = invocation;
        match super::with_busy(
            self.tui.as_ref().map(|(s, _)| s),
            label,
            self.cwd,
            crate::plugin_cli::capture_slash(name.trim_start_matches('/'), argv),
        )
        .await
        {
            None => {
                say(self.tui.as_ref().map(|(s, _)| s), "cancelled");
            }
            Some(Ok(Some(text))) => {
                say(self.tui.as_ref().map(|(s, _)| s), text.trim_end());
                return;
            }
            Some(Err(e)) => {
                say(
                    self.tui.as_ref().map(|(s, _)| s),
                    &format!("plugin command failed: {e}"),
                );
                return;
            }
            Some(Ok(None)) => {}
        }
        say(
            self.tui.as_ref().map(|(s, _)| s),
            &format!("unknown command '{cmd}' — type /help for available commands"),
        );
    }
}

fn find_in_transcript(
    messages: &[Message],
    query: Option<&str>,
    tui: Option<&crate::composer::SharedTui>,
) {
    use gray_core::message::{ContentBlock, Role};
    let Some(query) = query.map(str::trim).filter(|q| !q.is_empty()) else {
        say(tui, "usage: /find <text>");
        return;
    };
    let needle = query.to_lowercase();
    let mut hits: Vec<String> = Vec::new();
    let mut push = |label: &str, text: &str| {
        for line in text.lines() {
            let line = line.trim_end();
            if line.trim().is_empty() || !line.to_lowercase().contains(&needle) {
                continue;
            }
            let short: String = line.chars().take(240).collect();
            hits.push(format!("{label}: {short}"));
        }
    };
    for message in messages {
        let role = match message.role {
            Role::User => "you",
            Role::Assistant => "gray",
            Role::System => continue,
        };
        for block in &message.content {
            match block {
                ContentBlock::Text { text } => push(role, text),
                ContentBlock::Thinking { text, .. } => push("thinking", text),
                ContentBlock::ToolUse { name, args, .. } => {
                    push("tool", &format!("{name} {args}"));
                }
                ContentBlock::ToolResult { content, .. } => push("tool", content),
                _ => {}
            }
        }
    }
    if hits.is_empty() {
        say(tui, &format!("no match for '{query}' in the transcript"));
        return;
    }
    let total = hits.len();
    let shown: Vec<String> = hits.into_iter().take(200).collect();
    let mut text = shown.join("\n");
    if total > shown.len() {
        text.push_str(&format!("\n… and {} more", total - shown.len()));
    }
    say(tui, &text);
}

pub(crate) fn export_markdown(messages: &[Message]) -> String {
    use gray_core::message::Role;
    let mut out = String::new();
    let mut last = "";
    for message in messages {
        let blocks: Vec<String> = message.content.iter().filter_map(export_block).collect();
        if blocks.is_empty() {
            continue;
        }
        let heading = match message.role {
            Role::User if message.injected && message.text_content().contains("<summary>\n") => {
                "Summary of earlier conversation"
            }
            _ if message.injected => continue,
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::System => continue,
        };
        if heading != last {
            out.push_str(&format!("## {heading}\n\n"));
            last = heading;
        }
        for block in blocks {
            out.push_str(&block);
            out.push_str("\n\n");
        }
    }
    out.truncate(out.trim_end().len());
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

fn export_block(block: &gray_core::message::ContentBlock) -> Option<String> {
    use gray_core::message::ContentBlock;
    match block {
        ContentBlock::Text { text } => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        }
        ContentBlock::Thinking { text, .. } => {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            let quoted: Vec<String> = text.lines().map(|l| format!("> {l}")).collect();
            Some(format!("> **Thinking**\n>\n{}", quoted.join("\n")))
        }
        ContentBlock::ToolUse { name, args, .. } => {
            let body = serde_json::to_string_pretty(args).unwrap_or_else(|_| args.to_string());
            Some(format!(
                "**Tool call: `{name}`**\n\n{}",
                export_fence(&body, "json")
            ))
        }
        ContentBlock::ToolResult {
            content, is_error, ..
        } => {
            let label = if *is_error {
                "**Tool result (error)**"
            } else {
                "**Tool result**"
            };
            let body = content.trim_end();
            if body.is_empty() {
                return Some(label.to_string());
            }
            Some(format!("{label}\n\n{}", export_fence(body, "")))
        }
        ContentBlock::Image { media_type, .. } | ContentBlock::Media { media_type, .. } => {
            Some(format!("*[{media_type} attachment]*"))
        }
        ContentBlock::StructuredInput { kind, .. } => Some(format!("*[input: {kind}]*")),
    }
}

fn export_fence(body: &str, lang: &str) -> String {
    let longest = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{lang}\n{body}\n{fence}")
}

fn export_conversation(
    messages: &[Message],
    path: Option<std::path::PathBuf>,
    cwd: &std::path::Path,
    session_state: Option<&SessionState>,
    tui: Option<&crate::composer::SharedTui>,
) {
    let markdown = export_markdown(messages);
    if markdown.is_empty() {
        say(tui, "nothing to export (no conversation yet)");
        return;
    }
    if path.as_deref() == Some(std::path::Path::new("clip")) {
        match crate::composer::input::copy_text(&markdown) {
            Ok(how) => say(tui, &format!("\u{2713} copied conversation{}", how.note())),
            Err(e) => say_err(tui, &format!("export failed: {e}")),
        }
        return;
    }
    let path = path.unwrap_or_else(|| {
        let id = session_state
            .map(|s| crate::resume::short_id(&s.session_id))
            .unwrap_or_else(|| "session".to_string());
        std::path::PathBuf::from(format!("gray-{id}.md"))
    });
    let path = match (path.strip_prefix("~"), gray_core::paths::user_home()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => cwd.join(path),
    };
    match std::fs::write(&path, markdown) {
        Ok(()) => say(tui, &format!("exported to {}", path.display())),
        Err(e) => say_err(tui, &format!("export failed: {}: {e}", path.display())),
    }
}

const LAST_TURN_TOOL_TABS: usize = 8;
const LAST_TURN_PAGE_LINES: usize = 4000;
const LAST_TURN_TAB_CHARS: usize = 18;

fn last_turn_lines(
    text: &str,
    width: usize,
    color: ratatui::style::Color,
) -> Vec<ratatui::text::Line<'static>> {
    use ratatui::style::Style;
    use ratatui::text::{Line, Span};
    let text = crate::tui::strip_ansi(text);
    let all: Vec<&str> = text.lines().collect();
    let skipped = all.len().saturating_sub(LAST_TURN_PAGE_LINES);
    all[skipped..]
        .iter()
        .flat_map(|line| {
            let shown = line.trim_end_matches('\r').rsplit('\r').next();
            crate::composer::transcript::wrap_styled_line(
                Line::from(Span::styled(
                    shown.unwrap_or_default().replace('\t', "    "),
                    Style::default().fg(color),
                )),
                width,
            )
        })
        .collect()
}

fn last_turn_tab(name: &str, args: Option<&serde_json::Value>) -> String {
    use gray_tools::shell::label::{core_command, headline};
    let arg = |key: &str| args.and_then(|a| a.get(key)).and_then(|v| v.as_str());
    let label = match (name, arg("command"), arg("path")) {
        ("bash", Some(full), _) => core_command(headline(full)).command.to_string(),
        (_, _, Some(path)) => {
            let file = std::path::Path::new(path).file_name();
            format!("{name} {}", file.unwrap_or_default().to_string_lossy())
        }
        _ => String::new(),
    };
    let label = label.lines().next().unwrap_or_default().trim();
    if label.is_empty() {
        return name.to_string();
    }
    let short: String = label.chars().take(LAST_TURN_TAB_CHARS).collect();
    if short.len() < label.len() {
        format!("{}…", short.trim_end())
    } else {
        short
    }
}

fn last_turn_pages(messages: &[Message]) -> Vec<super::pager::PagerPage> {
    use gray_core::message::{ContentBlock, Role};
    use ratatui::text::Line;

    let start = messages
        .iter()
        .rposition(|m| {
            m.role == Role::User
                && !m.injected
                && !m
                    .content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::ToolResult { .. }))
        })
        .unwrap_or(0);
    let turn = &messages[start..];
    let theme = crate::theme::theme();
    let width = crossterm::terminal::size()
        .map_or(84, |(cols, _)| usize::from(cols.saturating_sub(6)))
        .clamp(20, 84);

    let mut calls = std::collections::HashMap::new();
    let mut tools = Vec::new();
    let mut reply = Vec::new();
    for message in turn {
        if message.role == Role::Assistant {
            let text = message.text_content();
            if !text.trim().is_empty() {
                reply.push(text.trim().to_string());
            }
        }
        for block in &message.content {
            match block {
                ContentBlock::ToolUse { id, name, args, .. } => {
                    calls.insert(id.as_str(), (name.as_str(), args));
                }
                ContentBlock::ToolResult {
                    id,
                    content,
                    is_error,
                    ..
                } => {
                    let (name, args) = calls
                        .get(id.as_str())
                        .map_or(("tool", None), |(n, a)| (*n, Some(*a)));
                    let shown = args.map(ToString::to_string).unwrap_or_default();
                    let mut lines = last_turn_lines(&shown, width, theme.text_dim);
                    lines.push(Line::default());
                    let color = if *is_error {
                        theme.error
                    } else {
                        theme.text_body
                    };
                    lines.extend(last_turn_lines(content, width, color));
                    tools.push((last_turn_tab(name, args), lines));
                }
                _ => {}
            }
        }
    }

    let mut pages = Vec::new();
    if !reply.is_empty() {
        pages.push(super::pager::PagerPage {
            tab: "Reply".to_string(),
            lines: last_turn_lines(&reply.join("\n\n"), width, theme.text_body),
        });
    }
    if tools.len() > LAST_TURN_TOOL_TABS {
        let mut lines = Vec::new();
        for (i, (name, output)) in tools.into_iter().enumerate() {
            let header = format!("── {} {name} ──", i + 1);
            lines.extend(last_turn_lines(&header, width, theme.accent));
            lines.extend(output);
            lines.push(Line::default());
        }
        lines.drain(..lines.len().saturating_sub(LAST_TURN_PAGE_LINES));
        pages.push(super::pager::PagerPage {
            tab: "Tools".to_string(),
            lines,
        });
    } else {
        pages.extend(
            tools
                .into_iter()
                .map(|(tab, lines)| super::pager::PagerPage { tab, lines }),
        );
    }
    pages
}

fn show_last_turn(messages: &[Message], tui: Option<&crate::composer::SharedTui>) {
    let Some(shared) = tui else {
        say(None, "/last needs an interactive terminal");
        return;
    };
    let pages = last_turn_pages(messages);
    if pages.is_empty() {
        say(tui, "nothing to show (no reply or tool output yet)");
        return;
    }
    let bg = shared.lock().expect("tui lock").snapshot();
    let shown = with_modal_sync(tui, || {
        super::pager::run_pager(
            pages,
            None::<&mut fn() -> Vec<super::pager::PagerPage>>,
            &bg,
            false,
        )
    });
    if let Err(e) = shown {
        say(tui, &format!("pager: {e}"));
    }
    let _ = shared.lock().expect("tui lock").draw();
}

#[allow(clippy::too_many_arguments)]
async fn handle_effort(
    config: &mut Config,
    cwd: &std::path::Path,
    level: Option<String>,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    hide_thinking: &mut bool,
) {
    let accepted = crate::setup::row_levels(
        &crate::setup::variants::models_scope(config),
        config.model.as_deref().unwrap_or_default(),
        config.fast_mode == Some(true),
        &config.model_parts,
    );
    let usage = format!("usage: /effort [{}]", accepted.join("|"));
    let Some(level) = level.map(|l| l.to_lowercase()) else {
        let current = config.thinking_effort.as_deref().unwrap_or("default");
        say(tui, &format!("thinking effort: {current}\n{usage}"));
        return;
    };
    if !accepted.contains(&level.as_str()) {
        let model = config.model.as_deref().unwrap_or("this model");
        say(
            tui,
            &format!("{model} does not take effort {level}\n{usage}"),
        );
        return;
    }
    let effort = level;
    config.thinking_effort = Some(effort.clone());
    if std::env::var_os("GRAY_THINKING_EFFORT").is_none() {
        let saved = super::handlers::default_choice_path().map_or(Ok(()), |path| {
            let _lock = crate::setup::lock_saved_config_at(&path).map_err(|e| format!("{e:#}"))?;
            let mut saved = crate::setup::load_saved_config_at(&path);
            saved.remember_effort(
                &crate::setup::effort_memory_key(
                    &config.provider_id,
                    &config.base_url,
                    config.model.as_deref().unwrap_or_default(),
                ),
                &effort,
            );
            saved.thinking_effort = Some(effort.clone());
            crate::setup::save_saved_config_at(&path, &saved).map_err(|e| format!("{e:#}"))
        });
        if let Err(e) = saved {
            say_err(tui, &format!("effort not saved: {e}"));
        }
    }
    *hide_thinking = config.reasoning_hidden();
    if let Some(shared) = tui {
        let mut t = shared.lock().expect("tui lock");
        t.set_thinking_effort(crate::setup::effort_chip(&effort, config));
        t.set_hide_thinking(*hide_thinking);
    }
    say(tui, &format!("✓ Thinking effort set to {effort}"));
    if agent.is_some() {
        super::handlers::switch_agent_model(agent, config, cwd, session_id, tui).await;
    }
}

pub(crate) fn theme_picker(shared: &crate::composer::SharedTui) {
    let tui_shared = Some(shared);
    let bg = shared.lock().expect("tui lock").snapshot();
    match with_modal_sync(tui_shared, || crate::setup::run_theme_picker(Some(&bg))) {
        Ok(Some(name)) => apply_theme(tui_shared, &name),
        Ok(None) => {}
        Err(e) => say(tui_shared, &format!("theme picker: {e}")),
    }
}

pub(super) fn run_theme(tui_shared: Option<&crate::composer::SharedTui>, arg: Option<String>) {
    match (arg, tui_shared) {
        (None, Some(shared))
            if crate::theme::themes_dir().is_ok_and(|dir| {
                crate::theme::list_themes_in(&dir)
                    .iter()
                    .any(|name| !crate::theme::is_builtin_name(name))
            }) =>
        {
            theme_picker(shared)
        }
        (arg, shared) => apply_theme(shared, arg.as_deref().unwrap_or_default()),
    }
}

fn apply_theme(tui_shared: Option<&crate::composer::SharedTui>, arg: &str) {
    match (
        crate::theme::themes_dir(),
        crate::setup::saved_config_path(),
    ) {
        (Ok(themes_dir), Ok(config_path)) => {
            let active = crate::theme::active_theme_name();
            let outcome = super::customize::theme_command(
                Some(arg),
                active.as_deref(),
                &themes_dir,
                &config_path,
            );
            if let (Some((theme, saved_name)), Some(shared)) = (outcome.apply.clone(), tui_shared) {
                let name = saved_name.clone().unwrap_or_else(|| "gray".to_string());
                crate::theme::set_theme(theme, saved_name.as_deref());
                use ratatui::style::{Modifier, Style};
                use ratatui::text::{Line, Span};
                let th = crate::theme::theme();
                let header = Line::from(vec![
                    Span::styled(
                        format!("{} ", crate::tui::glyph("\u{2b22}", "#")),
                        Style::default().fg(th.success).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        "Theme ",
                        Style::default()
                            .fg(th.text_body)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(name, Style::default().fg(th.accent)),
                ]);
                let mut body = vec![Line::from(crate::theme::swatch_spans(&th))];
                body.extend(crate::setup::theme_modal::specimen_lines());
                body.extend(
                    outcome.message.lines().skip(1).map(|l| {
                        Line::styled(l.trim().to_string(), Style::default().fg(th.text_dim))
                    }),
                );
                if let Some(i) = outcome.message.find(" — ") {
                    body.push(Line::styled(
                        outcome.message[i + 5..]
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                        Style::default().fg(th.error),
                    ));
                }
                let mut t = shared.lock().expect("tui lock");
                t.repaint_for_palette();
                t.push_tool_box_lines(vec![header], body, Vec::new());
                let _ = t.draw();
            } else {
                if let Some((theme, saved_name)) = outcome.apply {
                    crate::theme::set_theme(theme, saved_name.as_deref());
                }
                say(tui_shared, &outcome.message);
            }
        }
        (Err(e), _) | (_, Err(e)) => {
            say(tui_shared, &format!("could not resolve gray home: {e}"));
        }
    }
}

pub(crate) fn composer_action(
    tui: Option<&crate::composer::SharedTui>,
    key: &str,
    text: Option<String>,
) {
    let started = tui.is_some_and(|s| s.lock().expect("tui lock").start_action_for_key(key));
    if !started {
        let msg = text.unwrap_or_else(|| format!("no composer action is bound to {key}"));
        say(tui, &msg);
    }
}

use super::*;

static EXIT_SESSION: StdMutex<Option<String>> = StdMutex::new(None);

static RESUME_TRAILER: StdMutex<Option<String>> = StdMutex::new(None);

pub(crate) fn wire_prefix_fingerprint(agent: &mut gray_core::Agent, state: &super::SessionState) {
    let path = state
        .store
        .root_dir()
        .join(format!("{}.prefix", state.session_id.as_str()));
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(fp) = serde_json::from_str::<gray_core::prefix_guard::Fingerprint>(&text)
    {
        agent.seed_prefix_fingerprint(fp, state.session_id.as_str());
    }
    agent.set_prefix_fp_sink(Some(std::sync::Arc::new(move |fp| {
        if let Ok(json) = serde_json::to_string(fp) {
            let _ = std::fs::write(&path, json);
        }
    })));
}

pub(crate) fn note_prefix_warm(sid: &str) {
    if let Some(root) = default_root()
        && let Ok(file) = std::fs::File::options()
            .write(true)
            .open(root.join(format!("{sid}.prefix")))
    {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

fn prefix_idle(state: &super::SessionState) -> Option<std::time::Duration> {
    let path = state
        .store
        .root_dir()
        .join(format!("{}.prefix", state.session_id.as_str()));
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|sent| sent.elapsed().ok())
}

pub(crate) fn trim_if_cold(agent: &mut gray_core::Agent, state: &super::SessionState) {
    let Some(idle) = prefix_idle(state) else {
        return;
    };
    let warmed = agent
        .warm_refreshed()
        .lock()
        .ok()
        .and_then(|at| at.map(|at| at.elapsed()));
    let idle = warmed.map_or(idle, |warmed| warmed.min(idle));
    if idle < crate::cache::idle_life() && !agent.sent_to_another_model() {
        return;
    }
    let saved = agent.mask_stale_tool_output();
    if saved > 0 {
        log::info!(target: "gray_agent", "cold chat: trimmed about {saved} tokens of old tool output");
    }
}

fn choice_path(root: &Path, sid: &str) -> std::path::PathBuf {
    root.join(format!("{sid}.system.json"))
}

fn read_choice(path: &Path) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_choice(path: &Path, choice: &serde_json::Value) {
    if let Err(e) = std::fs::write(path, choice.to_string()) {
        log::warn!(target: "gray_repl", "could not save the model of this chat: {e}");
    }
}

fn choice_of(agent: &gray_core::Agent, config: &Config) -> serde_json::Value {
    let provider = agent.provider_handle();
    let wire = provider.model_id();
    let model = config.model.as_deref().unwrap_or(wire);
    let mut choice = serde_json::json!({
        "model": model,
        "provider_id": config.provider_id,
        "base_url": config.base_url,
        "effort": config.thinking_effort,
        "fast": config.fast_mode,
    });
    if !config.model_parts.is_empty() {
        choice["parts"] = serde_json::json!(config.model_parts);
    }
    if wire != model {
        choice["wire_model"] = serde_json::json!(wire);
    }
    choice
}

fn same_choice_model(saved: &serde_json::Value, choice: &serde_json::Value) -> bool {
    (saved["model"] == choice["model"] && saved["parts"] == choice["parts"])
        || (choice["wire_model"].is_string() && saved["model"] == choice["wire_model"])
}

pub(crate) fn remember_choice(agent: &gray_core::Agent, config: &Config, sid: &str) {
    let Some(root) = default_root() else { return };
    if !root.join(format!("{sid}.jsonl")).exists() {
        return;
    }
    let path = choice_path(&root, sid);
    let saved = read_choice(&path);
    let mut choice = choice_of(agent, config);
    if same_choice_model(&saved, &choice) {
        for key in ["system", "tools"] {
            if !saved[key].is_null() {
                choice[key] = saved[key].clone();
            }
        }
    }
    if saved != choice {
        write_choice(&path, &choice);
    }
}

pub(crate) fn adopt_choice(config: &mut Config, root: &Path, sid: &str) -> Result<(), String> {
    let saved = read_choice(&choice_path(root, sid));
    let word = |key: &str| saved[key].as_str().filter(|word| !word.is_empty());
    let Some(model) = word("model") else {
        return Ok(());
    };
    let Some(provider) = word("provider_id").or_else(|| word("base_url")) else {
        return Ok(());
    };
    let parts: crate::setup::variants::Parts = saved
        .get("parts")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default();
    let serving = match config.uses_plugin_credentials() {
        true => config.provider_id == provider,
        false => config.base_url == provider,
    };
    let mut picked = config.clone();
    if !serving {
        crate::setup::select_cli_provider(&mut picked, provider, Some(model), !parts.is_empty())
            .map_err(|e| format!("{e:#}"))?;
    }
    if !parts.is_empty() {
        picked.model_parts = parts;
    } else if serving && picked.model.as_deref() != Some(model) {
        picked.model_parts.clear();
    }
    super::handlers::apply_model_selection_at(
        &mut picked,
        model,
        word("effort"),
        saved["fast"].as_bool(),
        None,
    )?;
    *config = picked;
    crate::setup::set_active_model_provider(config);
    crate::config::export_provider_env(config);
    Ok(())
}

pub(crate) fn freeze_system_prompt(
    agent: &mut gray_core::Agent,
    state: &super::SessionState,
    config: &Config,
) {
    let path = choice_path(state.store.root_dir(), state.session_id.as_str());
    let fresh = agent.system_prompt().to_string();
    let mut choice = choice_of(agent, config);
    let saved = read_choice(&path);
    let frozen = saved["system"]
        .as_str()
        .filter(|_| same_choice_model(&saved, &choice))
        .map(str::to_string);
    choice["system"] = serde_json::json!(frozen.as_deref().unwrap_or(&fresh));
    let sent_tools = (same_choice_model(&saved, &choice)
        && prefix_idle(state).is_some_and(|idle| idle < crate::cache::idle_life()))
    .then(|| serde_json::from_value(saved["tools"].clone()).ok())
    .flatten();
    agent.keep_sent_tools(sent_tools.unwrap_or_default());
    choice["tools"] = serde_json::json!(agent.request_tools());
    if saved != choice {
        write_choice(&path, &choice);
    }
    let Some(frozen) = frozen else {
        return;
    };
    if frozen == fresh {
        return;
    }
    let known: std::collections::HashSet<&str> = frozen.lines().map(str::trim).collect();
    let changed: Vec<&str> = fresh
        .lines()
        .filter(|line| !line.trim().is_empty() && !known.contains(line.trim()))
        .collect();
    agent.set_system_prompt(frozen);
    if changed.is_empty() {
        return;
    }
    let note = format!("[Context update]\n{}", changed.join("\n"));
    let sent = agent.messages().iter().any(|m| {
        m.content
            .iter()
            .any(|b| matches!(b, gray_core::message::ContentBlock::Text { text } if *text == note))
    });
    if !sent {
        agent.push_injected(note);
    }
}

pub(crate) fn note_resume_trailer(id: &str) {
    *RESUME_TRAILER.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
}

pub(crate) fn clear_resume_trailer() {
    *RESUME_TRAILER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn resume_trailer_fresh(session_state: &Option<SessionState>) -> bool {
    let Some(state) = session_state else {
        return false;
    };
    RESUME_TRAILER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_deref()
        == Some(state.session_id.as_str())
}

static EXIT_HINT_PRINTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn claim_exit_hint() -> bool {
    !EXIT_HINT_PRINTED.swap(true, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn exit_hint_printed() -> bool {
    EXIT_HINT_PRINTED.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn remember_exit_session(id: Option<&str>) {
    *EXIT_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = id.map(str::to_string);
}

pub(crate) fn exit_session() -> Option<String> {
    EXIT_SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub(crate) fn current_session_line(session_state: &Option<SessionState>) -> Option<String> {
    session_state.as_ref().map(|s| {
        format!(
            "session {} · {}",
            s.session_id,
            exit_hint_line(s.session_id.as_str(), false)
        )
    })
}

pub(crate) fn exit_hint_line(session_id: &str, styled: bool) -> String {
    if styled {
        format!("\x1b[2mTo resume: gray -r {session_id}\x1b[0m")
    } else {
        format!("To resume: gray -r {session_id}")
    }
}

pub(crate) fn print_exit_hint(session_state: &Option<SessionState>) {
    if let Some(state) = session_state
        && claim_exit_hint()
    {
        use std::io::IsTerminal as _;
        say(
            None,
            &exit_hint_line(state.session_id.as_str(), std::io::stdout().is_terminal()),
        );
        let _ = std::io::stdout().flush();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_resume(
    config: &mut Config,
    cwd: &Path,
    args: ResumeArgs,
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    totals: &mut SessionTotals,
    tui: Option<&crate::composer::SharedTui>,
    hide_thinking: &mut bool,
) {
    let at_home = tui.is_some_and(|s| s.lock().expect("tui lock").is_home());
    let mut leaving_line =
        if args.target.is_none() && !at_home && !resume_trailer_fresh(session_state) {
            current_session_line(session_state)
        } else {
            None
        };
    if tui.is_none()
        && let Some(line) = leaving_line.take()
    {
        say(None, &line);
    }
    let bg = tui.as_ref().map(|s| s.lock().expect("tui lock").snapshot());

    let mut recalled_id: Option<SessionId> = None;
    if args.target.is_none()
        && args.last
        && !args.all
        && let Some(root) = default_root()
    {
        let store = JsonlSessionStore::new(root);
        if let Some(c) = std::env::current_dir().ok()
            && let Some(rid) = store.recall_validated(&c).await
            && store.exists_on_disk(&rid).await
        {
            recalled_id = Some(rid);
        }
    }
    let target_id: Option<SessionId> = if let Some(rid) = recalled_id {
        Some(rid)
    } else if let Some(raw) = args.target.as_deref() {
        if let Some(root) = default_root() {
            let store = JsonlSessionStore::new(root);
            if let Some(id) = crate::resume::resolve_prefix(&store, raw, args.all).await {
                Some(id)
            } else {
                let sid = SessionId::new(raw);
                match store.load(&sid).await {
                    Ok(_) => Some(sid),
                    Err(e) => {
                        let msg = format!("no session matching '{raw}': {e}");
                        super::notice::tell(tui, "Resume failed", &msg, true, &msg);
                        return;
                    }
                }
            }
        } else {
            None
        }
    } else if args.last {
        let Some(root) = default_root() else {
            return;
        };
        let store = JsonlSessionStore::new(root);
        let cwd_now = std::env::current_dir().ok();
        let filt = if args.all { None } else { cwd_now.as_deref() };
        match crate::resume::latest_session(&store, filt, None).await {
            Some(s) => Some(s.id.clone()),
            None => {
                let msg = if args.all {
                    "no saved sessions"
                } else {
                    "no saved sessions in this directory (try /sessions all)"
                };
                super::notice::tell(tui, "Sessions", msg, false, msg);
                return;
            }
        }
    } else if tui.is_none() {
        let Some(root) = default_root() else {
            return;
        };
        let store = JsonlSessionStore::new(root);
        let summaries = crate::resume::recent_summaries(&store, args.all).await;
        if summaries.is_empty() {
            say(
                None,
                "no saved sessions in this directory (try /sessions all)",
            );
        } else {
            for s in &summaries {
                say(None, &crate::resume::format_summary_row(s));
            }
        }
        return;
    } else {
        let result = with_modal(
            tui,
            crate::resume::run_resume_picker(
                args.all,
                args.window.unwrap_or(crate::resume::SessionWindow::DEFAULT),
                bg.as_ref(),
                session_state.as_ref().map(|s| s.session_id.clone()),
            ),
        )
        .await;
        match result {
            Ok(Some(id)) => Some(id),
            Ok(None) => {
                if let Some(shared) = &tui {
                    shared.lock().expect("tui lock").ensure_gap();
                }
                return;
            }
            Err(e) => {
                super::notice::tell(
                    tui,
                    "Resume picker failed",
                    &e.to_string(),
                    true,
                    &format!("resume picker error: {e}"),
                );
                return;
            }
        }
    };

    let Some(sid) = target_id else {
        return;
    };
    let Some(root) = default_root() else {
        return;
    };
    let store = JsonlSessionStore::new(root);

    let open_guard = match store.acquire_open(&sid).await {
        Ok(guard) => guard,
        Err(e) => {
            let msg = match &e {
                crate::session_store::SessionError::Locked { id, pid } => {
                    crate::session_store::SessionError::locked_notice(id, *pid)
                }
                _ => e.to_string(),
            };
            say(tui, &msg);
            return;
        }
    };
    match store.load(&sid).await {
        Ok((meta, entries)) => {
            let n = entries.len();

            crate::setup::canonicalize_adopted_model(config);
            let eff_model = crate::resume::effective_session_model(
                config.model.as_deref(),
                meta.model.as_str(),
            );
            let mut build_config = config.clone();
            build_config.model = eff_model.clone();
            crate::setup::canonicalize_adopted_model(&mut build_config);
            let model = build_config.model.clone().unwrap_or_default();
            let model = model.as_str();

            if !model.is_empty() {
                let before_effort = build_config.thinking_effort.clone();
                crate::setup::adopt_connection_effort(&mut build_config);
                let clamped = super::clamp_thinking_to_model(&mut build_config);
                if build_config.thinking_effort != before_effort {
                    config.thinking_effort = build_config.thinking_effort.clone();
                    *hide_thinking = build_config.reasoning_hidden();
                }
                config.model_parts = build_config.model_parts.clone();
                config.fast_mode = build_config.fast_mode;
                config.context_window = build_config.context_window;
                config.compact_at = build_config.compact_at;
                if let Some((old, new)) = clamped {
                    say(
                        tui,
                        &format!(
                            "Thinking effort clamped from {old} to {new} (not supported by this model)"
                        ),
                    );
                }
            }
            match build_agent(&build_config, cwd, Some(sid.as_str())).await {
                Ok(built) => {
                    if session_state.as_ref().is_some_and(|s| s.session_id != sid)
                        && let Some(line) = leaving_line
                    {
                        say(tui, &line);
                    }
                    *totals = SessionTotals::from_entries(&entries, model).with_pricing(config);
                    let shared_history = std::sync::Arc::new(
                        entries
                            .into_iter()
                            .map(|e| e.message)
                            .collect::<Vec<Message>>(),
                    );
                    let mut resumed = built.with_messages((*shared_history).clone());
                    resumed.repair_orphaned_tool_calls();
                    *agent = Some(resumed);

                    *session_state = Some(SessionState {
                        full_save_pending: false,
                        session_id: sid.clone(),
                        store,
                        _open_guard: Some(open_guard),
                    });
                    export_session_env(sid.as_str());
                    if let Some(shared) = &tui {
                        let mut t = shared.lock().expect("tui lock");
                        let (tool_labels, tool_previews) = tool_display_maps(
                            agent.as_ref().map(|a| a.tool_defs()).unwrap_or_default(),
                        );
                        note_resume_trailer(sid.as_str());
                        t.replay_session_history_with_tools(
                            shared_history,
                            cwd,
                            crate::tool_fmt::ToolDisplay {
                                labels: Some(&tool_labels),
                                previews: Some(&tool_previews),
                            },
                            crate::ask::load_asks(sid.as_str()),
                            vec![format!(
                                "{} Resumed session {} ({n} messages)",
                                crate::tui::glyph("\u{2b22}", "#"),
                                sid.as_str()
                            )],
                        );
                        t.ensure_gap();

                        if !model.is_empty() {
                            t.set_model(model.to_string());
                            t.set_model_label(crate::setup::composite_label_for(config));
                            t.set_model_label_parts(crate::setup::composite_label_parts_for(
                                config,
                            ));
                        }

                        if let Some(eff) = &build_config.thinking_effort {
                            t.set_thinking_effort(crate::setup::effort_chip(eff, &build_config));
                            t.set_hide_thinking(build_config.reasoning_hidden());
                        }
                        t.ensure_gap();
                        let _ = t.draw();
                    } else {
                        say(
                            None,
                            &format!(
                                "\x1b[2m{} Resumed session {} ({n} messages)\x1b[0m",
                                crate::tui::glyph("\u{2b22}", "#"),
                                sid.as_str()
                            ),
                        );
                    }
                }
                Err(e) => {
                    let msg = format!("could not resume (no provider): {e}");
                    super::notice::tell(tui, "Resume failed", &msg, true, &msg);
                }
            }
        }
        Err(e) => {
            let msg = format!("could not resume session {}: {e}", sid.as_str());
            super::notice::tell(tui, "Resume failed", &msg, true, &msg);
        }
    }
}

pub(crate) async fn persist_turn_messages(
    session_state: &mut Option<SessionState>,
    agent: &Agent,
    config: &Config,
    cwd: &Path,
    initial_count: usize,
    latest_usage: Option<gray_core::event::Usage>,
    duration_ms: Option<u64>,
) {
    ensure_session_state(session_state, config, cwd).await;
    if let Some(state) = session_state {
        crate::spend::record(
            state.session_id.as_str(),
            &config.provider_id,
            agent.provider_handle().model_id(),
            latest_usage,
        );
        if state.full_save_pending {
            if let Err(error) =
                save_full_history(state, agent.messages(), agent.replayed_len()).await
            {
                crate::profile::queue_profile_warning(error);
            }
            return;
        }
        if agent.messages().len() <= initial_count {
            return;
        }
        let new_messages = &agent.messages()[initial_count..];
        let context_tokens = agent.measured_context_tokens();
        for (i, msg) in new_messages.iter().enumerate() {
            let is_last = i == new_messages.len() - 1;
            let usage = if is_last { latest_usage } else { None };
            let duration = if is_last { duration_ms } else { None };
            let ctx_tokens = if is_last { context_tokens } else { None };
            if let Err(e) = state
                .store
                .append_with_usage_duration_and_context(
                    &state.session_id,
                    msg,
                    usage,
                    duration,
                    ctx_tokens,
                )
                .await
            {
                use crate::session_store::SessionError;
                let retryable = matches!(
                    &e,
                    SessionError::Io(_) | SessionError::Corrupt { .. } | SessionError::NotFound(_)
                );
                let healed = retryable
                    && repair_and_retry_append(state, msg, usage, duration, ctx_tokens).await;
                if !healed {
                    state.full_save_pending = true;
                    let warning = save_failure_message("session save", &e);
                    log::warn!(target: "gray_session", "{warning}");
                    crate::profile::queue_profile_warning(warning);
                    break;
                }
            }
        }
    }
}

pub(crate) fn should_ensure_session_before_build(has_session: bool, model: Option<&str>) -> bool {
    !has_session && model.is_some_and(|m| !m.is_empty())
}

pub(crate) fn export_session_env(sid: &str) {
    unsafe { std::env::set_var("GRAY_SESSION_ID", sid) };
    crate::auth::chat_account::follow(sid);
}

pub(crate) async fn ensure_session_state(
    session_state: &mut Option<SessionState>,
    config: &Config,
    cwd: &Path,
) {
    if session_state.is_none()
        && let Some(root) = default_root()
    {
        let store = JsonlSessionStore::new(root);
        let session_id = store.fresh_id().await;
        let timestamp = gray_core::time::now_millis();
        let meta = SessionMeta::new(
            session_id.clone(),
            timestamp,
            cwd.to_path_buf(),
            config.model.clone().unwrap_or_else(|| "unset".into()),
        )
        .with_origin(crate::session_store::session_origin_from_env());
        if let Err(e) = store.create(meta).await {
            log::warn!(target: "gray_session", "session create failed: {e}");
        }

        let open_guard = match store.acquire_open(&session_id).await {
            Ok(guard) => Some(guard),
            Err(e) => {
                log::warn!(target: "gray_session", "session open-lock failed: {e}");
                None
            }
        };
        *session_state = Some(SessionState {
            full_save_pending: false,
            store,
            session_id,
            _open_guard: open_guard,
        });
    }
    if let Some(sid) = session_state.as_ref().map(|s| s.session_id.as_str()) {
        export_session_env(sid);
        crate::stdio::set_session(sid);
    }
    remember_exit_session(session_state.as_ref().map(|s| s.session_id.as_str()));
}

#[derive(Debug, Default)]
pub(crate) struct TurnStreamClock {
    anchor: Option<std::time::Instant>,

    streamed: std::time::Duration,
}

impl TurnStreamClock {
    pub(crate) fn tick(&mut self) {
        self.tick_at(std::time::Instant::now());
    }

    fn tick_at(&mut self, now: std::time::Instant) {
        if let Some(prev) = self.anchor.replace(now) {
            self.streamed = self.streamed.saturating_add(now.duration_since(prev));
        }
    }

    pub(crate) fn open_span(&mut self) {
        self.open_span_at(std::time::Instant::now());
    }

    fn open_span_at(&mut self, now: std::time::Instant) {
        self.anchor = Some(now);
    }

    pub(crate) fn close_span(&mut self) {
        self.anchor = None;
    }

    pub(crate) fn streamed_ms(&self) -> Option<u64> {
        let ms = u64::try_from(self.streamed.as_millis()).unwrap_or(u64::MAX);
        (ms > 0).then_some(ms)
    }
}

fn tool_header(
    display: crate::tool_fmt::ToolDisplay<'_>,
    name: &str,
    args: &serde_json::Value,
    cwd: Option<&std::path::Path>,
) -> Vec<ratatui::text::Line<'static>> {
    crate::tool_fmt::format_tool_card_lines(
        name,
        args,
        cwd,
        display.label(name),
        display.preview(name),
    )
}

pub(crate) fn tool_display_maps(
    defs: &[gray_core::message::ToolDef],
) -> (HashMap<String, String>, HashMap<String, String>) {
    crate::tool_fmt::note_tool_defs(defs);
    let mut labels = HashMap::new();
    let mut previews = HashMap::new();
    for t in defs {
        if let Some(label) = t.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            labels.insert(t.name.clone(), label.to_string());
        }
        if let Some(preview) = t
            .preview
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            previews.insert(t.name.clone(), preview.to_string());
        }
    }
    (labels, previews)
}

pub(crate) struct PendingTool {
    pub(crate) name: String,
    pub(crate) args: Option<serde_json::Value>,
    pub(crate) started: Option<std::time::Instant>,
    pub(crate) shown: Option<std::time::Instant>,
}

impl PendingTool {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: None,
            started: None,
            shown: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_agent_event(
    ev: &AgentEvent,
    tui_stream: Option<&crate::composer::SharedTui>,
    interactive: bool,
    pending_tools: &mut HashMap<String, PendingTool>,
    turn_usage: &mut Option<gray_core::event::Usage>,
    cwd: &Path,
    model: &str,
    wire_model: &str,
    totals: &mut SessionTotals,
    turn_start: std::time::Instant,
    turn_duration_ms: &mut Option<u64>,
    stream_clock: &mut TurnStreamClock,
    tool_labels: Option<&HashMap<String, String>>,
    tool_previews: Option<&HashMap<String, String>>,
) {
    let elapsed_ms = || turn_start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;

    match ev {
        AgentEvent::ToolCallEnd { id, .. } => crate::ask::note_tool_call(id),
        AgentEvent::ToolResult { id, .. } => crate::ask::finish_tool_call(id),
        _ => {}
    }
    match ev {
        AgentEvent::Start
        | AgentEvent::ToolResult { .. }
        | AgentEvent::StepUsage { .. }
        | AgentEvent::Compacted { .. }
        | AgentEvent::StreamError { .. }
        | AgentEvent::MessageBoundary => stream_clock.open_span(),
        AgentEvent::TurnEnd { .. } => stream_clock.close_span(),
        _ => stream_clock.tick(),
    }
    if let Some(shared) = tui_stream
        && let Ok(mut t) = shared.lock()
    {
        let display = crate::tool_fmt::ToolDisplay {
            labels: tool_labels,
            previews: tool_previews,
        };
        if matches!(
            ev,
            AgentEvent::TextDelta { .. }
                | AgentEvent::ThinkingDelta { .. }
                | AgentEvent::ToolCallStart { .. }
        ) {
            t.outage_shown = false;
        }
        match ev {
            AgentEvent::ThinkingDelta { delta } => {
                t.stream_thinking(delta);
            }
            AgentEvent::TextDelta { delta } => {
                t.stream_text(delta);
            }
            AgentEvent::ToolCallStart { id, name } => {
                t.flush_markdown();
                t.end_thinking();
                t.mark_stream_round_boundary();
                pending_tools.insert(id.clone(), PendingTool::new(name.clone()));

                let header = crate::tool_fmt::format_live_tool_header(
                    name,
                    "",
                    Some(cwd),
                    display.label(name),
                    display.preview(name),
                );
                t.atomic(|t| {
                    t.upsert_live_tool(id, header, false, false);
                    t.set_status(Some(&format!("Preparing tool: {name}")));
                });
            }
            AgentEvent::ToolCallProgress {
                id,
                name,
                args_so_far,
            } => {
                pending_tools
                    .entry(id.clone())
                    .or_insert_with(|| PendingTool::new(name.clone()));
                let header = crate::tool_fmt::format_live_tool_header(
                    name,
                    args_so_far,
                    Some(cwd),
                    display.label(name),
                    display.preview(name),
                );
                let preview = args_so_far
                    .split_whitespace()
                    .take(60)
                    .collect::<Vec<_>>()
                    .join(" ");
                let preview = crate::repl::format::truncate_chars(&preview, 60);

                t.atomic(|t| {
                    t.upsert_live_tool(id, header, false, false);
                    if preview.is_empty() {
                        t.set_status(Some(&format!("Preparing tool: {name}")));
                    } else {
                        t.set_status(Some(&format!("Preparing tool: {name} {preview}")));
                    }
                });
            }
            AgentEvent::ToolCallEnd { id, args } => {
                t.flush_markdown();
                t.end_thinking();
                let now = std::time::Instant::now();
                let name = pending_tools
                    .get(id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                pending_tools
                    .entry(id.clone())
                    .and_modify(|e| {
                        if e.name.is_empty() {
                            e.name = name.clone();
                        }
                        e.args = Some(args.clone());
                        if e.started.is_none() {
                            e.started = Some(now);
                        }
                    })
                    .or_insert(PendingTool {
                        name: name.clone(),
                        ..PendingTool::new("")
                    });

                let header = tool_header(display, &name, args, Some(cwd));
                let verbless = crate::tool_fmt::verbless_card(&name, args);
                t.atomic(|t| {
                    t.upsert_live_tool(id, header, true, verbless);
                    t.set_status(Some("Working"));
                });
            }
            AgentEvent::ToolResult {
                id,
                output,
                is_error,
                elapsed_ms,
                ..
            } => {
                let (name, args, started) = pending_tools
                    .remove(id)
                    .map(|p| {
                        let name = if p.name.is_empty() {
                            "tool".to_string()
                        } else {
                            p.name
                        };
                        (name, p.args, p.started)
                    })
                    .unwrap_or_else(|| ("tool".to_string(), None, None));
                {
                    let mut lines = crate::tool_fmt::format_tool_result_lines_with_context(
                        &name,
                        args.as_ref(),
                        output,
                        *is_error,
                        Some(cwd),
                    );
                    let mut links = Vec::new();
                    if !*is_error
                        && !output.contains("\n[not run: `")
                        && let Some(images) = crate::composer::transcript::rows::viewed_image_lines(
                            &name,
                            args.as_ref(),
                            cwd,
                            t.width(),
                        )
                    {
                        crate::composer::transcript::rows::append_preview(
                            &mut lines, &mut links, images,
                        );
                    }

                    t.atomic(|t| {
                        t.remove_live_tool(id);
                        let mut header = match args.as_ref() {
                            Some(a) => tool_header(display, &name, a, Some(cwd)),
                            None => crate::tool_fmt::format_live_tool_header(
                                &name,
                                "",
                                Some(cwd),
                                display.label(&name),
                                display.preview(&name),
                            ),
                        };
                        if crate::tool_fmt::shows_as_error(&name, output, *is_error) {
                            header.truncate(1);
                        }
                        if let Some(elapsed) = elapsed_ms
                            .map(std::time::Duration::from_millis)
                            .or_else(|| started.map(|s| s.elapsed()))
                            && !crate::tool_fmt::is_background_bash(&name, args.as_ref())
                        {
                            crate::tool_fmt::append_tool_duration(&mut header, elapsed);
                        }
                        crate::tool_fmt::append_bash_exit(&mut header, &name, output);
                        t.push_tool_box_lines(header, lines, links);
                    });
                }
            }
            AgentEvent::PrefixChanged { cause } => {
                t.note_prefix_change(cause.clone());
            }
            AgentEvent::StepUsage { usage } if usage.is_context_only() => {
                t.seed_estimate_usage(usage.total());
                t.streamed_bytes = 0;
            }
            AgentEvent::StepUsage { usage } => {
                t.set_usage(*usage);
                if let Some(miss) = t.note_cache_request(usage, model, wire_model)
                    && let Some(notice) = miss.notice()
                {
                    t.flush_markdown();
                    t.end_thinking();
                    t.mark_stream_round_boundary();
                    t.ensure_gap();
                    t.push_warning(&notice);
                }
            }

            AgentEvent::Compacting => {
                t.flush_markdown();
                t.end_thinking();
                t.set_status(Some(crate::composer::COMPACTION_HEADER));
            }

            AgentEvent::Notice { message } => {
                t.flush_markdown();
                t.end_thinking();
                t.mark_stream_round_boundary();
                t.push_warning(message);
                t.set_status(Some("Working"));
            }

            AgentEvent::Compacted {
                tokens_before,
                tokens_after,
                messages_before,
                messages_after,
                reason,
                ..
            } => {
                t.flush_markdown();
                t.end_thinking();
                t.mark_stream_round_boundary();
                t.reset_cache();
                t.set_status(Some("Working"));
                t.push_dim(format!(
                    "↻ compacted {} → {} tok ({} → {} messages){}",
                    crate::repl::fmt_usage(*tokens_before),
                    crate::repl::fmt_usage(*tokens_after),
                    messages_before,
                    messages_after,
                    crate::compact::compact_reason_note(*reason)
                ));
            }

            AgentEvent::StreamError { message, details } => {
                t.flush_markdown();
                t.end_thinking();
                t.mark_stream_round_boundary();
                let quota = details.contains("quota exhausted");
                let label = match quota {
                    true => "Waiting for usage limit".to_string(),
                    false => crate::repl::format::retry_status_label(message),
                };
                t.set_status(Some(&label));
                t.note_cache_reconnect();

                if !quota && !details.is_empty() && !t.outage_shown {
                    t.outage_shown = true;
                    let said = crate::repl::format::plain_provider_detail(details);
                    let trunc = crate::repl::format::truncate_chars(&said, 200);
                    let eta = crate::repl::format::RETRY_GIVE_UP_SECS;
                    let stop = match trunc.ends_with(['.', '?', '!']) {
                        true => "",
                        false => ".",
                    };
                    t.push_warning(&format!(
                        "Request failed, retrying — {trunc}{stop} Gives up after ~{eta}s."
                    ));
                }
            }

            AgentEvent::MessageBoundary => {
                t.flush_markdown();
                t.end_thinking();
                t.mark_stream_round_boundary();
            }
            AgentEvent::TurnEnd { usage, .. } => {
                *turn_usage = Some(*usage);
                let ms = elapsed_ms();
                *turn_duration_ms = Some(ms);

                t.clear_live_tools();
                t.end_thinking();

                if usage.total() > 0 {
                    t.turn_cost = totals.cost_of(usage, model);
                    totals.add(usage, model, Some(ms));
                    t.set_turn_billed(usage.output_tokens);
                }
            }
            _ => {}
        }
        t.set_turn_stream_ms(stream_clock.streamed_ms().unwrap_or(0));
        let _ = std::io::stdout().flush();
        return;
    }
    if crate::stdio::is_active() {
        crate::stdio::events::on_agent_event(
            ev,
            pending_tools,
            turn_usage,
            model,
            totals,
            turn_start,
            turn_duration_ms,
        );
        return;
    }
    if !interactive {
        use std::io::IsTerminal as _;
        let ansi = std::io::stdout().is_terminal();
        match ev {
            AgentEvent::TextDelta { delta } => {
                print!("{delta}");
            }
            AgentEvent::ThinkingDelta { delta } => {
                if ansi {
                    print!("{THINKING_STYLE}{delta}\x1b[0m");
                } else {
                    eprint!("{delta}");
                }
            }
            AgentEvent::ToolCallStart { id, name } => {
                pending_tools.insert(id.clone(), PendingTool::new(name.clone()));
            }
            AgentEvent::ToolCallEnd { id, args } => {
                let entry = pending_tools
                    .entry(id.clone())
                    .or_insert_with(|| PendingTool::new(""));
                entry.args = Some(args.clone());
                let name = if entry.name.is_empty() {
                    "tool"
                } else {
                    entry.name.as_str()
                };
                {
                    let owned;
                    let args = match tool_labels.and_then(|m| m.get(name)) {
                        Some(label) => {
                            owned = crate::tool_fmt::with_tool_label(args, Some(label));
                            &owned
                        }
                        None => args,
                    };
                    println!(
                        "\n{}",
                        crate::tool_fmt::format_tool_call_lines_plain(
                            name,
                            args,
                            Some(cwd),
                            tool_previews.and_then(|m| m.get(name)).map(String::as_str),
                        )
                    );
                }
            }
            AgentEvent::ToolResult {
                id,
                output,
                is_error,
                ..
            } => {
                let (name, args) = pending_tools
                    .remove(id)
                    .map(|p| {
                        let name = if p.name.is_empty() {
                            "tool".to_string()
                        } else {
                            p.name
                        };
                        (name, p.args)
                    })
                    .unwrap_or_else(|| ("tool".to_string(), None));
                let res = crate::tool_fmt::format_tool_result_plain_with_context(
                    &name,
                    args.as_ref(),
                    output,
                    *is_error,
                    Some(cwd),
                );
                if !res.is_empty() {
                    print!("{res}");
                }
            }
            AgentEvent::StreamError { message, details } => {
                let mark = crate::tui::glyph("⚠", "!");
                let message = crate::repl::format::retry_attempt_text(message);
                let details = crate::repl::format::plain_provider_detail(details);
                let body = if details.is_empty() {
                    format!("{mark} {message}")
                } else {
                    format!("{mark} {message}\n  {details}")
                };
                if ansi {
                    eprintln!("\n\x1b[2m{body}\x1b[0m");
                } else {
                    eprintln!("\n{body}");
                }
            }
            AgentEvent::Notice { message } => {
                let mark = crate::tui::glyph("⚠", "!");
                eprintln!("\n\x1b[2m{mark} {message}\x1b[0m");
            }
            AgentEvent::Compacted {
                tokens_before,
                tokens_after,
                messages_before,
                messages_after,
                reason,
                ..
            } => {
                let line = format!(
                    "↻ compacted {} → {} tok ({} → {} messages){}",
                    crate::repl::fmt_usage(*tokens_before),
                    crate::repl::fmt_usage(*tokens_after),
                    messages_before,
                    messages_after,
                    crate::compact::compact_reason_note(*reason)
                );
                if ansi {
                    eprintln!("\n\x1b[2m{line}\x1b[0m");
                } else {
                    eprintln!("\n{line}");
                }
            }

            AgentEvent::MessageBoundary => {
                print!("\n\n");
            }
            AgentEvent::TurnEnd { usage, .. } => {
                *turn_usage = Some(*usage);
                let ms = elapsed_ms();
                *turn_duration_ms = Some(ms);
                if usage.total() > 0 {
                    totals.add(usage, model, Some(ms));
                    let footer =
                        turn_footer(usage, model, totals, Some(ms), stream_clock.streamed_ms());
                    if ansi {
                        println!("\n\x1b[2m{footer}\x1b[0m");
                    } else {
                        eprintln!("{footer}");
                    }
                }
            }
            _ => {}
        }
        let _ = std::io::stdout().flush();
    }
}

pub(crate) async fn persist_compaction_tail(
    agent: &mut Agent,
    config: &Config,
    session_state: &mut Option<SessionState>,
    cwd: &Path,
    tui: Option<&crate::composer::SharedTui>,
) {
    if let Some(shared) = tui {
        let mut t = shared.lock().expect("tui lock");
        let est = crate::compact::estimate_context_tokens(agent.messages(), None);
        t.seed_estimate_usage(est);

        t.reset_cache();
    }
    ensure_session_state(session_state, config, cwd).await;
    if let Some(state) = session_state {
        if let Err(warning) = save_full_history(state, agent.messages(), agent.replayed_len()).await
        {
            say(tui, &warning);
        }
    } else {
        say(
            tui,
            "WARNING: compaction save failed: no session storage available. History remains in memory; do not exit before saving it.",
        );
    }
}

pub(crate) async fn start_over(
    note: &str,
    agent: Option<&mut Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) -> bool {
    let messages = match agent.as_ref() {
        Some(agent) if !agent.messages().is_empty() => agent.messages().to_vec(),
        _ => pending_history.to_vec(),
    };
    if messages.is_empty() {
        return true;
    }
    let replayed = agent
        .as_ref()
        .map_or(messages.len(), |agent| agent.replayed_len());
    if let Some(state) = session_state {
        if state.full_save_pending
            && let Err(warning) = save_full_history(state, &messages, replayed).await
        {
            say(tui, &warning);
            return false;
        }
        state.full_save_pending = true;
    }
    let before = (
        crate::compact::estimate_context_tokens(&messages, None),
        messages.len(),
    );
    *pending_history = std::sync::Arc::new(Vec::new());
    if let Some(agent) = agent {
        agent.set_messages(Vec::new());
    }
    crate::stdio::carried_over(before, note);
    if let Some(shared) = tui {
        let mut t = shared.lock().expect("tui lock");
        t.seed_estimate_usage(0);
        t.reset_cache();
        t.push_action(
            "Continuing in this chat",
            Some("(earlier messages stay saved but are no longer sent)"),
        );
        t.ensure_gap();
    }
    true
}

fn save_failure_message(operation: &str, error: &impl std::fmt::Display) -> String {
    let detail = crate::print::scrub_error_text(&error.to_string());
    format!(
        "WARNING: {operation} failed: {detail}. History remains in memory; a full save will be retried on the next turn. Do not exit before it succeeds."
    )
}

async fn save_full_history(
    state: &mut SessionState,
    messages: &[Message],
    replayed: usize,
) -> Result<(), String> {
    state.full_save_pending = true;
    match state
        .store
        .append_replacement(&state.session_id, messages, replayed)
        .await
    {
        Ok(()) => {
            state.full_save_pending = false;
            Ok(())
        }
        Err(error) => {
            use crate::session_store::SessionError;
            let retryable = matches!(
                &error,
                SessionError::Io(_) | SessionError::Corrupt { .. } | SessionError::NotFound(_)
            );
            if retryable {
                let repaired = state.store.load(&state.session_id).await.is_ok()
                    || remint_missing_session(state).await;
                if repaired {
                    match state
                        .store
                        .append_replacement(&state.session_id, messages, replayed)
                        .await
                    {
                        Ok(()) => {
                            state.full_save_pending = false;
                            return Ok(());
                        }
                        Err(retry_error) => {
                            let warning = save_failure_message("compaction save", &retry_error);
                            log::warn!(target: "gray_session", "{warning}");
                            return Err(warning);
                        }
                    }
                }
            }
            let warning = save_failure_message("compaction save", &error);
            log::warn!(target: "gray_session", "{warning}");
            Err(warning)
        }
    }
}

async fn remint_missing_session(state: &SessionState) -> bool {
    use crate::session_store::SessionMeta;
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/tmp"));
    let meta = SessionMeta::new(
        state.session_id.clone(),
        gray_core::time::now_millis(),
        cwd,
        "reminted",
    )
    .with_origin(crate::session_store::session_origin_from_env());
    match state.store.create(meta).await {
        Ok(_) => true,
        Err(crate::session_store::SessionError::AlreadyExists(_)) => true,
        Err(_) => false,
    }
}

async fn repair_and_retry_append(
    state: &SessionState,
    msg: &Message,
    usage: Option<gray_core::event::Usage>,
    duration_ms: Option<u64>,
    context_tokens: Option<usize>,
) -> bool {
    if !remint_missing_session(state).await {
        return false;
    }
    state
        .store
        .append_with_usage_duration_and_context(
            &state.session_id,
            msg,
            usage,
            duration_ms,
            context_tokens,
        )
        .await
        .is_ok()
}

pub(crate) async fn maybe_overflow_compact(
    agent: &mut Agent,
    config: &Config,
    session_state: &mut Option<SessionState>,
    cwd: &Path,
    tui: Option<&crate::composer::SharedTui>,
    initial_count: &mut usize,
    err: &CoreError,
) -> bool {
    if !crate::compact::is_context_overflow_error(err) {
        return false;
    }
    recovery_compact(
        agent,
        config,
        session_state,
        cwd,
        tui,
        initial_count,
        "after context overflow",
    )
    .await
}

pub(crate) async fn recovery_compact(
    agent: &mut Agent,
    config: &Config,
    session_state: &mut Option<SessionState>,
    cwd: &Path,
    tui: Option<&crate::composer::SharedTui>,
    initial_count: &mut usize,
    detail: &str,
) -> bool {
    let before = crate::stdio::compacting(agent.messages());
    let compaction_id = format!("overflow-{}", uuid::Uuid::new_v4().as_simple());
    if let Some(shared) = tui {
        shared
            .lock()
            .expect("tui lock")
            .begin_compaction(compaction_id.clone());
    }
    match crate::compact::auto_compact_if_needed(agent).await {
        Ok(true) => {
            let elapsed = tui
                .and_then(|shared| {
                    shared
                        .lock()
                        .expect("tui lock")
                        .finish_compaction(&compaction_id, Some("Working"))
                })
                .unwrap_or_default();
            super::status::push_compaction_card(
                tui,
                &crate::composer::fmt_elapsed_compact(elapsed.as_secs()),
                detail,
            );
            crate::stdio::compacted(before, agent.messages(), "overflow");

            persist_compaction_tail(agent, config, session_state, cwd, tui).await;
            *initial_count = agent.messages().len();
            true
        }
        Ok(false) => {
            if let Some(shared) = tui {
                shared
                    .lock()
                    .expect("tui lock")
                    .finish_compaction(&compaction_id, Some("Working"));
            }
            crate::stdio::end_compaction();
            log::warn!(target: "gray_compact", "overflow auto-compact returned false (nothing to compact)");
            false
        }
        Err(e) => {
            if let Some(shared) = tui {
                shared
                    .lock()
                    .expect("tui lock")
                    .finish_compaction(&compaction_id, Some("Working"));
            }
            crate::stdio::end_compaction();
            log::warn!(target: "gray_compact", "overflow auto-compact failed: {e}");
            false
        }
    }
}

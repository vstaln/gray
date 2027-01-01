use super::*;

const TURN_CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(4);

pub(crate) const INTERRUPTED_NOTICE: &str = "■ Conversation interrupted";

async fn run_streaming_cancellable(
    agent: &mut Agent,
    msg: Message,
    ctx: ToolContext,
    cancel: &tokio_util::sync::CancellationToken,
    on_event: &mut dyn FnMut(&AgentEvent),
) -> Result<Vec<AgentEvent>, CoreError> {
    let started = std::time::Instant::now();
    let mut seen_thinking = String::new();
    let mut seen_text = String::new();
    let mut sink = |ev: &AgentEvent| {
        match ev {
            AgentEvent::ThinkingDelta { delta } => seen_thinking.push_str(delta),
            AgentEvent::TextDelta { delta } => seen_text.push_str(delta),
            _ => {}
        }
        on_event(ev);
    };
    let mut run_future = Box::pin(agent.run_streaming(msg, ctx, &mut sink));
    tokio::select! {
        res = &mut run_future => res,
        _ = cancel.cancelled() => {
            crate::ask::drop_pending();
            let observed = tokio::time::timeout(TURN_CANCEL_GRACE, &mut run_future).await;

            let preempted = observed.is_err();
            drop(run_future);
            if preempted {
                agent.repair_dropped_cancel(&seen_thinking, &seen_text);
                agent.record_cancelled_turn_end(
                    started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
                );
            }
            Err(CoreError::Cancelled)
        }
    }
}

fn turn_tool_context(
    cwd: &std::path::Path,
    cancel: &tokio_util::sync::CancellationToken,
    session_state: &Option<SessionState>,
) -> ToolContext {
    ToolContext {
        cwd: cwd.to_path_buf(),
        cancel: cancel.clone(),
        session_id: session_state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string()),
    }
}

fn mark_turn_ended(session_state: &Option<SessionState>) {
    if let Some(state) = session_state {
        let _ =
            gray_sessions::session_store::write_turn_end(state.store.root_dir(), &state.session_id);
    }
}

fn mark_turn_cut(session_state: &Option<SessionState>) {
    if let Some(state) = session_state {
        let _ =
            gray_sessions::session_store::write_turn_cut(state.store.root_dir(), &state.session_id);
    }
}

fn mark_turn_interrupted(session_state: &Option<SessionState>, duration_ms: Option<u64>) {
    if let Some(state) = session_state {
        let _ = gray_sessions::session_store::write_interrupt(
            state.store.root_dir(),
            &state.session_id,
            duration_ms.unwrap_or_default(),
        );
    }
}

fn mark_turn_started(session_state: &Option<SessionState>) {
    if let Some(state) = session_state {
        gray_sessions::session_store::clear_turn_end(state.store.root_dir(), &state.session_id);
    }
}

fn slow_turn_end_step(step: &str, since: std::time::Instant) {
    let took = since.elapsed();
    if took > std::time::Duration::from_secs(5) {
        log::warn!(target: "gray_turn", "turn end stalled: {step} took {took:?}");
    }
}

fn is_tool_event(ev: &AgentEvent) -> bool {
    matches!(
        ev,
        AgentEvent::ToolCallStart { .. } | AgentEvent::ToolCallEnd { .. }
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_prompt_turn(
    prompt_text: String,
    pending_images: &mut Vec<std::path::PathBuf>,
    agent: &mut Option<Agent>,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &TuiOpt,
    interactive: bool,
    session_state: &mut Option<SessionState>,
    session_totals: &mut SessionTotals,
    pending_command: &mut Option<ReplCommand>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    unconfigured: &mut bool,
    resumable: &mut bool,
) -> anyhow::Result<()> {
    super::session::clear_resume_trailer();
    super::fallback::begin(&prompt_text, config);
    let shared = interactive.then(|| tui.as_ref().expect("interactive implies tui"));
    let tui_stream = shared.as_ref().map(|(s, _)| (*s).clone());
    if agent.is_none() {
        if *unconfigured {
            if crate::stdio::is_active() {
                say(
                    None,
                    "no provider configured — connect one with set_model (list_models shows what's available)",
                );
                return Ok(());
            }
            let bg = tui
                .as_ref()
                .map(|(shared, _)| shared.lock().expect("tui lock").snapshot());
            let result = with_modal_sync(tui.as_ref().map(|(s, _)| s), || {
                crate::setup::run_connect_modal(config, bg.as_ref())
            });
            match result {
                Ok(crate::setup::ConnectOutcome::Connected) => {
                    *unconfigured = false;
                    push_provider_connected(config, tui, None);
                }

                Ok(crate::setup::ConnectOutcome::Removed(_))
                | Ok(crate::setup::ConnectOutcome::Dismissed) => {
                    if let Some((shared, _)) = tui {
                        let mut t = shared.lock().expect("tui lock");

                        t.ensure_gap();
                        let _ = t.draw();
                    }
                    return Ok(());
                }
                Err(e) => {
                    super::notice::tell(
                        tui.as_ref().map(|(shared, _)| shared),
                        "Provider error",
                        &e.to_string(),
                        true,
                        &format!("provider error: {e}"),
                    );
                    return Ok(());
                }
            }
        }

        if super::session::should_ensure_session_before_build(
            session_state.is_some(),
            config.model.as_deref(),
        ) {
            super::session::ensure_session_state(session_state, config, cwd).await;
        }
        let sid = session_state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string());

        if let Some(s) = &tui_stream {
            s.lock().expect("tui lock").begin_turn("Working");
        }
        let built = build_agent(config, cwd, sid.as_deref()).await;
        match built {
            Ok(built) => {
                if tui_stream.is_some() || crate::stdio::is_active() {
                    crate::host::set_live_session(sid.as_deref());
                    crate::host::set_live_provider(Some(built.provider_handle()));
                }
                if !pending_history.is_empty() {
                    *agent =
                        Some(built.with_messages(super::take_pending_history(pending_history)));
                } else {
                    *agent = Some(built);
                }
                crate::host::set_background_source(agent.as_ref().map(|a| {
                    let ctx = jobs::session_ctx(cwd, sid.as_deref());
                    (a.executor_handle(), ctx, a.hooks().to_vec())
                }));
            }
            Err(e) => {
                if tui_stream.is_some() {
                    say(tui_stream.as_ref(), &format!("{e}"));
                    if let Some(s) = &tui_stream {
                        let mut t = s.lock().unwrap_or_else(|e| e.into_inner());
                        t.set_status(None);
                        t.is_task_running = false;

                        t.resume_cache();
                        let _ = t.draw();
                    }
                } else {
                    say(None, &format!("{e}"));
                }
                return Ok(());
            }
        }
    }

    let switch_config = std::sync::Arc::new(std::sync::Mutex::new(config.clone()));
    if let Some(ag) = agent.as_mut() {
        let steer_tui = tui_stream.clone();
        let steer_sid = session_state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string());
        let steer_cwd = cwd.to_path_buf();
        ag.set_steer(std::sync::Arc::new(move || {
            let (text, images) = crate::stdio::take_steer()
                .or_else(|| steer_queued_input(steer_tui.as_ref()))
                .or_else(|| steer_direct_send(steer_tui.as_ref(), steer_sid.as_deref()))
                .or_else(|| steer_inbox(steer_tui.as_ref(), steer_sid.as_deref()))?;
            Some(steer_message(text, images, &steer_cwd))
        }));
        let switch_cfg = switch_config.clone();
        let switch_cwd = cwd.to_path_buf();
        let switch_sid = session_state
            .as_ref()
            .map(|s| s.session_id.as_str().to_string());
        ag.set_switch_hook(std::sync::Arc::new(move || {
            let shared = switch_cfg.clone();
            let cwd = switch_cwd.clone();
            let sid = switch_sid.clone();
            Box::pin(async move {
                let pending = crate::stdio::take_switches();
                if pending.is_empty() {
                    return None;
                }
                let mut swap = None;
                for v in pending {
                    let id = v.get("id").cloned().unwrap_or(serde_json::Value::Null);
                    let mut cfg = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let fresh = crate::stdio::requests::apply_model_request(
                        &mut cfg,
                        &cwd,
                        sid.as_deref(),
                        &v,
                        &id,
                    )
                    .await;
                    if let Some(fresh) = fresh {
                        *shared.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
                        swap = Some(fresh.model_swap());
                    }
                }
                swap
            })
        }));
        let out_tui = tui_stream.clone();
        ag.set_tool_output_hook(Some(std::sync::Arc::new(move |id: &str, chunk: &[u8]| {
            if crate::stdio::is_active() {
                crate::stdio::feed_output(id, chunk);
            }
            if let Some(shared) = out_tui.as_ref()
                && let Ok(mut t) = shared.lock()
            {
                t.push_live_tool_output(id, chunk);
            }
        })));
    }
    let agent_slot = agent;
    let agent = agent_slot.as_mut().expect("agent built above");
    let turn_cancel = super::TurnCancel::arm();
    let cancel = turn_cancel.token();
    let wall_hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wall_timer = config.max_wall_secs.map(|max| {
        let cancel = cancel.clone();
        let hit = wall_hit.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(max)).await;
            hit.store(true, std::sync::atomic::Ordering::Relaxed);
            cancel.cancel();
        })
    });

    let _turn_in_flight = super::mark_turn_in_flight();
    crate::term_signals::turn_start(cwd);
    super::session::ensure_session_state(session_state, config, cwd).await;
    let ctx = turn_tool_context(cwd, &cancel, session_state);
    let turn_session_id = ctx.session_id.clone();
    let _stop_watch = turn_session_id
        .as_deref()
        .and_then(|sid| crate::session_mailbox::watch_stop(sid, cancel.clone()));
    let mut images = std::mem::take(&mut *pending_images);
    let user_msg = prompt_message(&prompt_text, &mut images, cwd);
    let user_msg_for_retry = user_msg.clone();
    let mut initial_count = agent.messages().len();

    let watch_cancel = cancel.clone();
    let watch_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher_stopped = watch_stop.clone();
    let watcher_tui = tui_stream.clone();
    let cwd_for_watcher = cwd.to_path_buf();
    let model_slot = std::sync::Arc::new(std::sync::Mutex::new(key_watcher::ModelSlot {
        config: config.clone(),
        picked: false,
        removed: false,
        connect: None,
    }));
    crate::host::set_background_source(Some((
        agent.executor_handle(),
        super::jobs::session_ctx(cwd, ctx.session_id.as_deref()),
        agent.hooks().to_vec(),
    )));
    let turn_locals = tui_stream
        .as_ref()
        .map(|shared| key_watcher::TurnLocalCommands {
            model: model_slot.clone(),
            tui: shared.clone(),
            cwd: cwd.to_path_buf(),
            session_id: ctx.session_id.clone(),
            executor: Some(agent.executor_handle()),
            hooks: agent.hooks().to_vec(),
        });
    let key_watcher = {
        if !interactive || crate::stdio::is_active() {
            tokio::task::spawn_blocking(|| {})
        } else {
            key_watcher::spawn_key_watcher_with_typing(
                watch_cancel,
                watcher_stopped,
                watcher_tui,
                cwd_for_watcher,
                turn_locals,
            )
        }
    };

    if crate::stdio::is_active() {
        crate::stdio::set_warm_source(agent.warm_refreshed());
    }
    if let Some(s) = &tui_stream {
        s.lock()
            .expect("tui lock")
            .set_warm_source(agent.warm_refreshed());
    }
    if let Some(s) = &tui_stream
        && !config.bare
        && let Some(rules) = crate::project_context::project_rules_label(cwd)
    {
        static ANNOUNCED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let mut announced = ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner());
        if *announced != rules {
            s.lock()
                .expect("tui lock")
                .push_action("Rules", Some(&rules));
            *announced = rules;
        }
    }

    if let Some(s) = &tui_stream {
        s.lock().expect("tui lock").begin_turn("Working");
    }

    let mut pending_tools: HashMap<String, super::session::PendingTool> = HashMap::new();
    let mut turn_usage: Option<gray_core::event::Usage> = None;
    let turn_start = std::time::Instant::now();
    let mut turn_duration_ms: Option<u64> = None;

    let mut stream_clock = super::session::TurnStreamClock::default();
    let history_revision = agent.history_revision();

    mark_turn_started(&*session_state);

    if let Some(sid) = session_state.as_ref().map(|s| s.session_id.as_str()) {
        agent.repin_session_id(sid);
    }
    let checkpointed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(initial_count));
    let checkpoint_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saved_revision = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(history_revision));
    let pending_save = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        session_state.as_ref().is_some_and(|s| s.full_save_pending),
    ));
    if let Some(state) = session_state.as_ref() {
        let pending = pending_save.clone();
        let store = std::sync::Arc::new(state.store.clone());
        let sid = state.session_id.clone();
        let (done, failed) = (checkpointed.clone(), checkpoint_failed.clone());
        let saved = saved_revision.clone();
        agent.set_checkpoint(Some(std::sync::Arc::new(
            move |msgs: &[Message], rev: u64, context: Option<usize>, replayed: usize| {
                use std::sync::atomic::Ordering::Relaxed;
                let compacted = rev != saved.load(Relaxed);
                let rewritten = pending.load(Relaxed) || compacted;
                let from = if rewritten { 0 } else { done.load(Relaxed) };
                let fresh = if !failed.load(Relaxed) && from <= msgs.len() {
                    msgs[from..].to_vec()
                } else {
                    Vec::new()
                };
                let saved = saved.clone();
                let pending = pending.clone();
                let (store, sid, done, failed) =
                    (store.clone(), sid.clone(), done.clone(), failed.clone());
                Box::pin(async move {
                    if rewritten {
                        if failed.load(Relaxed) {
                            return;
                        }
                        let replayed = if compacted {
                            replayed
                        } else {
                            done.load(Relaxed)
                        };
                        match store.append_replacement(&sid, &fresh, replayed).await {
                            Ok(()) => {
                                done.store(fresh.len(), Relaxed);
                                saved.store(rev, Relaxed);
                                pending.store(false, Relaxed);
                            }
                            Err(_) => failed.store(true, Relaxed),
                        }
                        return;
                    }
                    match store.append_many(&sid, &fresh, context).await {
                        Ok(()) => {
                            done.fetch_add(fresh.len(), Relaxed);
                        }
                        Err(_) => failed.store(true, Relaxed),
                    }
                })
            },
        )));
    }

    let (turn_labels, turn_previews) = super::session::tool_display_maps(agent.tool_defs());

    let wire_model = crate::setup::wire_model_for(config)
        .unwrap_or_else(|| config.model.clone().unwrap_or_default());
    if let Some(state) = session_state.as_ref() {
        super::session::freeze_system_prompt(agent, state, config);
        super::session::wire_prefix_fingerprint(agent, state);
        super::session::trim_if_cold(agent, state);
    }
    agent.defer_turn_end();
    let snapshot_sid = session_state
        .as_ref()
        .map(|s| s.session_id.as_str().to_string());
    let snapshot_start =
        gray_sessions::snapshot::begin(cwd, snapshot_sid.as_deref(), agent.messages().len()).await;

    let mut ran_tools = false;
    let mut run_result = {
        let mut on_event = |ev: &AgentEvent| {
            ran_tools |= is_tool_event(ev);
            dispatch_agent_event(
                ev,
                tui_stream.as_ref(),
                interactive,
                &mut pending_tools,
                &mut turn_usage,
                cwd,
                config.model.as_deref().unwrap_or(""),
                &wire_model,
                &mut *session_totals,
                turn_start,
                &mut turn_duration_ms,
                &mut stream_clock,
                Some(&turn_labels),
                Some(&turn_previews),
            );
        };
        run_streaming_cancellable(agent, user_msg, ctx, &cancel, &mut on_event).await
    };

    let recover = match &run_result {
        Err(e) => {
            tokio::select! {
                _ = cancel.cancelled() => false,
                r = maybe_overflow_compact(
                    agent,
                    config,
                    &mut *session_state,
                    cwd,
                    tui.as_ref().map(|(s, _)| s),
                    &mut initial_count,
                    e,
                ) => r,
            }
        }
        _ => false,
    };
    if recover {
        pending_tools.clear();
        if let Some(t) = &tui_stream {
            t.lock().expect("tui lock").clear_live_tools();
        }
        let ctx2 = turn_tool_context(cwd, &cancel, session_state);
        let mut on_event2 = |ev: &AgentEvent| {
            ran_tools |= is_tool_event(ev);
            dispatch_agent_event(
                ev,
                tui_stream.as_ref(),
                interactive,
                &mut pending_tools,
                &mut turn_usage,
                cwd,
                config.model.as_deref().unwrap_or(""),
                &wire_model,
                &mut *session_totals,
                turn_start,
                &mut turn_duration_ms,
                &mut stream_clock,
                Some(&turn_labels),
                Some(&turn_previews),
            );
        };
        run_result =
            run_streaming_cancellable(agent, user_msg_for_retry, ctx2, &cancel, &mut on_event2)
                .await;
    }
    if let Some(timer) = wall_timer.as_ref() {
        timer.abort();
    }
    *config = switch_config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    crate::host::set_live_provider(Some(agent.provider_handle()));
    turn_cancel.release();
    agent.set_checkpoint(None);
    let changed = match snapshot_start {
        Some(start) if ran_tools => {
            gray_sessions::snapshot::finish(start, snapshot_sid.as_deref(), agent.messages()).await
        }
        _ => Vec::new(),
    };
    let settled = matches!(&run_result, Ok(_) | Err(CoreError::Cancelled));
    let finished = run_result.is_ok();

    let failed = checkpoint_failed.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(state) = session_state.as_mut() {
        state.full_save_pending = failed || pending_save.load(std::sync::atomic::Ordering::Relaxed);
    }
    if !failed {
        let done = checkpointed.load(std::sync::atomic::Ordering::Relaxed);
        initial_count = match saved_revision.load(std::sync::atomic::Ordering::Relaxed) {
            rev if rev == history_revision => initial_count.max(done),
            _ => done,
        };
    }

    watch_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let run_returned = std::time::Instant::now();
    key_watcher::stop_watcher(key_watcher).await;
    slow_turn_end_step("key watcher stop", run_returned);
    if turn_duration_ms.is_none() {
        turn_duration_ms = Some(turn_start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
    }

    if agent.history_revision() != saved_revision.load(std::sync::atomic::Ordering::Relaxed) {
        super::session::persist_compaction_tail(
            agent,
            config,
            session_state,
            cwd,
            tui.as_ref().map(|(state, _)| state),
        )
        .await;
        initial_count = agent.messages().len();
    }
    let mut auth_relogin: Option<String> = None;
    let mut limited = false;
    match run_result {
        Ok(_) => {
            super::fallback::forget();
            crate::setup::catalog::record_provider_turn(config);
            *resumable = false;
            persist_turn_messages(
                &mut *session_state,
                agent,
                config,
                cwd,
                initial_count,
                turn_usage,
                turn_duration_ms,
            )
            .await;
            if interactive && let Some((shared, _)) = tui {
                let answer = agent
                    .messages()
                    .last()
                    .filter(|m| m.role == gray_core::message::Role::Assistant)
                    .map(|m| m.text_content())
                    .unwrap_or_default();
                shared
                    .lock()
                    .expect("tui lock")
                    .start_turn_end_action(&answer);
            }
        }
        Err(CoreError::Cancelled) => {
            *resumable = true;
            persist_turn_messages(
                &mut *session_state,
                agent,
                config,
                cwd,
                initial_count,
                turn_usage,
                turn_duration_ms,
            )
            .await;
            mark_turn_interrupted(&*session_state, turn_duration_ms);
            if super::HUNG_UP.load(std::sync::atomic::Ordering::Relaxed) {
                mark_turn_cut(&*session_state);
            } else {
                mark_turn_ended(&*session_state);
            }
            let wall_note = wall_hit
                .load(std::sync::atomic::Ordering::Relaxed)
                .then_some(config.max_wall_secs)
                .flatten()
                .map(|max| {
                    format!(
                        "max wall time {max}s reached — stopping (raise with --max-wall-secs SECS)"
                    )
                });
            if interactive {
                if let Some((shared, _)) = tui {
                    let mut t = shared.lock().expect("tui lock");
                    t.end_thinking();
                    t.discard_held_punctuation();
                    t.flush_markdown();

                    t.ensure_gap();
                    t.push_dim(INTERRUPTED_NOTICE.to_string());
                    if let Some(note) = &wall_note {
                        t.push_dim(format!("  {note}"));
                    }
                }
            } else if !crate::stdio::is_active() {
                say(None, "(interrupted — press Enter to continue)");
            }
            if !interactive && let Some(note) = &wall_note {
                say(None, note);
            }
        }
        Err(e) => {
            *resumable = true;
            persist_turn_messages(
                &mut *session_state,
                agent,
                config,
                cwd,
                initial_count,
                turn_usage,
                turn_duration_ms,
            )
            .await;
            mark_turn_cut(&*session_state);
            let surface = match interactive && tui.is_some() {
                true => crate::repl::format::ErrorSurface::Terminal,
                false if crate::stdio::is_active() => crate::repl::format::ErrorSurface::Gui,
                false => crate::repl::format::ErrorSurface::Terminal,
            };
            let msg = crate::repl::format::format_core_error_for(&e, &config.base_url, surface);
            if let gray_core::error::CoreError::Quota { message, resets_in } = e.class() {
                crate::usage_cache::note_quota(&config.provider_id, message, *resets_in);
                limited = true;
            }

            let previous_key = config.api_key.clone();
            let mut reloaded = matches!(e.class(), gray_core::error::CoreError::Auth(_))
                && crate::setup::adopt_saved_key(config);
            if reloaded {
                let sid = session_state.as_ref().map(|s| s.session_id.as_str());
                match build_agent(config, cwd, sid).await {
                    Ok(built) => {
                        let history = agent.messages().to_vec();
                        *agent = built.with_messages(history);
                    }

                    Err(_) => {
                        config.api_key = previous_key;
                        reloaded = false;
                    }
                }
            }

            if !reloaded
                && interactive
                && tui.is_some()
                && matches!(e.class(), gray_core::error::CoreError::Auth(_))
            {
                auth_relogin = crate::setup::active_connect_id(config);
            }
            const RELOADED: &str =
                "the API key saved for this provider changed on disk; reloaded it";
            if interactive {
                if let Some((shared, _)) = tui {
                    let mut t = shared.lock().expect("tui lock");
                    t.end_thinking();
                    t.flush_markdown();
                    t.ensure_gap();

                    t.mark_turn_failed();
                    t.push_error(&msg);
                    if matches!(e.class(), CoreError::Quota { .. }) {
                        t.push_dim(
                            "Switch models with /models, then press Enter to continue.".into(),
                        );
                    }
                    if reloaded {
                        super::notice::push_notice(&mut t, "API key reloaded", RELOADED, false);
                    }
                }
            } else {
                let hint = match crate::stdio::is_active() {
                    true => "",
                    false => "\n(press Enter to continue)",
                };
                say_err(None, &format!("{msg}{hint}"));
                if reloaded {
                    say_err(None, RELOADED);
                }
            }
        }
    }
    agent.flush_turn_end().await;
    slow_turn_end_step("run end to end_turn", run_returned);
    if let Some(s) = &tui_stream {
        s.lock()
            .expect("tui lock")
            .end_turn(stream_clock.streamed_ms().unwrap_or(0));
        if settled && let Some(line) = changed_line(&changed) {
            say(Some(s), &line);
        }
    }

    let model_switch = {
        let slot = model_slot.lock().unwrap_or_else(|e| e.into_inner());
        key_watcher::ModelSlot {
            config: slot.config.clone(),
            picked: slot.picked,
            removed: slot.removed,
            connect: slot.connect.clone(),
        }
    };
    let switched = model_switch.picked || model_switch.removed;
    super::handlers::apply_turn_model_switch(
        model_switch,
        config,
        cwd,
        agent_slot,
        tui_stream.as_ref(),
        turn_session_id.as_deref(),
        pending_command,
    )
    .await;
    if interactive {
        drain_queued_input(tui, pending_command, pending_images);
    }
    if pending_command.is_none()
        && let Some(id) = auth_relogin
    {
        *pending_command = Some(ReplCommand::ProviderLogin(id));
    }
    if limited
        && !switched
        && super::fallback::take_over(
            config,
            cwd,
            agent_slot,
            tui_stream.as_ref(),
            turn_session_id.as_deref(),
        )
        .await
        && pending_command.is_none()
    {
        if let Some(t) = &tui_stream {
            let mut t = t.lock().expect("tui lock");
            t.push_user_prompt(super::fallback::CONTINUE, &[], true);
        }
        *pending_command = Some(ReplCommand::Prompt(super::fallback::CONTINUE.into()));
    }
    let control = crate::host::take_control(turn_session_id.as_deref());
    if finished && pending_command.is_none() {
        *pending_command = control.map(ReplCommand::Control);
    }
    let _ = crate::host::take_new_session(None);
    crate::term_signals::turn_end(cwd);
    Ok(())
}

fn changed_line(files: &[String]) -> Option<String> {
    const NAMED: usize = 3;
    if files.is_empty() {
        return None;
    }
    let mut line = format!("Changed {}", files[..files.len().min(NAMED)].join(", "));
    line.retain(|c| !c.is_control());
    if files.len() > NAMED {
        line.push_str(&format!(" and {} more", files.len() - NAMED));
    }
    if crate::plugin_cli::completions("diff")
        .iter()
        .any(|(name, _)| name == "diff")
    {
        line.push_str(" · /diff");
    }
    line.push_str(" · /undo");
    Some(line)
}

fn prompt_message(
    text: &str,
    images: &mut Vec<std::path::PathBuf>,
    cwd: &std::path::Path,
) -> Message {
    let link_scan: String = {
        let mut s = String::with_capacity(text.len());
        let mut last = 0usize;
        for (range, _) in super::attachments::attachment_markers(text) {
            s.push_str(&text[last..range.start]);
            last = range.end;
        }
        s.push_str(&text[last..]);
        s
    };
    for p in super::attachments::extract_inline_image_paths(&link_scan, cwd) {
        if !images.contains(&p) {
            images.push(p);
        }
    }
    build_user_message_with_attachments(text, images)
}

fn steer_message(
    text: String,
    mut images: Vec<std::path::PathBuf>,
    cwd: &std::path::Path,
) -> gray_core::agent::Steer {
    let message = prompt_message(&text, &mut images, cwd);
    let attachments = images.iter().map(|p| p.display().to_string()).collect();
    gray_core::agent::Steer {
        text,
        attachments,
        message,
    }
}

pub(crate) fn drain_queued_input(
    tui: &Option<(
        crate::composer::SharedTui,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    )>,
    pending_command: &mut Option<ReplCommand>,
    pending_images: &mut Vec<std::path::PathBuf>,
) {
    let Some((shared, _)) = tui else {
        return;
    };
    let mut t = shared.lock().expect("tui lock");
    if let Some(text) = t.local_command.take() {
        let parsed = parse_command(&text);
        if !parsed.runs_local() {
            t.push_user_prompt(&text, &[], false);
        }
        drop(t);
        *pending_command = Some(parsed);
    } else if let Some((qtext, qimages)) = pop_actionable(&mut t.queued_inputs) {
        let parsed = parse_command(&qtext);
        if !parsed.runs_local() {
            t.push_user_prompt(&qtext, &qimages, !qtext.starts_with('/'));
        }
        drop(t);
        *pending_command = Some(parsed);
        *pending_images = qimages;
    }
}

fn pop_actionable(
    queued: &mut std::collections::VecDeque<(String, Vec<std::path::PathBuf>)>,
) -> Option<(String, Vec<std::path::PathBuf>)> {
    loop {
        match queued.pop_front() {
            Some((qt, qi))
                if qi.is_empty() && crate::tui::sanitize_user_text(&qt).trim().is_empty() => {}
            other => return other,
        }
    }
}

fn take_steerable(
    queued: &mut std::collections::VecDeque<(String, Vec<std::path::PathBuf>)>,
) -> Option<(String, Vec<std::path::PathBuf>)> {
    loop {
        let (text, _) = queued.front()?;
        let command =
            text.starts_with('/') && !crate::composer::transcript::is_command_prompt(text);
        if command {
            return None;
        }
        let (text, images) = queued.pop_front().expect("front checked above");
        if !crate::tui::sanitize_user_text(&text).trim().is_empty() || !images.is_empty() {
            return Some((text, images));
        }
    }
}

fn steer_direct_send(
    tui: Option<&crate::composer::SharedTui>,
    sid: Option<&str>,
) -> Option<(String, Vec<std::path::PathBuf>)> {
    let home = crate::setup::gray_home().ok()?;
    let sid = sid?;
    let msg = crate::session_send::claim_steerable(&home, sid);
    if let Some(shared) = tui {
        let pending: Vec<(String, Vec<std::path::PathBuf>)> =
            crate::session_send::peek_sends(&home, sid)
                .into_iter()
                .map(|m| (crate::session_send::display_for(&m), m.attachments))
                .collect();
        let mut t = shared.lock().expect("tui lock");
        if t.queued_sends != pending {
            t.queued_sends = pending;
            let _ = t.draw();
        }
        if let Some(msg) = &msg {
            let text = crate::session_send::display_for(msg);
            t.flush_markdown();
            t.end_thinking();
            t.push_user_prompt(&text, &msg.attachments, true);
            let _ = t.draw();
        }
    }
    msg.map(|m| (crate::session_send::prompt_for(&m), m.attachments))
}

fn steer_inbox(
    tui: Option<&crate::composer::SharedTui>,
    sid: Option<&str>,
) -> Option<(String, Vec<std::path::PathBuf>)> {
    let home = crate::setup::gray_home().ok()?;
    let delivered = crate::session_mailbox::drain_session_inbox(&home, sid?);
    if delivered.is_empty() {
        return None;
    }
    if let Some(shared) = tui {
        let mut t = shared.lock().expect("tui lock");
        t.flush_markdown();
        t.end_thinking();
    }
    for d in &delivered {
        if let Some(card) = crate::composer::transcript::MonitorCard::of(&d.prompt)
            && (tui.is_some() || crate::stdio::is_active())
        {
            match tui {
                Some(shared) => {
                    let (header, body) = super::notice::monitor_card_lines(&card);
                    shared.lock().expect("tui lock").push_tool_box(header, body);
                }
                None => crate::stdio::emit_say_in_turn(&d.card),
            }
            continue;
        }
        match (&d.cron, tui, &d.spec) {
            (Some(c), Some(shared), _) => {
                let mut t = shared.lock().expect("tui lock");
                let (header, body) = super::notice::cron_card_lines(c, t.width());
                t.push_tool_box(header, body);
            }
            (None, Some(shared), Some(spec)) => {
                let mut t = shared.lock().expect("tui lock");
                let (header, body) = super::notice::spec_card_lines(spec, t.width());
                t.push_tool_box(header, body);
            }
            (Some(c), None, _) if crate::stdio::is_active() && c.name.starts_with("subagent/") => {
                crate::stdio::emit_say_in_turn(&d.card)
            }
            _ => say(tui, &d.card),
        }
    }
    if let Some(shared) = tui {
        let _ = shared.lock().expect("tui lock").draw();
    }
    Some((
        delivered
            .into_iter()
            .map(|d| d.prompt)
            .collect::<Vec<_>>()
            .join("\n\n"),
        Vec::new(),
    ))
}

fn steer_queued_input(
    tui: Option<&crate::composer::SharedTui>,
) -> Option<(String, Vec<std::path::PathBuf>)> {
    let mut t = tui?.lock().expect("tui lock");
    let (text, images) = take_steerable(&mut t.queued_inputs)?;
    t.flush_markdown();
    t.end_thinking();
    t.push_user_prompt(&text, &images, true);
    let _ = t.draw();
    Some((text, images))
}

use super::*;

#[derive(Debug, Default, Clone)]
pub(crate) struct SessionTotals {
    pub(crate) turns: usize,
    pub(crate) input: usize,
    pub(crate) output: usize,
    pub(crate) cost: f64,
    pub(crate) total_duration_ms: u64,
    pub(crate) timed_turns: usize,

    pub(crate) cache_input: usize,
    pub(crate) cache_read: usize,

    pub(crate) cache_write: usize,

    pub(crate) saved: f64,

    pub(crate) input_price: Option<f64>,

    pub(crate) output_price: Option<f64>,
}

impl SessionTotals {
    pub(crate) fn with_pricing(mut self, config: &Config) -> Self {
        self.input_price = config.input_price;
        self.output_price = config.output_price;
        self
    }

    pub(crate) fn cost_of(&self, usage: &gray_core::event::Usage, model: &str) -> Option<f64> {
        match (self.input_price, self.output_price) {
            (Some(input), Some(output)) => {
                Some(crate::print_meter::explicit_cost_usd(usage, input, output))
            }
            _ => crate::setup::turn_cost(usage, model),
        }
    }
    pub(crate) fn add(
        &mut self,
        usage: &gray_core::event::Usage,
        model: &str,
        duration_ms: Option<u64>,
    ) {
        self.turns += 1;
        self.input += usage.input_tokens;
        self.output += usage.output_tokens;

        let read = usage.cache_read_input_tokens.max(usage.cached_tokens);
        let write = usage.cache_write_input_tokens;
        if usage.reports_cache() {
            self.cache_input += usage.input_tokens;
        }
        self.cache_read += read;
        self.cache_write += write;
        let cost = self.cost_of(usage, model);
        if let Some(c) = cost {
            self.cost += c;
        }
        if let Some(rate) = crate::setup::get_model_rate(model)
            && rate.has_cache_prices
            && let (Some(full), Some(actual)) = (crate::setup::uncached_cost(usage, model), cost)
        {
            self.saved += full - actual;
        }
        if let Some(ms) = duration_ms {
            self.total_duration_ms += ms;
            self.timed_turns += 1;
        }
    }

    pub(crate) fn from_entries(
        entries: &[crate::session_store::SessionEntry],
        model: &str,
    ) -> Self {
        crate::setup::context::warm_rates_from_disk_cache();
        let mut t = SessionTotals::default();
        for e in entries.iter().filter(|e| e.usage.is_some()) {
            let u = e.usage.as_ref().expect("filtered");
            t.add(u, model, e.duration_ms);
        }
        t
    }
}

pub(crate) fn turn_tokens_per_second(output_tokens: usize, duration_ms: u64) -> Option<u64> {
    if output_tokens == 0 || duration_ms == 0 {
        return None;
    }
    Some((output_tokens as f64 * 1000.0 / duration_ms as f64).round() as u64)
}

pub(crate) fn turn_footer(
    usage: &gray_core::event::Usage,
    model: &str,
    totals: &SessionTotals,
    duration_ms: Option<u64>,
    streamed_ms: Option<u64>,
) -> String {
    let base = format!(
        "{} {} tokens",
        crate::tui::glyph("\u{2b22}", "#"),
        crate::repl::fmt_usage(usage.total())
    );
    let rate = streamed_ms
        .and_then(|ms| turn_tokens_per_second(usage.output_tokens, ms))
        .map(|t| format!("  {t} tps"))
        .unwrap_or_default();
    let time = duration_ms
        .map(|ms| format!("  {}", crate::repl::format::fmt_duration_ms(ms)))
        .unwrap_or_default();
    match totals.cost_of(usage, model) {
        Some(c) if totals.turns > 1 => format!(
            "{base}{rate}{time}  {} ({} session)",
            crate::setup::format_cost(c),
            crate::setup::format_cost(totals.cost)
        ),
        Some(c) => format!("{base}{rate}{time}  {}", crate::setup::format_cost(c)),
        None => format!("{base}{rate}{time}"),
    }
}

async fn pick_compaction_model(
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    bg: Option<&crate::setup::BackgroundSnapshot>,
) -> Option<String> {
    const SAME: &str = "Same as chat model";
    let mut items: Vec<(String, String)> = vec![(String::new(), SAME.to_string())];
    let mut rows = crate::setup::canonical_model_rows(config);
    if rows.is_empty() {
        rows = crate::setup::provider_models_for_config(config).1;
    }
    items.extend(rows.into_iter().filter(|(id, _)| !id.is_empty()));
    let selected = config
        .compaction_model
        .as_deref()
        .and_then(|m| items.iter().position(|(id, _)| id == m))
        .unwrap_or(0);
    let bg = bg
        .cloned()
        .unwrap_or_else(crate::setup::BackgroundSnapshot::default_initial);
    let footer_note = "No prompt-cache reuse; falls back to chat model";
    let picked = with_modal_sync(tui, || {
        let mut picker = crate::repl::picker::ListPicker {
            title: "Compaction model",
            items: &items,
            label: Box::new(|r: &(String, String)| {
                if r.0.is_empty() {
                    r.1.as_str()
                } else {
                    r.0.as_str()
                }
            }),
            trailing: None,
            footer: Some(Box::new(move || {
                vec![ratatui::text::Line::from(ratatui::text::Span::styled(
                    footer_note,
                    ratatui::style::Style::default().fg(crate::theme::theme().text_muted),
                ))]
            })),
            on_highlight: None,
            gap_before: None,
            selected,
            current: Some(selected),
        };
        crate::repl::picker::run_list_picker(&mut picker, &bg)
    });
    let Ok(Some(i)) = picked else { return None };
    let new = (!items[i].0.is_empty()).then(|| items[i].0.clone());
    if new == config.compaction_model {
        return None;
    }
    config.compaction_model = new.clone();
    let stored = crate::setup::saved_config_path().and_then(|path| {
        let _lock = crate::setup::lock_saved_config_at(&path).ok();
        let mut saved = crate::setup::load_saved_config_at(&path);
        saved.compaction_model = new;
        crate::setup::save_saved_config_at(&path, &saved)
    });
    if let Some(a) = agent.as_mut() {
        let sid = a.session_id().map(str::to_string);
        a.set_compaction_provider(crate::compaction_provider(config, cwd, sid.as_deref()).await);
    }
    let label = crate::setup::compaction_label(config);
    Some(match stored {
        Ok(()) => format!("compaction → {label}"),
        Err(e) => {
            log::error!(target: "gray_config", "compaction model not saved: {e:#}");
            format!("compaction → {label} for this session only; not saved: {e:#}")
        }
    })
}

pub(crate) async fn handle_context_window(
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    direct: Option<String>,
    tui: Option<&crate::composer::SharedTui>,
) {
    fn emit(msg: String, tui: Option<&crate::composer::SharedTui>, ok: bool) {
        if let Some(shared) = tui {
            let mut t = shared.lock().expect("tui lock");
            if ok {
                t.push_action("Context updated", Some(&msg));
            } else {
                super::notice::push_notice(&mut t, "Context update failed", &msg, true);
            }
            t.ensure_gap();
            let _ = t.draw();
        } else if ok {
            say(None, &format!("✓ Context updated: {msg}"));
        } else {
            say(None, &msg);
        }
    }
    fn collect_parts(
        cwd: &Path,
        agent: &Option<Agent>,
        tui: Option<&crate::composer::SharedTui>,
    ) -> crate::setup::ContextParts {
        let messages: &[Message] = agent.as_ref().map(|a| a.messages()).unwrap_or(&[]);
        let latest = tui.and_then(|t| t.lock().ok().and_then(|g| g.latest_usage));
        let tools = agent.as_ref().map(|a| a.request_tools());
        collect_context_parts(cwd, messages, latest, tools.as_deref())
    }
    let Some(val) = direct else {
        if tui.is_some() {
            use crate::setup::ContextModalExit;
            let model = config.model.clone().unwrap_or_default();
            let breakdown = collect_parts(cwd, agent, tui);
            let bg = tui.map(|s| s.lock().expect("tui lock").snapshot());
            let mut changes: Vec<String> = Vec::new();
            loop {
                let res = with_modal_sync(tui, || {
                    crate::setup::run_context_modal(config, &breakdown, &model, bg.as_ref())
                });
                match res {
                    Ok(ContextModalExit::PickCompaction(diff)) => {
                        changes.extend(diff);
                        if let Some(change) =
                            pick_compaction_model(config, cwd, agent, tui, bg.as_ref()).await
                        {
                            changes.push(change);
                        }
                    }
                    Ok(ContextModalExit::Closed(diff)) => {
                        changes.extend(diff);
                        break;
                    }
                    Err(e) => {
                        emit(format!("context error: {e}"), tui, false);
                        return;
                    }
                }
            }
            if changes.is_empty() {
                if let Some(shared) = tui {
                    shared.lock().expect("tui lock").ensure_gap();
                }
            } else {
                emit(changes.join("  "), tui, true);
            }
        } else {
            say(
                tui,
                &context_breakdown_text(config, &collect_parts(cwd, agent, tui)),
            );
        }
        return;
    };
    let lower = val.trim().to_lowercase();
    if lower.is_empty() || lower == "status" || lower == "show" {
        say(
            tui,
            &context_breakdown_text(config, &collect_parts(cwd, agent, tui)),
        );
        return;
    }
    let (msg, ok) = apply_context_arg(config, &val);
    emit(msg, tui, ok);
}

pub(crate) fn persist_context_window(config: &Config, field: usize) -> anyhow::Result<()> {
    let path = crate::setup::saved_config_path()?;
    let _cfg_lock = crate::setup::lock_saved_config_at(&path)?;
    let mut saved = crate::setup::load_saved_config_at(&path);
    match field {
        0 => saved.remember_window(
            &crate::setup::context::limits_key(config),
            config.context_window,
        ),
        1 => saved.context_reserve = config.context_reserve,
        _ => saved.context_keep = config.context_keep,
    }
    crate::setup::save_saved_config_at(&path, &saved)
}

fn persist_note(config: &Config, field: usize) -> String {
    match persist_context_window(config, field) {
        Ok(()) => String::new(),
        Err(e) => format!(" — not saved for the next launch: {e:#}"),
    }
}

pub(crate) fn collect_context_parts(
    cwd: &Path,
    messages: &[Message],
    latest: Option<gray_core::event::Usage>,
    tools: Option<&[gray_core::message::ToolDef]>,
) -> crate::setup::ContextParts {
    let sys = crate::sys_prompt_path()
        .ok()
        .and_then(|p| load_or_create_system_prompt_at(&p).ok())
        .map(|s| crate::setup::estimate_str_tokens(&crate::system_prompt::strip_comments(&s)))
        .unwrap_or(0);
    let tools_toks = match tools {
        Some(defs) => serde_json::to_string(defs),
        None => serde_json::to_string(&crate::profile::builtin_registry().defs()),
    }
    .map(|s| crate::setup::estimate_str_tokens(&s))
    .unwrap_or(0);

    let history_est = messages.iter().map(crate::compact::estimate_tokens).sum();
    let messages = match latest.map(|u| u.total()).filter(|t| *t > 0) {
        Some(total) => total.saturating_sub(sys.saturating_add(tools_toks)),
        None => history_est,
    };
    let project = crate::project_context::project_context_block(cwd)
        .map(|b| crate::setup::estimate_str_tokens(&b))
        .unwrap_or(0);
    crate::setup::ContextParts {
        system_prompt: sys,
        project_context: project,
        tools: tools_toks,
        messages,
    }
}

pub(crate) fn context_breakdown_text(
    config: &Config,
    parts: &crate::setup::ContextParts,
) -> String {
    let model = config.model.as_deref().unwrap_or("");
    let window = crate::setup::resolve_model_context_length(model);
    let max = crate::setup::model_max_context(model);
    let source = crate::setup::context_source(model);
    let reserve = crate::setup::user_reserve_tokens_for(window);
    let keep = crate::setup::user_keep_for(window);
    let used = parts.used();
    let free = parts.free(window, reserve);

    let compact_at = crate::compact::effective_compact_ceiling(config);
    let pct = |n: usize| {
        n.checked_mul(100)
            .and_then(|v| v.checked_div(window))
            .unwrap_or(0)
    };
    let f = crate::setup::format_context_length;
    let model_label = if model.is_empty() { "no model" } else { model };
    format!(
        "Context Usage  {model_label}\n\
         {}/{} tokens ({}%) — source: {source} (max {})\n\
         \n\
         Estimated usage by category:\n\
           \x20 System prompt:      {} tokens ({}%)\n\
           \x20 Project context:    {} tokens ({}%)\n\
           \x20 System tools:       {} tokens ({}%)\n\
           \x20 Messages:           {} tokens ({}%)\n\
           \x20 Free space:         {} tokens ({}%)\n\
           \x20 Autocompact buffer: {} tokens ({}%)\n\
           \x20 Compacts at:        {} tokens ({}%)\n\
         \n\
         Settings: reserve: {}  keep: {}\n\
         Commands:\n\
           \x20 /context <size>\n\
           \x20 /context reserve <size>\n\
           \x20 /context keep <size>\n\
           \x20 /context auto",
        f(used),
        f(window),
        pct(used),
        f(max),
        f(parts.system_prompt),
        pct(parts.system_prompt),
        f(parts.project_context),
        pct(parts.project_context),
        f(parts.tools),
        pct(parts.tools),
        f(parts.messages),
        pct(parts.messages),
        f(free),
        pct(free),
        f(reserve),
        pct(reserve),
        f(compact_at),
        pct(compact_at),
        f(reserve),
        f(keep),
    )
}

pub(crate) fn apply_context_arg(config: &mut Config, val: &str) -> (String, bool) {
    let lower = val.trim().to_lowercase();
    if lower == "auto" || lower == "clear" || lower == "reset" || lower == "0" {
        config.context_window = None;
        crate::setup::set_user_context_window(None);
        let note = persist_note(config, 0);

        if let Some(m) = config.model.clone()
            && crate::setup::get_cached_model_context(&m).is_none()
        {
            crate::setup::warm_model_context_cache(config);
        }
        let effective =
            crate::setup::resolve_model_context_length(config.model.as_deref().unwrap_or(""));
        return (
            format!(
                "window reset to auto ({} / {}){note}",
                effective,
                crate::setup::format_context_length(effective)
            ),
            true,
        );
    }

    let mut parts = lower.splitn(2, char::is_whitespace);
    let head = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    if head == "reserve" || head == "keep" {
        let is_reserve = head == "reserve";
        if rest.is_empty() || rest == "status" || rest == "show" {
            let window =
                crate::setup::resolve_model_context_length(config.model.as_deref().unwrap_or(""));
            let cur = if is_reserve {
                crate::setup::user_reserve_tokens_for(window)
            } else {
                crate::setup::user_keep_for(window)
            };
            return (
                format!(
                    "{head}: {} ({})",
                    cur,
                    crate::setup::format_context_length(cur)
                ),
                false,
            );
        }
        if rest == "auto" || rest == "clear" || rest == "reset" || rest == "default" {
            if is_reserve {
                config.context_reserve = None;
                crate::setup::set_user_reserve_tokens(None);
            } else {
                config.context_keep = None;
                crate::setup::set_user_keep_recent_tokens(None);
            }
            let note = persist_note(config, if is_reserve { 1 } else { 2 });
            return (format!("{head} cleared → auto{note}"), true);
        }
        if !is_reserve && (rest == "off" || rest == "0") {
            config.context_keep = Some(0);
            crate::setup::set_user_keep_recent_tokens(Some(0));
            let note = persist_note(config, 2);
            return (format!("keep set to 0 (summary only){note}"), true);
        }
        return match crate::setup::parse_context_window(rest) {
            Some(n) if n > 0 => {
                if is_reserve {
                    config.context_reserve = Some(n);
                    crate::setup::set_user_reserve_tokens(Some(n));
                } else {
                    config.context_keep = Some(n);
                    crate::setup::set_user_keep_recent_tokens(Some(n));
                }
                let note = persist_note(config, if is_reserve { 1 } else { 2 });
                (
                    format!(
                        "{head} set to {n} tokens ({}){note}",
                        crate::setup::format_context_length(n)
                    ),
                    true,
                )
            }
            _ => (
                format!("invalid value '{rest}' — use e.g. 16k, 20000, or 'auto' to clear"),
                false,
            ),
        };
    }
    match crate::setup::parse_context_window(val) {
        Some(n) if n > 0 => {
            let model = config.model.as_deref().unwrap_or("");
            let (final_n, clamped) = match crate::setup::context::known_model_context(model) {
                Some(max) if n > max => (max, true),
                _ => (n, false),
            };
            config.context_window = Some(final_n);
            crate::setup::set_user_context_window(Some(final_n));
            let note = persist_note(config, 0);
            let msg = if clamped {
                format!(
                    "window clamped to model max {} ({}) — requested {}{note}",
                    final_n,
                    crate::setup::format_context_length(final_n),
                    crate::setup::format_context_length(n)
                )
            } else {
                format!(
                    "window set to {} tokens ({}){note}",
                    final_n,
                    crate::setup::format_context_length(final_n)
                )
            };
            (msg, true)
        }
        _ => (
            format!("invalid value '{val}' — use e.g. 128000, 128k, 1m, or 'auto' to clear"),
            false,
        ),
    }
}

pub(super) fn push_compaction_card(
    tui: Option<&crate::composer::SharedTui>,
    elapsed: &str,
    detail: &str,
) {
    match tui {
        Some(shared) => {
            shared
                .lock()
                .expect("tui lock")
                .push_action("Context compacted", Some(&format!("{elapsed}  {detail}")));
        }
        None if crate::stdio::is_active() => {}
        None => say(None, &format!("Context compacted  {elapsed}  {detail}\n")),
    }
}

pub(crate) async fn handle_compact(
    config: &Config,
    cwd: &Path,
    custom_instructions: Option<String>,
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) {
    if agent.is_none() {
        reload_agent(
            agent,
            config,
            cwd,
            session_state.as_ref().map(|s| s.session_id.as_str()),
            tui,
        )
        .await;
    }
    let Some(ag) = agent.as_mut() else {
        super::notice::tell(
            tui,
            "Compaction failed",
            "(no provider connected)",
            true,
            "compaction failed (no provider connected)",
        );
        return;
    };

    if ag.messages().is_empty() && !pending_history.is_empty() {
        ag.set_messages(super::take_pending_history(pending_history));
    }

    let messages = ag.messages().to_vec();
    if messages.is_empty() {
        super::notice::tell(
            tui,
            "Nothing to compact",
            "(conversation is empty)",
            false,
            "nothing to compact (conversation is empty)",
        );
        return;
    }

    let msg_count = messages.len();

    let before = crate::stdio::compacting(&messages);
    let compaction_id = format!("manual-{}", uuid::Uuid::new_v4().as_simple());
    if let Some(shared) = tui {
        shared
            .lock()
            .expect("tui lock")
            .begin_compaction(compaction_id.clone());
    }

    let watch_cancel = tokio_util::sync::CancellationToken::new();
    let watch_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let key_watcher = tui.map(|shared| {
        crate::repl::key_watcher::spawn_key_watcher_with_typing(
            watch_cancel.clone(),
            watch_stop.clone(),
            Some(shared.clone()),
            cwd.to_path_buf(),
            None,
        )
    });

    let compact_res = tokio::select! {
        _ = watch_cancel.cancelled() => None,
        r = crate::compact::compact_with_keep(
            ag,
            custom_instructions.as_deref(),
            crate::setup::user_keep_recent_tokens(),
        ) => Some(r),
    };

    watch_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(watcher) = key_watcher {
        crate::repl::key_watcher::stop_watcher(watcher).await;
    }

    let elapsed = tui
        .and_then(|shared| {
            shared
                .lock()
                .expect("tui lock")
                .finish_compaction(&compaction_id, None)
        })
        .unwrap_or_default();
    let elapsed_str = crate::composer::fmt_elapsed_compact(elapsed.as_secs());

    if !matches!(compact_res, Some(Ok(Some(_)))) {
        crate::stdio::end_compaction();
    }

    let Some(compact_res) = compact_res else {
        if let Some(shared) = tui {
            let mut t = shared.lock().expect("tui lock");
            t.push_dim("■ compaction cancelled".to_string());
            t.ensure_gap();
        }
        return;
    };

    match compact_res {
        Ok(Some(summary)) => {
            if let Some(state) = session_state
                && let Err(e) = state
                    .store
                    .append_compaction_replacement(&state.session_id, ag.messages())
                    .await
            {
                let message = format!(
                    "compaction summary did not save: {e} — resuming this session will replay both halves"
                );
                if let Some(shared) = tui {
                    shared
                        .lock()
                        .expect("tui lock")
                        .push_dim(format!("■ {message}"));
                } else {
                    say(None, &message);
                }
            }

            if let Some(shared) = tui {
                let mut t = shared.lock().expect("tui lock");
                let est = crate::compact::estimate_context_tokens(ag.messages(), None);
                t.seed_estimate_usage(est);

                t.reset_cache();
            }

            let detail = format!("{elapsed_str}  {msg_count} messages \u{2192} summary");
            if let Some(shared) = tui {
                let mut tui = shared.lock().expect("tui lock");
                tui.push_action("Context compacted", Some(&detail));
                tui.push_compaction_summary(&summary);
                tui.ensure_gap();
            } else if crate::stdio::is_active() {
                crate::stdio::compacted(before, ag.messages(), "asked");
            } else {
                say(None, &format!("Context compacted  {detail}\n"));
                say(None, &format!("{summary}\n"));
            }
        }
        Ok(None) => {
            super::notice::tell(
                tui,
                "Nothing to compact",
                "(a summary would not be smaller than the history it replaces)",
                false,
                "nothing to compact (a summary would not be smaller than the history it replaces)",
            );
        }
        Err(e) => {
            super::notice::tell(
                tui,
                "Compaction failed",
                &e.to_string(),
                true,
                &format!("compaction failed: {e}"),
            );
        }
    }
}

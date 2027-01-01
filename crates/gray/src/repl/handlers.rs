use super::*;

pub(crate) async fn handle_sys(
    config: &Config,
    cwd: &Path,
    action: SysAction,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
) {
    let path = match crate::sys_prompt_path() {
        Ok(p) => p,
        Err(e) => {
            say(tui, &format!("{e}"));
            return;
        }
    };
    match action {
        SysAction::Show => match load_or_create_system_prompt_at(&path) {
            Ok(body) => {
                say(
                    tui,
                    &format!("system prompt: {}\n---\n{body}\n---", path.display()),
                );
            }
            Err(e) => say_err(tui, &format!("failed to read {}: {e}", path.display())),
        },
        SysAction::Reset => {
            match crate::sys_editor::backup_before_overwrite(&path) {
                Ok(Some(backup)) => say(tui, &format!("backup: {}", backup.display())),
                Ok(None) => {}
                Err(e) => {
                    say_err(tui, &format!("backup failed ({e}) — reset aborted"));
                    return;
                }
            }
            if let Err(e) = std::fs::write(&path, crate::stamped_system_prompt(DEFAULT_SYS_PROMPT))
            {
                say_err(tui, &format!("failed to reset {}: {e}", path.display()));
                return;
            }
            say(
                tui,
                &format!("✓ system prompt restored to default ({})", path.display()),
            );
            reload_agent(agent, config, cwd, session_id, tui).await;
        }
        SysAction::Edit => {
            if let Err(e) = load_or_create_system_prompt_at(&path) {
                say(tui, &format!("{e}"));
                return;
            }
            let initial = std::fs::read_to_string(&path).unwrap_or_default();

            if let Err(e) = crate::sys_editor::backup_before_overwrite(&path) {
                say(
                    tui,
                    &format!("backup failed ({e}) — editing without a copy"),
                );
            }
            let tui_snap = tui.cloned();
            let editor_paused = if let Some(shared) = &tui_snap {
                let mut t = shared.lock().expect("tui lock");
                t.pending_resize = Some((
                    t.last_width,
                    std::time::Instant::now() + std::time::Duration::from_secs(3600),
                ));
                t.set_modal_open(true);
                true
            } else {
                false
            };
            let res = crate::sys_editor::run_external_editor(&path, &initial);
            if editor_paused && let Some(shared) = &tui_snap {
                let mut t = shared.lock().expect("tui lock");
                t.pending_resize = None;
                t.set_modal_open(false);
                if let Ok((cols, _)) = crossterm::terminal::size() {
                    t.reflow_on_resize(cols);
                } else {
                    let _ = t.draw();
                }
            }
            match res {
                Ok(Some(_)) => {
                    say(
                        tui,
                        "✓ system prompt saved — applies from your next message",
                    );
                    reload_agent(agent, config, cwd, session_id, tui).await;
                }
                Ok(None) => say(tui, "prompt unchanged"),
                Err(e) => say_err(tui, &format!("editor error: {e}")),
            }
        }
    }
}

pub(crate) fn undo_cut(messages: &[Message]) -> Option<usize> {
    messages
        .iter()
        .rposition(gray_sessions::snapshot::is_prompt)
}

fn file_summary(files: &[String]) -> String {
    match files.len() {
        0 => String::new(),
        1 => format!(" · restored {}", files[0]),
        n if n <= 3 => format!(" · restored {}", files.join(", ")),
        n => format!(
            " · restored {}, {} and {} more files",
            files[0],
            files[1],
            n - 2
        ),
    }
}

pub(crate) async fn rewind_to(
    cut: usize,
    messages: &[Message],
    files: Option<&[String]>,
    draft: &str,
    agent: &mut Option<Agent>,
    session_state: &Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
) -> anyhow::Result<gray_sessions::snapshot::Undo> {
    if let Some(state) = session_state {
        state.store.rewind(&state.session_id, cut).await?;
    }
    if let Some(agent) = agent {
        agent.set_messages(messages[..cut].to_vec());
    }
    std::sync::Arc::make_mut(pending_history).truncate(cut);
    let sid = session_state
        .as_ref()
        .map(|s| s.session_id.as_str().to_string());
    Ok(gray_sessions::snapshot::undo(sid.as_deref(), cut, messages, files, draft).await)
}

pub(crate) async fn handle_undo(
    retry: bool,
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) -> Option<String> {
    let messages = agent
        .as_ref()
        .map_or(pending_history.as_slice(), |a| a.messages())
        .to_vec();
    if messages.is_empty() {
        say(tui, "nothing to undo (no conversation yet)");
        return None;
    }
    let Some(cut) = undo_cut(&messages) else {
        say(tui, "nothing to undo (no turn of your own to drop)");
        return None;
    };
    drop_from(
        cut,
        retry,
        &messages,
        agent,
        session_state,
        pending_history,
        tui,
    )
    .await
}

fn turn_label(message: &Message) -> String {
    let text = message.text_content();
    let typed = text
        .split_once("\n<command-prompt>\n")
        .map_or(text.as_str(), |(line, _)| line);
    let flat = crate::tui::sanitize_user_text(typed)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.is_empty() {
        return "(attachment only)".to_string();
    }
    if flat.chars().count() > 90 {
        return format!("{}\u{2026}", flat.chars().take(90).collect::<String>());
    }
    flat
}

pub(crate) async fn handle_undo_pick(
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) {
    let Some(shared) = tui else {
        say(tui, "/undo pick needs the interactive terminal");
        return;
    };
    let Some(ag) = agent.as_ref() else {
        say(tui, "nothing to undo (no conversation yet)");
        return;
    };
    let messages = ag.messages().to_vec();
    let items: Vec<(usize, String)> = messages
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| gray_sessions::snapshot::is_prompt(m))
        .map(|(at, m)| (at, turn_label(m)))
        .collect();
    if items.is_empty() {
        say(tui, "nothing to undo (no turn of your own to drop)");
        return;
    }
    let bg = shared.lock().expect("tui lock").snapshot();
    let mut picker = super::picker::ListPicker {
        title: "Go back to before",
        items: &items,
        label: Box::new(|(_, label): &(usize, String)| label.as_str()),
        trailing: None,
        footer: None,
        on_highlight: None,
        gap_before: None,
        selected: 0,
        current: None,
    };
    let picked = with_modal_sync(tui, || super::picker::run_list_picker(&mut picker, &bg));
    let _ = shared.lock().expect("tui lock").draw();
    match picked {
        Ok(Some(i)) => {
            drop_from(
                items[i].0,
                false,
                &messages,
                agent,
                session_state,
                pending_history,
                tui,
            )
            .await;
        }
        Ok(None) => {}
        Err(e) => say_err(tui, &format!("turn picker failed: {e}")),
    }
}

fn last_code_block(text: &str) -> Option<String> {
    let mut found = None;
    let mut open: Option<(char, usize, usize, Vec<&str>)> = None;
    for line in text.lines() {
        let body = line.trim_start();
        let indent = line.len() - body.len();
        match open.as_mut() {
            Some((mark, len, strip, lines)) => {
                let run = body.chars().take_while(|c| c == mark).count();
                if run >= *len && body[run..].trim().is_empty() {
                    found = Some(lines.join("\n"));
                    open = None;
                } else {
                    lines.push(&line[indent.min(*strip)..]);
                }
            }
            None => {
                let Some(mark) = body.chars().next().filter(|c| matches!(c, '`' | '~')) else {
                    continue;
                };
                let len = body.chars().take_while(|c| *c == mark).count();
                if len >= 3 && !(mark == '`' && body[len..].contains('`')) {
                    open = Some((mark, len, indent, Vec::new()));
                }
            }
        }
    }
    found
}

pub(crate) fn copy_reply(
    messages: &[Message],
    arg: Option<&str>,
    tui: Option<&crate::composer::SharedTui>,
) {
    let code = match arg {
        None => false,
        Some("code") => true,
        Some(_) => {
            say(tui, "usage: /copy [code]");
            return;
        }
    };
    let mut replies = messages
        .iter()
        .rev()
        .filter(|m| m.role == gray_core::message::Role::Assistant)
        .map(Message::text_content)
        .filter(|t| !t.trim().is_empty());
    let found = if code {
        replies.find_map(|t| last_code_block(&t))
    } else {
        replies.next()
    };
    let Some(text) = found else {
        say(
            tui,
            if code {
                "nothing to copy (no code block in any reply)"
            } else {
                "nothing to copy (no reply yet)"
            },
        );
        return;
    };
    match crate::composer::input::copy_text(&text) {
        Ok(how) => {
            let what = if code { "code block" } else { "reply" };
            let n = text.lines().count();
            let s = if n == 1 { "" } else { "s" };
            say(
                tui,
                &format!("\u{2713} copied {what} ({n} line{s}){}", how.note()),
            );
        }
        Err(e) => say_err(tui, &format!("copy failed: {e}")),
    }
}

async fn drop_from(
    cut: usize,
    retry: bool,
    messages: &[Message],
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) -> Option<String> {
    let draft = tui
        .map(|t| t.lock().expect("tui lock").textarea.text().to_string())
        .unwrap_or_default();
    let undone = match rewind_to(
        cut,
        messages,
        None,
        &draft,
        agent,
        session_state,
        pending_history,
    )
    .await
    {
        Ok(undone) => undone,
        Err(e) => {
            say_err(tui, &format!("undo failed: {e}"));
            return None;
        }
    };
    say(
        tui,
        &format!(
            "\u{21b6} reverted{}{}",
            file_summary(&undone.files),
            if retry {
                " · retrying"
            } else {
                " · /redo to bring it back"
            }
        ),
    );
    if let Some(e) = &undone.error {
        say_err(tui, &format!("could not restore files: {e}"));
    }
    let prompt = messages[cut].text_content();
    if retry {
        return (!prompt.is_empty()).then_some(prompt);
    }
    if let (Some(t), Some(text)) = (tui, undone.replace_draft) {
        let mut t = t.lock().expect("tui lock");
        t.textarea.set_text(&text);
        t.textarea.set_cursor(text.len());
        let _ = t.draw();
    }
    None
}

pub(crate) async fn handle_redo(
    agent: &mut Option<Agent>,
    session_state: &mut Option<SessionState>,
    pending_history: &mut std::sync::Arc<Vec<Message>>,
    tui: Option<&crate::composer::SharedTui>,
) {
    let mut messages = agent
        .as_ref()
        .map_or(pending_history.as_slice(), |a| a.messages())
        .to_vec();
    let sid = session_state
        .as_ref()
        .map(|s| s.session_id.as_str().to_string());
    let Some(redo) = gray_sessions::snapshot::redo(sid.as_deref(), messages.len()).await else {
        say(
            tui,
            "nothing to redo (/redo only works after /undo, before your next message)",
        );
        return;
    };
    if let Some(state) = session_state.as_ref() {
        for message in &redo.dropped {
            if let Err(e) = state.store.append(&state.session_id, message).await {
                say_err(tui, &format!("redo could not save the turn: {e}"));
                break;
            }
        }
    }
    messages.extend(redo.dropped.iter().cloned());
    std::sync::Arc::make_mut(pending_history).extend(redo.dropped.iter().cloned());
    if let Some(agent) = agent {
        agent.set_messages(messages);
    }
    let files = match redo.files {
        0 => String::new(),
        1 => " · put 1 file back".to_string(),
        n => format!(" · put {n} files back"),
    };
    say(tui, &format!("\u{21b7} brought the turn back{files}"));
    if let Some(e) = &redo.error {
        say_err(tui, &format!("could not put files back: {e}"));
    }
    if let Some(t) = tui {
        let mut t = t.lock().expect("tui lock");
        if t.textarea.text() == redo.prompt {
            t.textarea.set_text("");
            let _ = t.draw();
        }
    }
}

pub(crate) async fn reload_agent(
    agent: &mut Option<Agent>,
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
    tui: Option<&crate::composer::SharedTui>,
) -> bool {
    let started = std::time::Instant::now();
    let old = agent.take();
    let mut rebuilt = match build_agent(config, cwd, session_id).await {
        Ok(a) => a,
        Err(e) => {
            say(tui, &format!("{e}"));
            *agent = old;
            return false;
        }
    };
    if let Some(old) = old {
        rebuilt = rebuilt.with_messages(old.messages().to_vec());
    }
    *agent = Some(rebuilt);
    log::debug!(target: "gray_timing", "reload_agent elapsed_ms={}", started.elapsed().as_millis());
    true
}

pub(crate) async fn switch_agent_model(
    agent: &mut Option<Agent>,
    config: &Config,
    cwd: &Path,
    session_id: Option<&str>,
    tui: Option<&crate::composer::SharedTui>,
) {
    let Some(old) = agent.take() else {
        reload_agent(agent, config, cwd, session_id, tui).await;
        if let (Some(agent), Some(sid)) = (agent.as_ref(), session_id) {
            super::session::remember_choice(agent, config, sid);
        }
        return;
    };
    let started = std::time::Instant::now();
    match crate::build_model_agent(config, cwd, session_id).await {
        Ok(fresh) => {
            let measured = old.measured_context_tokens();
            let messages = old.messages().to_vec();
            let mut fresh = fresh.with_tool_surface_of(old).with_messages(messages);
            if let Some(tokens) = measured {
                fresh.seed_context_usage(tokens, fresh.messages().len());
            }
            if let Some(sid) = session_id {
                super::session::remember_choice(&fresh, config, sid);
            }
            *agent = Some(fresh);
            log::debug!(target: "gray_timing", "switch_agent_model elapsed_ms={}", started.elapsed().as_millis());
        }
        Err(e) => {
            say(tui, &format!("{e}"));
            *agent = Some(old);
        }
    }
}

pub(crate) struct ModelApply {
    pub(crate) model: String,
    pub(crate) clamped: Option<(String, String)>,
}

pub(crate) fn default_choice_path() -> Option<std::path::PathBuf> {
    match crate::stdio::chat_has_begun() {
        true => None,
        false => crate::setup::saved_config_path().ok(),
    }
}

pub(crate) fn apply_model_selection(
    config: &mut Config,
    raw: &str,
    effort: Option<&str>,
    fast: Option<bool>,
) -> Result<ModelApply, String> {
    let path = default_choice_path();
    apply_model_selection_at(config, raw, effort, fast, path.as_deref())
}

pub(crate) fn apply_model_selection_at(
    config: &mut Config,
    raw: &str,
    effort: Option<&str>,
    fast: Option<bool>,
    saved_path: Option<&Path>,
) -> Result<ModelApply, String> {
    let (_, list_key, _) = crate::setup::picker_scope(config);
    let scope = crate::setup::variants::models_scope(config);
    let cached = crate::setup::saved_models_for(&list_key, &config.base_url);
    let mut checked = if cached.is_empty() {
        Err("no cached model list".to_string())
    } else {
        crate::setup::validate_direct_model_id(raw, &cached)
    };
    let cached_owner = if checked.is_err() {
        crate::setup::variant_owner(&scope, raw, &cached)
    } else {
        None
    };
    let cached_variant = if checked.is_err() && cached_owner.is_none() {
        crate::setup::decompose_model_variant(raw, &cached)
    } else {
        None
    };
    let mut live_rows: Vec<(String, String)> = Vec::new();
    if checked.is_err() && cached_owner.is_none() && cached_variant.is_none() {
        let started = std::time::Instant::now();
        let (_, known) = crate::setup::provider_models_for_config(config);
        checked = crate::setup::validate_direct_model_id(raw, &known);
        live_rows = known;
        log::debug!(target: "gray_timing", "model list live fetch elapsed_ms={}", started.elapsed().as_millis());
    }

    let mut ids = cached.clone();
    for row in live_rows {
        if !ids.iter().any(|(id, _)| *id == row.0) {
            ids.push(row);
        }
    }
    let (m, variant_tier, id_fast, variant_parts) = match checked {
        Ok(canonical) => match crate::setup::variant_owner(&scope, &canonical, &ids) {
            Some((row, v)) => (row, v.effort, v.fast, Some(v.parts)),
            None => match crate::setup::decompose_model_variant(&canonical, &ids) {
                Some((base, tier, fast)) => (base, tier, fast, None),
                None => (canonical, None, false, None),
            },
        },
        Err(msg) => {
            if let Some((row, v)) =
                cached_owner.or_else(|| crate::setup::variant_owner(&scope, raw, &ids))
            {
                (row, v.effort, v.fast, Some(v.parts))
            } else if let Some((base, tier, fast)) =
                cached_variant.or_else(|| crate::setup::decompose_model_variant(raw, &ids))
            {
                (base, tier, fast, None)
            } else {
                return Err(msg);
            }
        }
    };

    let fast = fast.or(id_fast.then_some(true));
    let _saved_lock = match saved_path {
        Some(path) => Some(crate::setup::lock_saved_config_at(path).map_err(|e| format!("{e:#}"))?),
        None => None,
    };
    let mut saved = saved_path
        .map(Path::to_path_buf)
        .or_else(|| crate::setup::saved_config_path().ok())
        .map(|path| crate::setup::load_saved_config_at(&path))
        .unwrap_or_default();

    let switched = config.model.as_deref() != Some(m.as_str());
    config.model = Some(m.clone());
    if let Some(parts) = variant_parts {
        config.model_parts = parts;
        let parts_key = crate::setup::effort_memory_key(&config.provider_id, &config.base_url, &m);
        saved.remember_parts(&parts_key, &config.model_parts);
    }
    let key = crate::setup::context::limits_key(config);
    match fast {
        Some(f) => {
            config.fast_mode = Some(f);
            saved.remember_fast(&key, f);
        }
        None if switched => config.fast_mode = saved.fast_for(&key),
        None => {}
    }
    crate::setup::context::apply_model_limits(config, &saved);

    match variant_tier.or_else(|| effort.map(str::to_string)) {
        Some(e) if std::env::var_os("GRAY_THINKING_EFFORT").is_none() => {
            config.thinking_effort = Some(e.clone());
            saved.remember_effort(&key, &e);
        }
        Some(_) => {}
        None => crate::setup::apply_connection_effort(config, &mut saved),
    }
    let clamped = super::clamp_thinking_to_model(config);
    if let Some(path) = saved_path {
        crate::setup::save_provider(config, &mut saved);
        saved.model = Some(m.clone());
        crate::setup::save_saved_config_at(path, &saved)
            .map_err(|e| format!("could not save the model choice: {e:#}"))?;
    }
    Ok(ModelApply { model: m, clamped })
}

type PrevPick = (
    Option<String>,
    Option<bool>,
    Option<bool>,
    Option<(String, String)>,
);

async fn finish_model_pick(
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    hide_thinking: &mut bool,
    (prev_effort, prev_show, prev_fast, clamped): PrevPick,
) {
    let clamped = super::clamp_thinking_to_model(config).or(clamped);
    let show_changed = config.show_reasoning != prev_show;
    let fast_changed = config.fast_mode != prev_fast;
    if clamped.is_some() || config.thinking_effort != prev_effort || show_changed {
        *hide_thinking = config.reasoning_hidden();
    }
    if let Some(shared) = tui {
        let mut t = shared.lock().expect("tui lock");
        if let Some(m) = &config.model {
            t.set_model(m.clone());
            t.set_model_label(crate::setup::composite_label_for(config));
            t.set_model_label_parts(crate::setup::composite_label_parts_for(config));

            let label = super::model_receipt_label(config).unwrap_or_else(|| m.clone());
            t.push_action("Model set to", Some(&label));
        }
        if (config.thinking_effort != prev_effort || fast_changed)
            && let Some(eff) = &config.thinking_effort
        {
            t.set_thinking_effort(crate::setup::effort_chip(eff, config));
        }
        if config.thinking_effort != prev_effort || show_changed {
            t.set_hide_thinking(*hide_thinking);
            if show_changed {
                t.refresh_transcript();
            }
        }
        if let Some((old, new)) = clamped {
            super::notice::push_notice(
                &mut t,
                "Thinking effort clamped",
                &format!("from {old} to {new} (not supported by this model)"),
                false,
            );
        }
        t.ensure_gap();
        let _ = t.draw();
    } else if let Some((old, new)) = clamped {
        say(
            None,
            &format!("Thinking effort clamped from {old} to {new} (not supported by this model)"),
        );
    }
    crate::setup::warm_unknown_context(config);
    switch_agent_model(agent, config, cwd, session_id, tui).await;
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn pick_for_chat(
    config: &mut Config,
    cwd: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    hide_thinking: &mut bool,
) -> Result<(), String> {
    let prev = (
        config.thinking_effort.clone(),
        config.show_reasoning,
        config.fast_mode,
    );
    let model = model
        .map(str::to_string)
        .or_else(|| config.model.clone())
        .ok_or("no model is configured")?;
    let mut picked = config.clone();
    let applied = apply_model_selection_at(&mut picked, &model, effort, None, None)?;
    *config = picked;
    if tui.is_none() {
        let effort = config.thinking_effort.as_deref().unwrap_or("default");
        say(
            None,
            &format!("✓ Model set to {}, effort {effort}", applied.model),
        );
    }
    finish_model_pick(
        config,
        cwd,
        agent,
        tui,
        session_id,
        hide_thinking,
        (prev.0, prev.1, prev.2, applied.clamped),
    )
    .await;
    Ok(())
}

pub(crate) async fn apply_turn_model_switch(
    slot: super::key_watcher::ModelSlot,
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    pending_command: &mut Option<ReplCommand>,
) {
    if slot.picked {
        let prev = (
            config.thinking_effort.clone(),
            config.show_reasoning,
            config.fast_mode,
            None,
        );
        *config = slot.config;
        let mut hide_thinking = config.reasoning_hidden();
        finish_model_pick(
            config,
            cwd,
            agent,
            tui,
            session_id,
            &mut hide_thinking,
            prev,
        )
        .await;
    } else if slot.removed {
        *config = slot.config;
        reload_agent(agent, config, cwd, session_id, tui).await;
    }
    if let Some(id) = slot.connect
        && pending_command.is_none()
    {
        *pending_command = Some(ReplCommand::ProviderLogin(id));
    }
}

async fn install_login_plugin(
    name: &str,
    tui: Option<&crate::composer::SharedTui>,
) -> Option<String> {
    super::say(tui, &format!("installing {name}…"));
    let home = match crate::plugin_cli::home() {
        Ok(home) => home,
        Err(e) => {
            super::say_err(tui, &format!("install failed: {e:#}"));
            return None;
        }
    };
    let lines = match crate::plugin_cli::install_spec_lines(&home, name, false).await {
        Ok(lines) => lines,
        Err(e) => {
            super::say_err(tui, &format!("install failed: {e:#}"));
            return None;
        }
    };
    let granted = crate::plugin_cli::grant_capability(
        &home,
        name,
        crate::providers::registry::PROVIDER_CAPABILITY,
    )
    .unwrap_or(false);
    for line in lines {
        if granted && line.contains("Grant later: gray plugin capabilities") {
            continue;
        }
        super::say(tui, &line);
    }
    if granted {
        super::say(tui, &format!("{name}: granted provider.credentials"));
    }
    let provider = crate::setup::gray_home()
        .ok()
        .map(|home| crate::providers::ProviderRegistry::load_cached(&home).installed())
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.plugin == name);
    match provider {
        Some(installed) => Some(installed.provider_id()),
        None => {
            super::say(
                tui,
                &format!("installed {name}, but no sign-in provider appeared — check /plugins"),
            );
            None
        }
    }
}

pub(crate) async fn handle_model_panes(
    config: &mut Config,
    cwd: &Path,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    hide_thinking: &mut bool,
    focus: Option<&str>,
) -> Option<String> {
    if tui.is_none() {
        match config.model.as_deref() {
            Some(m) => say(None, &format!("model {m} — /models provider/id to switch")),
            None => say(
                None,
                "no model configured — run /models to set up provider & key (or /models provider/id; /help)",
            ),
        }
        return None;
    }
    let prev_effort = config.thinking_effort.clone();
    let prev_show = config.show_reasoning;
    let prev_fast = config.fast_mode;
    let bg = tui.map(|shared| shared.lock().expect("tui lock").snapshot());
    let result = super::with_modal_sync(tui, || {
        crate::setup::run_model_panes(config, bg.as_ref(), focus)
    });
    match result {
        Ok(crate::setup::PanesOutcome::Picked) => {
            finish_model_pick(
                config,
                cwd,
                agent,
                tui,
                session_id,
                hide_thinking,
                (prev_effort, prev_show, prev_fast, None),
            )
            .await;
        }
        Ok(crate::setup::PanesOutcome::Removed(name)) => {
            reload_agent(agent, config, cwd, session_id, tui).await;
            super::say(tui, &format!("removed {name}"));
        }
        Ok(outcome) => {
            if let Some(shared) = tui {
                let mut t = shared.lock().expect("tui lock");
                t.ensure_gap();
                let _ = t.draw();
            }
            if let crate::setup::PanesOutcome::Connect(id) = outcome {
                return Some(id);
            }
            if let crate::setup::PanesOutcome::Install(name) = outcome {
                return install_login_plugin(&name, tui).await;
            }
        }
        Err(e) => {
            if let Some(shared) = tui {
                let mut t = shared.lock().expect("tui lock");
                super::notice::push_notice(&mut t, "Model error", &e.to_string(), true);
                t.ensure_gap();
            } else {
                say(None, &format!("model error: {e}"));
            }
        }
    }
    None
}

pub(crate) async fn handle_model(
    config: &mut Config,
    cwd: &Path,
    m: String,
    agent: &mut Option<Agent>,
    tui: Option<&crate::composer::SharedTui>,
    session_id: Option<&str>,
    hide_thinking: &mut bool,
) {
    let prev_effort = config.thinking_effort.clone();
    let (prev_show, prev_fast) = (config.show_reasoning, config.fast_mode);
    let applied = match apply_model_selection(config, &m, None, None) {
        Ok(a) => a,
        Err(msg) => {
            say(tui, &msg);
            return;
        }
    };
    if tui.is_none() {
        say(None, &format!("✓ Model set to {}", applied.model));
    }
    finish_model_pick(
        config,
        cwd,
        agent,
        tui,
        session_id,
        hide_thinking,
        (prev_effort, prev_show, prev_fast, applied.clamped),
    )
    .await;
}

use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use crate::config::Config;
use crate::setup::accounts;
use crate::setup::catalog::Fallback;
use gray_sessions::session_store::{JsonlSessionStore, default_root};

use super::{
    CURRENT_REQ, LAST_USAGE, Session, emit_result, emit_say, lock, mark_turn_interrupted,
    sync_session,
};

pub(crate) fn interrupt(v: &Value, id: &Value) {
    if let Some(steer) = v.get("steer") {
        let q = lock(&super::STEER_QUEUE);
        let queued = !steer.is_null()
            && q.iter()
                .any(|(text, images, req)| req == steer && super::plain_prompt(text, images));
        if !queued {
            drop(q);
            return emit_result(id, true, json!({"interrupted": false}));
        }
        let token = lock(&crate::repl::TURN_STATE).as_ref().cloned();
        let interrupted = if let Some(token) = token {
            if let Some((exec, ..)) = crate::host::background_source() {
                exec.background_foreground_commands();
            }
            mark_turn_interrupted();
            token.cancel();
            true
        } else {
            false
        };
        drop(q);
        return emit_result(id, true, json!({"interrupted": interrupted}));
    }
    let token = lock(&crate::repl::TURN_STATE).as_ref().cloned();
    match token {
        Some(token) => {
            mark_turn_interrupted();
            token.cancel();
            emit_result(id, true, json!({"interrupted": true}));
        }
        None => emit_result(id, true, json!({"interrupted": false})),
    }
}

pub(crate) fn approve(v: &Value, id: &Value) {
    let Some(ask_id) = v.get("ask_id").and_then(|a| a.as_u64()) else {
        emit_result(id, false, json!({"error": "approve needs ask_id"}));
        return;
    };
    let Some(answers) = v.get("answers").filter(|a| a.is_object()) else {
        emit_result(
            id,
            false,
            json!({"error": "approve needs answers: {<question_id>: [<label>, ...]}"}),
        );
        return;
    };
    let line = json!({"ask_id": ask_id, "answers": answers}).to_string();
    if crate::ask::deliver_json_answer(ask_id, &line) {
        emit_result(id, true, Value::Object(Default::default()));
    } else {
        emit_result(
            id,
            false,
            json!({"error": "answer not delivered: no open ask with that ask_id, or the answers do not match its questions"}),
        );
    }
}

const JOB_TAIL: u64 = 16 * 1024;

fn job_output(log: &std::path::Path) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(log)?;
    let from = file.metadata()?.len().saturating_sub(JOB_TAIL);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(JOB_TAIL).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let whole = match text.split_once('\n') {
        Some((_, rest)) if from > 0 => rest,
        _ => &text,
    };
    Ok(super::events::strip_ansi(whole))
}

pub(crate) fn jobs(id: &Value) {
    let (running, watches) = crate::host::background_source()
        .map(|(exec, ctx, _)| {
            let watches = crate::repl::jobs::watch_rows(ctx.session_id.as_deref());
            (exec.background_jobs(&ctx), watches)
        })
        .unwrap_or_default();
    let jobs: Vec<Value> = running
        .iter()
        .map(|job| {
            json!({
                "id": job.id,
                "command": gray_tools::shell::label::core_command(
                    gray_tools::shell::label::headline(&job.command),
                )
                .command,
                "elapsed_ms": job.elapsed.as_millis() as u64,
                "stopping": job.stopping,
                "log": job.log.display().to_string(),
                "output": job_output(&job.log).unwrap_or_default(),
            })
        })
        .chain(watches)
        .collect();
    emit_result(id, true, json!({"jobs": jobs}));
}

pub(crate) fn stop_job(v: &Value, id: &Value) {
    let job = v.get("job").and_then(|j| j.as_str()).unwrap_or_default();
    let Some((exec, ctx, hooks)) = crate::host::background_source() else {
        let error = "That job is no longer running.";
        return emit_result(id, false, json!({"error": error}));
    };
    if exec.cancel_background(&ctx, job) {
        return emit_result(id, true, json!({}));
    }
    let (id, job) = (id.clone(), job.to_string());
    tokio::spawn(async move {
        match crate::repl::jobs::end_watch(&hooks, &job, ctx.session_id.as_deref()).await {
            Ok(()) => emit_result(&id, true, json!({})),
            Err(e) => emit_result(&id, false, json!({"error": e.to_string()})),
        }
    });
}

fn answer_accounts(id: &Value, read: Result<Vec<Value>, String>) {
    match read {
        Ok(providers) => emit_result(id, true, json!({"providers": providers})),
        Err(e) => emit_result(id, false, json!({"error": e})),
    }
}

pub(crate) fn accounts(v: Value, id: Value) {
    std::thread::spawn(move || {
        let read = accounts::read(v["live"] == true, v["provider"].as_str());
        answer_accounts(&id, read);
    });
}

pub(crate) fn account(v: Value, id: Value) {
    std::thread::spawn(move || {
        let provider = v["provider"].as_str().unwrap_or_default();
        let action = v["action"].as_str().unwrap_or_default();
        let read = accounts::change(provider, action, v["value"].as_str());
        answer_accounts(&id, read);
    });
}

pub(crate) fn background(id: &Value) {
    let moved = crate::host::background_source()
        .is_some_and(|(exec, ..)| exec.background_foreground_commands());
    emit_result(id, true, json!({"moved": moved}));
}

fn swap_fallbacks(wanted: Option<&Value>) -> anyhow::Result<Vec<Fallback>> {
    let path = crate::setup::saved_config_path()?;
    let Some(wanted) = wanted else {
        return Ok(crate::setup::load_saved_config_at(&path).fallbacks);
    };
    let models: Vec<Fallback> = serde_json::from_value(wanted.clone())?;
    let _lock = crate::setup::lock_saved_config_at(&path)?;
    let mut saved = crate::setup::load_saved_config_at(&path);
    saved.fallbacks = models.clone();
    crate::setup::save_saved_config_at(&path, &saved)?;
    Ok(models)
}

pub(crate) fn fallbacks(v: &Value, id: &Value) {
    match swap_fallbacks(v.get("models")) {
        Ok(models) => emit_result(id, true, json!({"models": models})),
        Err(e) => emit_result(id, false, json!({"error": format!("{e:#}")})),
    }
}

pub(crate) fn spend(id: Value) {
    tokio::spawn(async move {
        match crate::spend::read().await {
            Ok(said) => emit_result(&id, true, said),
            Err(e) => emit_result(&id, false, json!({"error": e})),
        }
    });
}

pub(crate) fn chat_account(v: &Value, id: &Value) {
    let Some(provider) = v["provider"].as_str().filter(|p| !p.is_empty()) else {
        return emit_result(id, false, json!({"error": "chat_account needs provider"}));
    };
    let account = crate::auth::chat_account::choose(provider, v["account"].as_str());
    emit_result(id, true, json!({"account": account}));
}

pub(crate) fn status(sess: &mut Session, config: &Config, cwd: &std::path::Path, id: &Value) {
    let last = *lock(&LAST_USAGE);
    let (used, measured) = match &sess.agent {
        Some(agent) => match agent.measured_context_tokens() {
            Some(tokens) => (tokens, true),
            None => match sess.pending_context_used {
                Some(tokens) => (tokens, true),
                None => (agent.estimate_tokens(), false),
            },
        },
        None => match sess.pending_context_used {
            Some(tokens) => (tokens, true),
            None => (
                crate::compact::estimate_context_tokens(&sess.pending_history, None),
                false,
            ),
        },
    };
    let window = config
        .model
        .as_deref()
        .map(crate::setup::resolve_model_context_length);
    let t = &sess.totals;
    let cache_pct =
        (t.cache_input > 0).then_some(t.cache_read as f64 * 100.0 / t.cache_input as f64);
    emit_result(
        id,
        true,
        json!({
            "status": {
                "session_id": sess.sid(),
                "cwd": cwd.display().to_string(),
                "model": config.model,
                "model_label": crate::setup::composite_label_for(config)
                    .or_else(|| crate::setup::selected_model_label(config)),
                "composite": composite(config),
                "effort": config.thinking_effort,
                "fast": crate::setup::runs_fast(config),
                "fast_mode": config.fast_mode,
                "show_reasoning": config.show_reasoning,
                "provider_id": config.provider_id,
                "account": crate::auth::chat_account::current(),
                "base_url": config.base_url,
                "credential_source": config.credential_source,
                "bare": config.bare,
                "unconfigured": sess.unconfigured,
                "turn_in_flight": crate::repl::TURN_IN_FLIGHT.load(Ordering::Relaxed),
                "queued_inputs": lock(&super::STEER_QUEUE).len(),
                "context_window": window,
                "limits_key": crate::setup::context::limits_key(config),
                "compact_ceiling": crate::compact::effective_compact_ceiling(config),
                "context_used": used,
                "context_measured": measured,
                "last_turn_usage": last,
                "cache_ttl_ms": crate::cache::cache_ttl().as_millis() as u64,
                "cache_left_ms": super::cache_left().map(|left| left.as_millis() as u64),
                "statuses": crate::statusline::statuses(),
                "totals": {
                    "turns": t.turns,
                    "input_tokens": t.input,
                    "output_tokens": t.output,
                    "cache_read_tokens": t.cache_read,
                    "cache_write_tokens": t.cache_write,
                    "cost_usd": t.cost,
                    "saved_usd": t.saved,
                    "cache_hit_pct": cache_pct,
                },
            }
        }),
    );
}

pub(crate) fn list_commands(sess: &Session, cwd: &std::path::Path, id: &Value) {
    let arg_rows = |args: Vec<(String, String)>| -> Vec<Value> {
        args.into_iter()
            .map(|(arg, description)| json!({"arg": arg, "description": description}))
            .collect()
    };
    let mut out: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for d in crate::repl::commands::REGISTRY.iter() {
        seen.insert(d.name.to_string());
        let prefix = format!("{} ", d.name);
        let args: Vec<(String, String)> =
            crate::repl::commands::complete_command_args(d.name, "", cwd)
                .into_iter()
                .filter_map(|(full, desc)| {
                    full.strip_prefix(&prefix).map(|a| (a.to_string(), desc))
                })
                .collect();
        let mut row = json!({
            "name": d.name,
            "description": d.desc,
            "aliases": d.aliases,
            "scope": d.scope,
            "surface": d.surface,
            "source": "builtin",
        });
        if !args.is_empty() {
            row["args"] = Value::Array(arg_rows(args));
        }
        out.push(row);
    }
    let sign_ins = crate::repl::commands::provider_shortcuts();
    for (cmd, desc, args) in crate::plugin_cli::command_entries() {
        let name = cmd.trim_start_matches('/').to_string();
        if seen.insert(name.clone()) {
            let mut row = json!({
                "name": name,
                "description": desc,
                "source": "plugin",
            });
            if !args.is_empty() {
                row["args"] = Value::Array(arg_rows(args));
            }
            if sign_ins
                .iter()
                .any(|(short, _, _)| row["name"] == short.as_str())
            {
                row["sign_in"] = Value::Bool(true);
            }
            out.push(row);
        }
    }
    for h in sess
        .agent
        .as_ref()
        .map(|a| a.hooks().to_vec())
        .unwrap_or_default()
    {
        for c in h.commands() {
            let name = c.name.trim_start_matches('/').to_string();
            if seen.insert(name.clone()) {
                out.push(json!({
                    "name": name,
                    "description": "",
                    "turn_local_verbs": c.turn_local_verbs,
                    "source": "plugin",
                }));
            }
        }
    }
    emit_result(id, true, json!({"commands": out}));
}

pub(crate) async fn list_models(config: &Config, v: &Value, id: &Value) {
    let live = v.get("live").and_then(|a| a.as_bool()).unwrap_or(false);
    let mode = if live {
        crate::setup::DumpModels::Live
    } else {
        crate::setup::DumpModels::Cached
    };
    let config = config.clone();
    let provider = v["provider"].as_str().map(str::to_owned);
    match tokio::task::spawn_blocking(move || crate::setup::model_catalog(&config, mode, provider))
        .await
    {
        Ok(catalog) => emit_result(id, true, json!({"catalog": catalog})),
        Err(e) => emit_result(id, false, json!({"error": format!("{e:#}")})),
    }
}

pub(crate) fn connected(id: &Value, said: Result<Value, String>) {
    match said {
        Ok(answer) => emit_result(id, true, answer),
        Err(e) => emit_result(id, false, json!({"error": e})),
    }
}

fn remember_parts(config: &Config) {
    let Some(path) = crate::repl::handlers::default_choice_path() else {
        return;
    };
    let _lock = crate::setup::lock_saved_config_at(&path)
        .inspect_err(|e| log::warn!("cannot lock {} ({e:#})", path.display()))
        .ok();
    let mut saved = crate::setup::load_saved_config_at(&path);
    let key = crate::setup::effort_memory_key(
        &config.provider_id,
        &config.base_url,
        config.model.as_deref().unwrap_or_default(),
    );
    saved.remember_parts(&key, &config.model_parts);
    if let Err(e) = crate::setup::save_saved_config_at(&path, &saved) {
        log::warn!("cannot save {} ({e:#})", path.display());
    }
}

pub(crate) fn composite(config: &Config) -> Value {
    use crate::setup::variants;
    let scope = variants::models_scope(config);
    let Some(model) = config.model.as_deref() else {
        return Value::Null;
    };
    let parts = crate::setup::selection_parts(
        &variants::row_shape(&scope, model)
            .filter(|s| s.is_composite())
            .unwrap_or_default(),
        &config.model_parts,
    );
    composite_for(
        &scope,
        model,
        &parts,
        config.fast_mode == Some(true),
        crate::setup::offers_fast(config),
    )
}

pub(crate) fn composite_for(
    scope: &str,
    model: &str,
    parts: &crate::setup::variants::Parts,
    fast: bool,
    fast_offered: bool,
) -> Value {
    use crate::setup::variants;
    let Some(shape) = variants::row_shape(scope, model).filter(|s| s.is_composite()) else {
        return Value::Null;
    };
    let parts = if shape.serves(parts) {
        parts.clone()
    } else {
        shape.settle_parts(Some(parts))
    };
    let parts = &parts;
    let slots: Vec<Value> = shape
        .slots
        .iter()
        .enumerate()
        .map(|(at, slot)| {
            let options: Vec<Value> = if shape.is_unconstrained() {
                slot.options
                    .iter()
                    .map(|o| json!({"id": o.id, "name": o.name}))
                    .collect()
            } else {
                let served: std::collections::BTreeSet<&str> = shape
                    .variants
                    .iter()
                    .filter(|v| {
                        let mut earlier = shape.slots[..at].iter();
                        earlier.all(|s| v.parts.get(&s.key) == parts.get(&s.key))
                    })
                    .filter_map(|v| v.parts.get(&slot.key).map(String::as_str))
                    .collect();
                slot.options
                    .iter()
                    .filter(|o| served.contains(o.id.as_str()))
                    .map(|o| json!({"id": o.id, "name": o.name}))
                    .collect()
            };
            json!({
                "key": slot.key,
                "label": slot.label,
                "value": parts.get(&slot.key),
                "options": options,
            })
        })
        .collect();
    json!({
        "slots": slots,
        "efforts": crate::setup::row_levels(scope, model, fast, parts),
        "fast": fast_offered,
    })
}

pub(crate) async fn apply_model_request(
    config: &mut Config,
    cwd: &std::path::Path,
    sid: Option<&str>,
    v: &Value,
    id: &Value,
) -> Option<gray_core::agent::Agent> {
    let provider = v.get("provider").and_then(|p| p.as_str());
    let model = v.get("model").and_then(|m| m.as_str());
    let effort = v.get("effort").and_then(|e| e.as_str());
    let fast = v.get("fast").and_then(|f| f.as_bool());
    let picks: std::collections::BTreeMap<String, String> = match v.get("parts") {
        None | Some(Value::Null) => Default::default(),
        Some(parts) => match serde_json::from_value(parts.clone()) {
            Ok(picks) => picks,
            Err(_) => {
                let error = "parts needs {<slot>: <option>}";
                emit_result(id, false, json!({"error": error}));
                return None;
            }
        },
    };
    let current = config.model.clone();
    let tuned = effort.is_some() || fast.is_some() || !picks.is_empty();
    if provider.is_none() && (model.is_none() && !tuned || config.model.is_none()) {
        emit_result(
            id,
            false,
            json!({"error": "set_model needs provider, model, parts, effort or fast"}),
        );
        return None;
    }
    if let Some(p) = provider
        && let Err(e) = crate::setup::select_cli_provider(config, p, model, false)
    {
        emit_result(id, false, json!({"error": format!("{e:#}")}));
        return None;
    }
    let target = model
        .map(str::to_string)
        .or_else(|| config.model.clone().filter(|_| tuned));
    let effort = effort
        .map(str::to_string)
        .or_else(|| config.thinking_effort.clone().filter(|_| model.is_none()));
    if let Some(m) = target {
        let parts = match crate::cmd::settled_parts(config, current.as_deref(), &m, &picks) {
            Ok(parts) => parts,
            Err(error) => {
                emit_result(id, false, json!({"error": error}));
                return None;
            }
        };
        let old = std::mem::replace(&mut config.model_parts, parts);
        match crate::repl::handlers::apply_model_selection(config, &m, effort.as_deref(), fast) {
            Ok(applied) => {
                remember_parts(config);
                emit_say("info", &format!("✓ Model set to {}", applied.model));
                if let Some((old, new)) = &applied.clamped {
                    emit_say(
                        "warn",
                        &format!(
                            "Effort changed from {} to {}, because this model does not offer {}.",
                            crate::setup::variants::effort_word(old),
                            crate::setup::variants::effort_word(new),
                            crate::setup::variants::effort_word(old)
                        ),
                    );
                }
            }
            Err(msg) => {
                config.model_parts = old;
                emit_result(id, false, json!({"error": msg}));
                return None;
            }
        }
    }
    if fast == Some(true) && !crate::setup::offers_fast(config) {
        let name = config.model.as_deref().unwrap_or("this model");
        emit_say("warn", &format!("{name} has no fast mode"));
    }
    crate::setup::set_active_model_provider(config);
    crate::config::export_provider_env(config);
    let fresh = match crate::build_model_agent(config, cwd, sid).await {
        Ok(fresh) => fresh,
        Err(e) => {
            crate::repl::say(None, &format!("{e:#}"));
            emit_result(id, false, json!({"error": format!("{e:#}")}));
            return None;
        }
    };
    if let Some(sid) = sid {
        crate::repl::session::remember_choice(&fresh, config, sid);
    }
    crate::setup::warm_unknown_context(config);
    emit_result(
        id,
        true,
        json!({
            "model": config.model,
            "effort": config.thinking_effort,
            "fast": crate::setup::runs_fast(config),
            "provider_id": config.provider_id,
            "composite": composite(config),
            "base_url": config.base_url,
            "credential_source": config.credential_source,
            "limits_key": crate::setup::context::limits_key(config),
            "context_window": config
                .model
                .as_deref()
                .map(crate::setup::resolve_model_context_length),
        }),
    );
    Some(fresh)
}

pub(crate) async fn set_model(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    v: &Value,
    id: &Value,
) {
    let sid = sess.sid();
    let Some(fresh) = apply_model_request(config, cwd, sid.as_deref(), v, id).await else {
        return;
    };
    match sess.agent.take() {
        Some(old) => {
            let measured = old.measured_context_tokens();
            let messages = old.messages().to_vec();
            let mut fresh = fresh.with_tool_surface_of(old).with_messages(messages);
            if let Some(tokens) = measured {
                fresh.seed_context_usage(tokens, fresh.messages().len());
            }
            if let Some(sid) = sid.as_deref() {
                crate::repl::session::remember_choice(&fresh, config, sid);
            }
            sess.agent = Some(fresh);
        }
        None => {
            crate::repl::handlers::reload_agent(&mut sess.agent, config, cwd, sid.as_deref(), None)
                .await;
        }
    }
    if let Some(agent) = sess.agent.as_mut()
        && agent.messages().is_empty()
        && !sess.pending_history.is_empty()
    {
        agent.set_messages(crate::repl::take_pending_history(&mut sess.pending_history));
    }
    sess.unconfigured = config.model.is_none();
}

pub(crate) async fn list_sessions(v: &Value, id: &Value) -> anyhow::Result<()> {
    let all = v.get("all").and_then(|a| a.as_bool()).unwrap_or(false);
    let Some(root) = default_root() else {
        emit_result(id, false, json!({"error": "session store unavailable"}));
        return Ok(());
    };
    let store = JsonlSessionStore::new(root);
    let summaries = match v.get("limit").and_then(Value::as_u64) {
        Some(limit) => {
            let cwd = if all {
                None
            } else {
                Some(std::env::current_dir()?)
            };
            store
                .latest_chats(cwd, limit as usize, |s| {
                    !crate::resume::is_empty_session(s) && !crate::resume::is_auxiliary_session(s)
                })
                .await
        }
        None => crate::resume::recent_summaries(&store, all).await,
    };
    emit_result(id, true, json!({"sessions": summaries}));
    Ok(())
}

pub(crate) async fn relocate(v: &Value, id: &Value) {
    let dir = std::path::Path::new(v["cwd"].as_str().unwrap_or_default());
    let session = v["session"].as_str().unwrap_or_default();
    if session.is_empty() || !dir.is_absolute() || !dir.is_dir() {
        let error = "relocate needs session and an existing absolute cwd";
        return emit_result(id, false, json!({"error": error}));
    }
    let Some(root) = default_root() else {
        return emit_result(id, false, json!({"error": "session store unavailable"}));
    };
    let store = JsonlSessionStore::new(root);
    match store
        .relocate(&gray_sessions::session_store::SessionId::new(session), dir)
        .await
    {
        Ok(()) => emit_result(id, true, json!({"session": session, "cwd": dir})),
        Err(e) => emit_result(id, false, json!({"error": e.to_string()})),
    }
}

pub(crate) async fn history(
    sess: &Session,
    config: &Config,
    v: &Value,
    id: &Value,
) -> anyhow::Result<()> {
    let target = v
        .get("session")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| sess.sid());
    let Some(target) = target else {
        anyhow::bail!("history needs session");
    };
    let root = default_root().ok_or_else(|| anyhow::anyhow!("session store unavailable"))?;
    let sid = gray_sessions::session_store::SessionId::new(&target);
    let interrupts = gray_sessions::session_store::read_interrupts(&root, &sid);
    let frozen = std::fs::read(root.join(format!("{target}.system.json")))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    let kept = |key: &str| {
        let value = frozen[key].as_str().filter(|value| !value.is_empty());
        value.map(str::to_string)
    };
    let current = kept("model");
    let chosen = kept("effort").filter(|_| current.is_some());
    let served = frozen["provider_id"]
        .as_str()
        .filter(|_| current.is_some())
        .map(str::to_string);
    let (first, entries) = JsonlSessionStore::new(root.clone())
        .read_transcript_with_model(&sid)
        .await?;
    let model = current.or(first);
    let account = crate::auth::chat_account::saved(&root, &target);
    let items = super::history::items(&entries, &interrupts);
    let mut payload = super::history::saved_limits(config, &entries);
    let (used, measured) = super::history::context_used(&entries);
    payload["context_used"] = json!(used);
    payload["context_measured"] = json!(measured);
    payload["session"] = json!(target);
    payload["account"] = account;
    payload["items"] = json!(items);
    if let Some(model) = model {
        let plain = model
            .rsplit_once('-')
            .filter(|(_, tier)| crate::setup::VARIANT_EFFORT_WORDS.contains(tier))
            .map_or(model.as_str(), |(base, _)| base);
        let ours = config.model.as_deref();
        let (provider_id, effort) = if ours == Some(model.as_str()) || ours == Some(plain) {
            (
                (!config.provider_id.is_empty()).then(|| config.provider_id.clone()),
                config.thinking_effort.clone(),
            )
        } else {
            let exact = format!("|{model}");
            let base = format!("|{plain}");
            let saved = crate::setup::catalog::saved_config_locked();
            let mut found: Option<(Option<String>, String)> = None;
            for (k, effort) in &saved.effort_memory {
                if let Some(scope) = k.strip_suffix(&exact).or_else(|| k.strip_suffix(&base)) {
                    let provider = scope.strip_prefix("plugin:").map(str::to_string);
                    let better = found.is_none()
                        || (provider.is_some() && found.as_ref().is_some_and(|(p, _)| p.is_none()));
                    if better {
                        found = Some((provider, effort.clone()));
                    }
                }
            }
            match found {
                Some((provider, effort)) => (provider, Some(effort)),
                None => (None, None),
            }
        };
        payload["model"] = json!(model);
        let provider_id = served.or(provider_id);
        let base = frozen["base_url"].as_str().unwrap_or(&config.base_url);
        let key = crate::setup::effort_memory_key(
            provider_id.as_deref().unwrap_or_default(),
            base,
            plain,
        );
        payload["context_window"] = json!(super::history::window_of(&key, plain));
        payload["limits_key"] = json!(key);
        if let Some(provider_id) = provider_id {
            payload["provider_id"] = json!(provider_id);
        }
        if let Some(effort) = chosen.or(effort) {
            payload["effort"] = json!(effort);
        }
        if let Some(fast) = frozen["fast"].as_bool() {
            payload["fast"] = json!(fast);
        }
    }
    if let Some(model) = payload["model"].as_str().map(str::to_string) {
        let provider = payload["provider_id"].as_str().unwrap_or_default();
        let scope = match provider.is_empty() {
            false => crate::setup::catalog::plugin_models_key(provider),
            true => frozen["base_url"]
                .as_str()
                .unwrap_or(&config.base_url)
                .to_string(),
        };
        let parts: crate::setup::variants::Parts = frozen["parts"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect();
        let fast = frozen["fast"].as_bool().unwrap_or(false);
        let fast_offered = crate::setup::variants::row_shape(&scope, &model)
            .map(|shape| shape.variants.iter().any(|v| v.fast && v.parts == parts))
            .unwrap_or(false);
        let composite = composite_for(&scope, &model, &parts, fast, fast_offered);
        if !composite.is_null() {
            payload["composite"] = composite;
        }
    }
    emit_result(id, true, payload);
    Ok(())
}

pub(crate) async fn resume(
    sess: &mut Session,
    config: &mut Config,
    cwd: &std::path::Path,
    tui: &crate::repl::TuiOpt,
    v: &Value,
    id: &Value,
) {
    let target = v
        .get("session")
        .or_else(|| v.get("session_id"))
        .or_else(|| v.get("target"))
        .and_then(|x| x.as_str())
        .map(str::to_string);
    let last = v.get("last").and_then(|a| a.as_bool()).unwrap_or(false);
    let all = v.get("all").and_then(|a| a.as_bool()).unwrap_or(false);
    if target.is_none() && !last {
        emit_result(
            id,
            false,
            json!({"error": "resume needs session (or last:true)"}),
        );
        return;
    }
    let expected = if let (Some(t), Some(root)) = (target.as_deref(), default_root()) {
        let store = JsonlSessionStore::new(root);
        crate::resume::resolve_prefix(&store, t, all)
            .await
            .map(|s| s.as_str().to_string())
            .or_else(|| Some(t.to_string()))
    } else {
        None
    };
    let before = config.clone();
    if let (Some(sid), Some(root)) = (expected.as_deref(), default_root())
        && let Err(e) = crate::repl::session::adopt_choice(config, &root, sid)
    {
        emit_say(
            "warn",
            &format!("This chat's own model is not available, so it uses your default: {e}"),
        );
    }
    *lock(&CURRENT_REQ) = Some(id.clone());
    let r = crate::repl::dispatch::dispatch_command(
        crate::repl::ReplCommand::Resume(crate::repl::ResumeArgs {
            target: target.clone(),
            last,
            all,
            window: None,
        }),
        &mut sess.agent,
        config,
        cwd,
        tui,
        &mut sess.state,
        &mut sess.totals,
        &mut sess.pending_command,
        &mut sess.pending_history,
        &mut sess.unconfigured,
        &mut sess.hide_thinking,
    )
    .await;
    *lock(&CURRENT_REQ) = None;
    sync_session(sess);
    match r {
        Err(e) => emit_result(id, false, json!({"error": format!("{e:#}")})),
        Ok(_) => {
            let ok = expected
                .as_deref()
                .map(|e| sess.sid().as_deref() == Some(e))
                .unwrap_or_else(|| sess.state.is_some());
            if !ok {
                *config = before;
                crate::setup::set_active_model_provider(config);
                crate::config::export_provider_env(config);
            }
            emit_result(
                id,
                ok,
                json!({"session_id": sess.sid(), "model": config.model}),
            );
        }
    }
}

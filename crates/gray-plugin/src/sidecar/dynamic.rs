use super::*;

pub(crate) fn command_outcome(v: &Value, plugin_argv: &[String]) -> Option<CommandOutcome> {
    let field = |k: &str| v.get(k).and_then(|t| t.as_str()).filter(|t| !t.is_empty());
    if v.get("theme_picker").and_then(Value::as_bool) == Some(true) {
        return Some(CommandOutcome::HostPicker {
            kind: "theme".into(),
            arg: String::new(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(key) = field("composer_action") {
        return Some(CommandOutcome::HostPicker {
            kind: "action".into(),
            arg: key.to_string(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(args) = v.get("terminal").and_then(Value::as_array)
        && !plugin_argv.is_empty()
    {
        let args = args.iter().filter_map(|a| a.as_str().map(str::to_string));
        return Some(CommandOutcome::Terminal {
            argv: plugin_argv.iter().cloned().chain(args).collect(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(row) = field("model_picker") {
        return Some(CommandOutcome::HostPicker {
            kind: "model".into(),
            arg: row.to_string(),
            text: None,
        });
    }
    if let Some(cmd) = field("slash").filter(|c| c.starts_with('/')) {
        return Some(CommandOutcome::HostPicker {
            kind: "slash".into(),
            arg: cmd.to_string(),
            text: field("text").map(str::to_string),
        });
    }
    if let Some(p) = field("prompt") {
        return Some(CommandOutcome::Prompt(p.to_string()));
    }
    if let Some(spec) = v
        .get("card")
        .and_then(|c| serde_json::from_value::<gray_core::agent::CardSpec>(c.clone()).ok())
    {
        return Some(CommandOutcome::Card {
            spec,
            text: field("text").unwrap_or_default().to_string(),
        });
    }
    if let Some(spec) = v.get("panel") {
        return Some(match serde_json::from_value::<PanelSpec>(spec.clone()) {
            Ok(spec) => CommandOutcome::Panel(spec),
            Err(e) => match field("text") {
                Some(t) => CommandOutcome::Say(t.to_string()),
                None => CommandOutcome::Say(format!("invalid panel result: {e}")),
            },
        });
    }
    if let Some(spec) = v.get("picker") {
        return Some(match serde_json::from_value::<PickerSpec>(spec.clone()) {
            Ok(spec) => CommandOutcome::Picker(spec),
            Err(e) => match field("text") {
                Some(t) => CommandOutcome::Say(t.to_string()),
                None => CommandOutcome::Say(format!("invalid picker result: {e}")),
            },
        });
    }
    field("text").map(|t| CommandOutcome::Say(t.to_string()))
}

type DynRefresher = Arc<
    dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> + Send + Sync,
>;

pub(super) fn dynamic_refreshers() -> std::sync::MutexGuard<'static, Vec<DynRefresher>> {
    static REFRESHERS: std::sync::OnceLock<std::sync::Mutex<Vec<DynRefresher>>> =
        std::sync::OnceLock::new();
    REFRESHERS
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub async fn refresh_dynamic_tools() {
    static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _gate = GATE.lock().await;
    let fns: Vec<DynRefresher> = dynamic_refreshers().clone();
    let mut set = tokio::task::JoinSet::new();
    for (i, f) in fns.iter().enumerate() {
        let f = f.clone();
        set.spawn(async move {
            let alive = tokio::time::timeout(std::time::Duration::from_secs(3), f())
                .await
                .unwrap_or(true);
            (i, alive)
        });
    }
    let mut alive = vec![true; fns.len()];
    while let Some(res) = set.join_next().await {
        if let Ok((i, a)) = res {
            alive[i] = a;
        }
    }
    let n = fns.len();
    let mut idx = 0;
    dynamic_refreshers().retain(|_| {
        let keep = idx >= n || alive[idx];
        idx += 1;
        keep
    });
}

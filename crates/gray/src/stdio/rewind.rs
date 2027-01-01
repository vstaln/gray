use serde_json::{Value, json};

use super::{Session, emit_result, history};
use gray_sessions::snapshot;

pub(crate) async fn rewind(sess: &mut Session, v: &Value, id: &Value) -> anyhow::Result<()> {
    let Some(text) = v.get("text").and_then(Value::as_str) else {
        anyhow::bail!("rewind needs text");
    };
    let skip = v.get("skip").and_then(Value::as_u64).unwrap_or(0) as usize;
    let chosen: Option<Vec<String>> = match v.get("files") {
        None | Some(Value::Null) => None,
        Some(files) => Some(
            serde_json::from_value(files.clone())
                .map_err(|_| anyhow::anyhow!("rewind needs files as a list of paths"))?,
        ),
    };
    let messages = match &sess.agent {
        Some(agent) => agent.messages().to_vec(),
        None => sess.pending_history.to_vec(),
    };
    let cut = messages
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| snapshot::is_prompt(m))
        .filter(|(_, m)| history::user_text(m).as_deref() == Some(text.trim()))
        .nth(skip)
        .map(|(at, _)| at);
    let Some(cut) = cut else {
        anyhow::bail!("no such message in the current context; nothing was changed");
    };
    let sid = sess.sid();
    let touched = snapshot::touched(sid.as_deref(), cut, &messages).await?;
    let ask = v.get("ask").and_then(Value::as_bool) == Some(true);
    let chosen = match chosen {
        None if ask || !touched.is_empty() => {
            let files: Vec<Value> = touched
                .iter()
                .map(|f| json!({"path": f.path, "edited": f.edited}))
                .collect();
            emit_result(id, true, json!({"rewound": false, "files": files}));
            return Ok(());
        }
        chosen => chosen.unwrap_or_default(),
    };
    if let Some(unknown) = chosen
        .iter()
        .find(|path| touched.iter().all(|f| f.path != **path))
    {
        anyhow::bail!("{unknown} was not changed since that message; nothing was changed");
    }
    let undone = crate::repl::handlers::rewind_to(
        cut,
        &messages,
        Some(&chosen),
        "",
        &mut sess.agent,
        &sess.state,
        &mut sess.pending_history,
    )
    .await?;
    emit_result(
        id,
        true,
        json!({
            "rewound": true,
            "text": text.trim(),
            "restored": if undone.error.is_none() { undone.files } else { Vec::new() },
            "restore_error": undone.error,
        }),
    );
    Ok(())
}

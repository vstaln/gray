use std::collections::BTreeMap;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

pub struct Session {
    pub id: String,
    pub cwd: PathBuf,
}

pub fn serve(
    manifest: &Value,
    call: impl Fn(&str, &Value, &Session) -> Result<String, String> + Send + Sync + 'static,
) {
    let call = Arc::new(call);
    let mut open = BTreeMap::new();
    for (n, line) in std::io::stdin().lines().enumerate() {
        let Ok(line) = line else { break };
        let Ok(ask) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = ask["method"].as_str().unwrap_or("");
        if method == "plugin/shutdown" {
            return;
        }
        let Some(id) = ask.get("id").filter(|id| !id.is_null()).cloned() else {
            continue;
        };
        match method {
            "plugin/manifest" => say(json!({"id": id, "result": manifest})),
            "tool/call" => {
                let (call, params) = (call.clone(), ask["params"].clone());
                open.retain(|_, work: &mut std::thread::JoinHandle<()>| !work.is_finished());
                let work = std::thread::spawn(move || {
                    let session = Session {
                        id: params["session"]["id"].as_str().unwrap_or("").into(),
                        cwd: params["session"]["cwd"].as_str().unwrap_or("").into(),
                    };
                    let name = params["name"].as_str().unwrap_or("");
                    let said =
                        catch_unwind(AssertUnwindSafe(|| call(name, &params["args"], &session)));
                    let result = match said
                        .unwrap_or_else(|_| Err("this went wrong in the plugin".into()))
                    {
                        Ok(text) => json!({"content": text}),
                        Err(text) => json!({"content": text, "is_error": true}),
                    };
                    say(json!({"id": id, "result": result}));
                });
                open.insert(n, work);
            }
            _ => say(json!({"id": id, "error": {"code": -32601, "message": "unknown method"}})),
        }
    }
    for work in open.into_values() {
        let _ = work.join();
    }
}

fn say(said: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{said}").and_then(|_| out.flush());
}

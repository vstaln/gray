use super::*;

pub(super) fn build_tools(
    transport: &Arc<Transport>,
    tools: &Value,
    asks: bool,
) -> Vec<Arc<dyn Tool>> {
    crate::parse_tools(tools)
        .into_iter()
        .map(|(def, raw)| {
            let timeout_secs = raw
                .get("timeout_secs")
                .and_then(|v| v.as_u64())
                .map(|n| n.min(21600));
            Arc::new(SidecarTool::new(def, transport.clone(), asks, timeout_secs)) as Arc<dyn Tool>
        })
        .collect()
}

pub(super) struct LazyTool {
    pub(super) def: ToolDef,
    pub(super) owner: std::sync::Weak<SidecarPlugin>,
}

#[async_trait]
impl Tool for LazyTool {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn def(&self) -> ToolDef {
        self.def.clone()
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let Some(owner) = self.owner.upgrade() else {
            return ToolOutput::error(format!("plugin tool {} unloaded", self.def.name));
        };
        let name = self.def.name.clone();
        if let Err(e) = owner.live().await {
            return ToolOutput::error(format!(
                "plugin {} failed to start for {name}: {e}",
                owner.manifest.name
            ));
        }
        let tool = owner
            .tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|t| t.def().name == name)
            .cloned();
        let Some(tool) = tool else {
            return ToolOutput::error(format!("plugin tool {name} not found after spawn"));
        };
        tool.execute(ctx, args).await
    }
}

struct SidecarTool {
    pub(super) def: ToolDef,
    pub(super) transport: Arc<Transport>,

    pub(super) asks: bool,
    timeout_secs: Option<u64>,
}

impl SidecarTool {
    pub(super) fn new(
        def: ToolDef,
        transport: Arc<Transport>,
        asks: bool,
        timeout_secs: Option<u64>,
    ) -> Self {
        Self {
            def,
            transport,
            asks,
            timeout_secs,
        }
    }
}

#[async_trait]
impl Tool for SidecarTool {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn def(&self) -> ToolDef {
        self.def.clone()
    }
    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let name = self.def.name.clone();
        let cwd = ctx.cwd.to_string_lossy().into_owned();
        let sid = ctx.session_id.as_deref().unwrap_or("");
        log::debug!(target: "gray_plugin", "plugin tool call: {name} (plugin-provided, session {sid})");
        let params = json!({"name": name, "args": args, "session": session_json(sid, &cwd)});
        let ttl = self
            .timeout_secs
            .map(Duration::from_secs)
            .unwrap_or_else(|| if self.asks { ASK_TOOL_TTL } else { HOST_TTL });
        let transport = self.transport.clone();
        let cancel = ctx.cancel.clone();
        let call =
            tokio::spawn(async move { transport.request("tool/call", Some(params), ttl).await });
        let outcome = tokio::select! {
            r = call => r.unwrap_or_else(|e| Err(anyhow::anyhow!("sidecar task join failed: {e}"))),
            _ = cancel.cancelled() => {
                let name = self.def.name.clone();
                let cwd = ctx.cwd.to_string_lossy().into_owned();
                let sid = ctx.session_id.as_deref().unwrap_or("").to_string();
                let t = self.transport.clone();
                tokio::spawn(async move {
                    t.send_notification(
                        "tool/cancel",
                        json!({"name": name, "session": session_json(&sid, &cwd)}),
                    )
                    .await;
                });
                return ToolOutput::error("cancelled by user");
            }
        };
        match outcome {
            Ok(v) => {
                let is_error = v.get("is_error").and_then(|b| b.as_bool()).unwrap_or(false);
                let content = v.get("content").and_then(|c| c.as_str());
                let usage = v
                    .get("usage")
                    .and_then(|u| serde_json::from_value::<gray_core::event::Usage>(u.clone()).ok())
                    .map(Box::new);
                match (is_error, content) {
                    (true, c) => {
                        let mut out = gray_core::tool_out::fail(c.unwrap_or_default().to_string());
                        out.usage = usage;
                        out
                    }
                    (false, Some(c)) => {
                        let mut out = gray_core::tool_out::finish(c.to_string());
                        attach_media(&name, &mut out, &v);
                        out.usage = usage;
                        out
                    }

                    (false, None) => ToolOutput::error(format!(
                        "plugin protocol error: {name} reply missing content"
                    )),
                }
            }
            Err(e) => {
                log::warn!(target: "gray_plugin", "sidecar {name} tool call failed, skipping: {e}");
                let msg = e.to_string();
                let kind = if msg.contains("timed out") || msg.contains("elapsed") {
                    "timeout"
                } else if msg.contains("closed stdout") || msg.contains("respawn failed") {
                    "crashed"
                } else {
                    "protocol error"
                };
                ToolOutput::error(format!("plugin {kind}: {name}"))
            }
        }
    }
}

fn attach_media(name: &str, out: &mut ToolOutput, reply: &Value) {
    let entries = |key: &str| {
        reply
            .get(key)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    let field = |e: &Value, k: &str| e.get(k).and_then(|s| s.as_str()).map(str::to_string);
    for e in entries("images") {
        match (field(&e, "mime"), field(&e, "data_base64")) {
            (Some(media_type), Some(data)) => out
                .images
                .push(gray_core::agent::AttachedImage { media_type, data }),
            _ => log::warn!(target: "gray_plugin", "{name}: dropped malformed image entry"),
        }
    }
    for e in entries("media") {
        match (field(&e, "mime"), field(&e, "data_base64")) {
            (Some(media_type), Some(data)) => {
                let fallback = field(&e, "fallback")
                    .filter(|f| !f.is_empty())
                    .map(|f| vec![gray_core::message::ContentBlock::Text { text: f }])
                    .unwrap_or_default();
                out.media.push(gray_core::agent::AttachedMedia {
                    media_type,
                    data,
                    fallback,
                })
            }
            _ => log::warn!(target: "gray_plugin", "{name}: dropped malformed media entry"),
        }
    }
}

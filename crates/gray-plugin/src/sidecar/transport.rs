use super::*;

const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

const UPGRADE_GRACE: Duration = Duration::from_secs(2);

const DRAIN_POLL: Duration = Duration::from_millis(200);

enum FrameWrite {
    Ok,
    Failed(String),
    TimedOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestSensitivity {
    Normal,
    Sensitive,
}

#[cfg(windows)]
async fn try_write_frame(stdin: &std::sync::Arc<Mutex<ChildStdin>>, frame: &str) -> FrameWrite {
    let stdin = Arc::clone(stdin);
    let frame = frame.to_owned();
    let mut guard = stdin.lock_owned().await;
    let write = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("sidecar write runtime builds");
        runtime.block_on(async move { guard.write_all(frame.as_bytes()).await })
    });
    match timeout(WRITE_TIMEOUT, write).await {
        Ok(Ok(Ok(()))) => FrameWrite::Ok,
        Ok(Ok(Err(e))) => FrameWrite::Failed(format!("{e}")),
        Ok(Err(e)) => FrameWrite::Failed(format!("sidecar stdin writer failed: {e}")),
        Err(_) => FrameWrite::TimedOut,
    }
}

#[cfg(not(windows))]
async fn try_write_frame(stdin: &std::sync::Arc<Mutex<ChildStdin>>, frame: &str) -> FrameWrite {
    let mut guard = stdin.lock().await;
    match timeout(WRITE_TIMEOUT, guard.write_all(frame.as_bytes())).await {
        Ok(Ok(())) => FrameWrite::Ok,
        Ok(Err(e)) => FrameWrite::Failed(format!("{e}")),
        Err(_) => FrameWrite::TimedOut,
    }
}

pub(super) struct Pending {
    epoch: u64,
    pub(super) map: HashMap<u64, oneshot::Sender<Value>>,
}

pub(super) struct Transport {
    pub(super) child: Mutex<Child>,
    pub(super) stdin: Arc<Mutex<ChildStdin>>,
    pub(super) pending: Arc<Mutex<Pending>>,
    next_id: AtomicU64,
    pub(super) argv: Vec<String>,

    pub(super) host_handler: Arc<Mutex<Option<HostHandler>>>,

    pub(super) notify: Arc<std::sync::Mutex<Option<NotifyHandler>>>,

    host_slots: Arc<tokio::sync::Semaphore>,

    pub(super) grants: Arc<std::sync::Mutex<BTreeSet<String>>>,

    pub(super) respawn: std::sync::Mutex<RespawnState>,

    spawned_mtime: std::sync::Mutex<Option<std::time::SystemTime>>,

    pub(super) on_respawn: Arc<std::sync::Mutex<Option<RespawnHandler>>>,

    managed: Arc<AtomicBool>,
    retired: Arc<AtomicBool>,
}

pub(super) const MAX_FRAME: usize = 256 * 1024;

const MAX_READ_FRAME: usize = 8 * 1024 * 1024;

const MAX_HOST_TASKS: usize = 4;

const MAX_PENDING: usize = 64;

#[allow(clippy::too_many_arguments)]
fn spawn_reader(
    stdout: ChildStdout,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<Pending>>,
    host_handler: Arc<Mutex<Option<HostHandler>>>,
    notify: Arc<std::sync::Mutex<Option<NotifyHandler>>>,
    host_slots: Arc<tokio::sync::Semaphore>,
    grants: Arc<std::sync::Mutex<BTreeSet<String>>>,

    plugin_name: String,
    epoch: u64,
) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stdout);

        let mut oversize_streak = 0u32;
        loop {
            let mut buf = Vec::new();
            let n = match (&mut reader)
                .take((MAX_READ_FRAME + 1) as u64)
                .read_until(b'\n', &mut buf)
                .await
            {
                Ok(n) => n,
                Err(_) => break,
            };
            if n == 0 {
                break;
            }
            if n > MAX_READ_FRAME {
                if oversize_streak == 0 {
                    log::warn!(target: "gray_plugin", "{plugin_name}: dropped a frame over the {MAX_READ_FRAME}-byte read cap (a reply it carried will time out)");
                }
                oversize_streak += 1;
                if oversize_streak > 64 {
                    break;
                }
                continue;
            }
            oversize_streak = 0;
            let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
                continue;
            };

            if let (Some(id), Some(method)) = (
                v.get("id").cloned(),
                v.get("method").and_then(|m| m.as_str()),
            ) && id.is_string()
                && method.starts_with("host/")
            {
                let mut params = v.get("params").cloned().unwrap_or(Value::Null);
                if matches!(
                    method,
                    "host/notice" | "host/link_rules" | "host/inject" | "host/new_session"
                ) {
                    if params.is_null() {
                        params = json!({});
                    }
                    if let Some(obj) = params.as_object_mut() {
                        obj.insert("_plugin".to_string(), json!(plugin_name.as_str()));
                    }
                }
                let method_owned = method.to_string();
                let stdin = stdin.clone();
                let host_handler = host_handler.clone();
                let host_slots = host_slots.clone();

                let grants = grants.clone();
                let plugin_name = plugin_name.clone();

                let ungranted = {
                    let set = grants.lock().unwrap_or_else(|e| e.into_inner());
                    crate::capabilities::capability_for_host_method(&method_owned)
                        .filter(|cap| !set.contains(*cap))
                        .map(|cap| cap.to_string())
                };
                if let Some(cap) = ungranted {
                    let reply = json!({"id": id, "result": {
                        "error": format!("capability_not_granted: {cap}"),
                        "hint": format!("gray plugin capabilities {plugin_name}"),
                    }});
                    if !matches!(
                        try_write_frame(&stdin, &format!("{reply}\n")).await,
                        FrameWrite::Ok
                    ) {
                        log::warn!("sidecar capability reply could not be written");
                    }
                    continue;
                }

                let Ok(_permit) = host_slots.try_acquire_owned() else {
                    let reply = json!({"id": id, "result": {"error": "host overloaded"}});

                    if !matches!(
                        try_write_frame(&stdin, &format!("{reply}\n")).await,
                        FrameWrite::Ok
                    ) {
                        log::warn!("sidecar overload reply could not be written");
                    }
                    continue;
                };

                let handler_ttl = match method_owned.as_str() {
                    HOST_ASK | HOST_PLUGIN_INSTALL => ASK_HANDLER_TTL,
                    HOST_COMPLETE => HOST_COMPLETE_TTL,
                    _ => HOST_TTL,
                };
                tokio::spawn(async move {
                    let _permit = _permit;
                    let handler = host_handler.lock().await.clone();
                    let result = match handler {
                        Some(h) => timeout(handler_ttl, h(method_owned.clone(), params))
                            .await
                            .unwrap_or_else(
                                |_| json!({"error": format!("{method_owned} timed out")}),
                            ),
                        None => json!({"error": format!("no host handler for {method_owned}")}),
                    };
                    let reply = json!({"id": id, "result": result});
                    match try_write_frame(&stdin, &format!("{reply}\n")).await {
                        FrameWrite::Ok => {}
                        FrameWrite::Failed(e) => {
                            log::warn!("sidecar reply write failed ({e}); dropping the permit");
                        }
                        FrameWrite::TimedOut => {
                            log::warn!("sidecar stopped reading stdin; dropping a host permit");
                        }
                    }
                });
                continue;
            }

            if v.get("id").is_none()
                && let Some(method) = v.get("method").and_then(|m| m.as_str())
                && method.starts_with("host/")
            {
                let handler = notify.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(h) = handler {
                    let params = v.get("params").cloned().unwrap_or(Value::Null);
                    h(method.to_string(), params);
                }
                continue;
            }
            let Some(id) = v.get("id").and_then(|i| i.as_u64()) else {
                continue;
            };
            let tx = pending.lock().await.map.remove(&id);
            if let Some(tx) = tx {
                let payload = match (v.get("result"), v.get("error")) {
                    (Some(result), _) => result.clone(),
                    (None, Some(error)) if !error.is_null() => json!({"error": error}),
                    _ => Value::Null,
                };
                let _ = tx.send(payload);
            }
        }
        let mut p = pending.lock().await;
        if p.epoch == epoch {
            p.map.clear();
        }
    });
}

impl Transport {
    fn name_of(argv: &[String]) -> String {
        let Some(path) = argv.first().map(Path::new) else {
            return "this plugin".to_string();
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        if stem.as_deref() == Some("plugin")
            && let Some(dir) = path.parent().and_then(Path::file_name)
        {
            return dir.to_string_lossy().into_owned();
        }
        stem.unwrap_or_else(|| "this plugin".to_string())
    }

    pub(super) fn new(
        child: Child,
        stdin: ChildStdin,
        stdout: ChildStdout,
        argv: Vec<String>,
        links: &Links,
    ) -> Arc<Self> {
        let pending = Arc::new(Mutex::new(Pending {
            epoch: 0,
            map: HashMap::new(),
        }));
        let stdin = Arc::new(Mutex::new(stdin));
        let Links {
            host_handler,
            notify,
            grants,
            on_respawn,
            managed,
            retired,
        } = links.clone();
        let host_slots = Arc::new(tokio::sync::Semaphore::new(MAX_HOST_TASKS));
        spawn_reader(
            stdout,
            stdin.clone(),
            pending.clone(),
            host_handler.clone(),
            notify.clone(),
            host_slots.clone(),
            grants.clone(),
            Self::name_of(&argv),
            0,
        );
        Arc::new(Self {
            child: Mutex::new(child),
            stdin,
            pending,
            next_id: AtomicU64::new(1),
            host_handler,
            notify,
            host_slots,
            grants,
            respawn: std::sync::Mutex::new(RespawnState::default()),
            spawned_mtime: std::sync::Mutex::new(program_mtime(&argv)),
            on_respawn,
            managed,
            retired,
            argv,
        })
    }

    pub(super) async fn finish_requests(&self) {
        // A request whose caller is gone, as after an interrupted reply, counts as done.
        while !self
            .pending
            .lock()
            .await
            .map
            .values()
            .all(|tx| tx.is_closed())
        {
            tokio::time::sleep(DRAIN_POLL).await;
        }
    }

    pub(super) async fn ensure_alive(&self, allow_upgrade: bool) -> bool {
        let mut child = self.child.lock().await;
        let mut pending = self.pending.lock().await;
        let mut upgraded = false;
        if matches!(child.try_wait(), Ok(None)) {
            let spawned = *self.spawned_mtime.lock().unwrap_or_else(|e| e.into_inner());
            if !allow_upgrade
                || self.managed.load(Ordering::Relaxed)
                || !pending.map.is_empty()
                || !binary_replaced(&child, &self.argv, spawned)
            {
                return true;
            }
            log::info!(target: "gray_plugin", "sidecar {} updated on disk, restarting it", Self::name_of(&self.argv));
            let bye = json!({"method": "plugin/shutdown", "params": {"reason": "upgrade"}});
            let _ = try_write_frame(&self.stdin, &format!("{bye}\n")).await;
            if timeout(UPGRADE_GRACE, child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
            upgraded = true;
        }
        if self.retired.load(Ordering::Relaxed) {
            return false;
        }
        let (status, exit, wait_err) = match child.try_wait() {
            Ok(None) => return true,
            Ok(Some(_)) if upgraded => ("upgraded".to_string(), SidecarExit::Interrupted, None),
            Ok(Some(s)) => (short_exit_status(&s), SidecarExit::of(&s), None),
            Err(e) => (
                "unknown".to_string(),
                SidecarExit::Crashed,
                Some(e.to_string()),
            ),
        };
        let name = Self::name_of(&self.argv);
        {
            let state = self.respawn.lock().unwrap_or_else(|e| e.into_inner());
            if state.failures >= RESPAWN_MAX_FAILURES
                || state
                    .retry_at
                    .is_some_and(|at| tokio::time::Instant::now() < at)
            {
                return false;
            }
        }
        match exit {
            SidecarExit::Clean => {
                log::info!(target: "gray_plugin", "sidecar {name} exited cleanly, respawning");
            }
            SidecarExit::Interrupted => {
                log::debug!(target: "gray_plugin", "sidecar {name} interrupted ({status}), respawning");
            }
            SidecarExit::Crashed => {
                log::warn!(target: "gray_plugin", "sidecar {name} exited ({status}), respawning");
            }
        }
        match spawn_child(&self.argv) {
            Ok((new_child, stdin, stdout)) => {
                *child = new_child;
                *self.stdin.lock().await = stdin;
                pending.epoch += 1;
                pending.map.clear();
                spawn_reader(
                    stdout,
                    self.stdin.clone(),
                    self.pending.clone(),
                    self.host_handler.clone(),
                    self.notify.clone(),
                    self.host_slots.clone(),
                    self.grants.clone(),
                    Self::name_of(&self.argv),
                    pending.epoch,
                );
                *self.respawn.lock().unwrap_or_else(|e| e.into_inner()) = RespawnState::default();
                *self.spawned_mtime.lock().unwrap_or_else(|e| e.into_inner()) =
                    program_mtime(&self.argv);
                if upgraded {
                    let handler = self
                        .on_respawn
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(handler) = handler {
                        handler();
                    }
                }
                if exit == SidecarExit::Crashed {
                    self.say(&name, &status, true, wait_err).await;
                }
                true
            }
            Err(e) => {
                let failures = {
                    let mut state = self.respawn.lock().unwrap_or_else(|e| e.into_inner());
                    state.failures += 1;
                    state.retry_at =
                        Some(tokio::time::Instant::now() + respawn_backoff(state.failures));
                    state.failures
                };
                log::warn!(target: "gray_plugin", "sidecar {name} respawn failed ({failures}/{RESPAWN_MAX_FAILURES}): {e}");
                if failures == 1 || failures == RESPAWN_MAX_FAILURES {
                    let error = if failures == RESPAWN_MAX_FAILURES {
                        format!("{e}; giving up after {failures} attempts until Gray restarts")
                    } else {
                        format!("{e}")
                    };
                    self.say(&name, &status, false, Some(error)).await;
                }
                false
            }
        }
    }

    pub(super) async fn say(
        &self,
        plugin: &str,
        status: &str,
        restarted: bool,
        error: Option<String>,
    ) {
        let text = if restarted {
            format!(
                "plugin {plugin} exited ({status}) — restarted; see ~/.gray/logs/sidecar-stderr.log"
            )
        } else {
            let why = error
                .as_deref()
                .map(|e| format!(": {e}"))
                .unwrap_or_default();
            format!(
                "plugin {plugin} exited ({status}) and could not be restarted{why}; see ~/.gray/logs/sidecar-stderr.log"
            )
        };
        let mut params = json!({
            "text": text,
            "kind": "plugin_crash",
            "plugin": plugin,
            "status": status,
            "restarted": restarted,
        });
        if let Some(e) = error {
            params["error"] = json!(e);
        }
        if let Some(h) = self.host_handler.lock().await.clone() {
            let _ = h(HOST_SAY.to_string(), params).await;
        }
    }

    async fn terminate_child_generation(&self) {
        let mut child = self.child.lock().await;
        #[cfg(windows)]
        if let Some(pid) = child.id() {
            let pid = pid.to_string();
            let mut taskkill = Command::new("taskkill");
            taskkill.kill_on_drop(true).args(["/PID", &pid, "/T", "/F"]);
            let _ = timeout(Duration::from_secs(2), taskkill.status()).await;
        }
        let _ = child.start_kill();
    }

    pub(super) async fn send_notification(&self, method: &str, params: Value) -> bool {
        let req = json!({"method": method, "params": params});
        if !self.ensure_alive(method != "plugin/shutdown").await {
            return false;
        }

        matches!(
            try_write_frame(&self.stdin, &format!("{req}\n")).await,
            FrameWrite::Ok
        )
    }

    pub(super) async fn request(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
    ) -> anyhow::Result<Value> {
        self.request_with_sensitivity(method, params, ttl, RequestSensitivity::Normal)
            .await
    }

    pub(super) async fn request_sensitive(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
    ) -> anyhow::Result<Value> {
        self.request_with_sensitivity(method, params, ttl, RequestSensitivity::Sensitive)
            .await
    }

    async fn request_with_sensitivity(
        &self,
        method: &str,
        params: Option<Value>,
        ttl: Duration,
        sensitivity: RequestSensitivity,
    ) -> anyhow::Result<Value> {
        let started = std::time::Instant::now();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut req = json!({"id": id, "method": method});
        if let Some(p) = params {
            req["params"] = p;
        }
        let frame = format!("{req}\n");
        if frame.len() > MAX_FRAME {
            let error = anyhow::anyhow!("sidecar request frame too large ({method})");
            if sensitivity == RequestSensitivity::Sensitive {
                log::debug!(target: "gray_plugin", "provider rpc method={} frame_bytes={} elapsed_ms={} outcome=error", method, frame.len(), started.elapsed().as_millis());
            }
            return Err(error);
        }

        if !self.ensure_alive(true).await {
            anyhow::bail!("sidecar child dead and respawn failed");
        }
        let outcome = timeout(ttl, async {
            if self.pending.lock().await.map.len() >= MAX_PENDING {
                anyhow::bail!("sidecar overloaded: too many in-flight requests");
            }
            let (tx, rx) = oneshot::channel();
            self.pending.lock().await.map.insert(id, tx);
            match try_write_frame(&self.stdin, &frame).await {
                FrameWrite::Ok => {}
                FrameWrite::Failed(e) => {
                    self.pending.lock().await.map.remove(&id);

                    self.terminate_child_generation().await;
                    anyhow::bail!("sidecar write failed ({e}); killed this child generation");
                }
                FrameWrite::TimedOut => {
                    self.pending.lock().await.map.remove(&id);

                    self.terminate_child_generation().await;
                    anyhow::bail!(
                        "sidecar stopped reading stdin; killed this child generation ({method})"
                    );
                }
            }
            rx.await
                .map_err(|_| anyhow::anyhow!("sidecar child closed stdout"))
        })
        .await;
        self.pending.lock().await.map.remove(&id);
        let result = match outcome {
            Ok(result) => result,
            Err(_) => Err(anyhow::anyhow!("sidecar request timed out ({method})")),
        };
        if sensitivity == RequestSensitivity::Sensitive {
            log::debug!(target: "gray_plugin", "provider rpc method={} frame_bytes={} elapsed_ms={} outcome={}", method, frame.len(), started.elapsed().as_millis(), if result.is_ok() { "ok" } else { "error" });
        }
        result
    }
}

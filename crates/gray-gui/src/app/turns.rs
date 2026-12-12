use super::*;

impl GrayApp {
    pub(super) fn toast(&mut self, msg: impl Into<String>, error: bool) {
        let msg = msg.into();
        self.toast = Some(ActiveToast {
            msg: msg.clone(),
            error,
            shown_at: Instant::now(),
            in_stack: false,
        });
        self.toast_seq += 1;
        self.toast_queue.push((msg, error));
    }

    pub(super) fn notify_turn(
        &self,
        tid: &str,
        body: String,
        kind: NotificationType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.store.state.setting("notify", "false") != "true" {
            return false;
        }
        let elsewhere = self.active_thread.as_deref() != Some(tid);
        if window.is_window_active() && !elsewhere {
            return false;
        }
        let title = self
            .store
            .state
            .thread(tid)
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "Gray".into());
        let id = tid.to_string();
        let this = cx.entity().downgrade();
        let note = Notification::new()
            .with_type(kind)
            .title(format!("Gray · {title}"))
            .message(body)
            .in_app_and_system()
            .on_click(move |_, window, cx| {
                window.activate_window();
                let id = id.clone();
                let _ = this.update(cx, |app, cx| {
                    app.focus_thread(&id, cx);
                });
            });
        window.push_notification(note, cx);
        true
    }

    pub(super) fn focus_thread(&mut self, tid: &str, cx: &mut Context<Self>) {
        let Some(pid) = self.store.state.thread(tid).map(|t| t.project_id.clone()) else {
            return;
        };
        if self.active_thread.as_deref() != Some(tid) {
            self.active_project = Some(pid);
            self.active_thread = Some(tid.to_string());
            self.tabs.clear();
            self.active_tab = None;
            self.refresh_workspace(cx);
        }
        cx.notify();
    }

    pub(super) fn defaults(&self) -> (String, String, String) {
        let provider = self.store.state.setting("default_provider", "gray");
        let model = self.store.state.setting(
            &format!("default_model.{provider}"),
            &self.default_model(&provider),
        );
        let mode = self.store.state.setting("default_mode", "full");
        let mode = if provider::is_gray_provider(&provider) {
            "full".to_string()
        } else {
            mode
        };
        (provider, model, mode)
    }

    pub(super) fn create_thread(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let pid = self.active_project.clone()?;
        let (provider, model, mode) = self.defaults();
        let id = new_id();
        self.persist(Event::ThreadCreated {
            id: id.clone(),
            project_id: pid,
            title: "New thread".into(),
            provider,
            model,
            mode,
            at: now(),
        });
        self.active_thread = Some(id.clone());
        cx.notify();
        Some(id)
    }

    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_pop = None;
        let text = self.composer.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Some(cmd) = text.strip_prefix('/') {
            self.composer
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.dispatch_slash(cmd.trim(), window, cx);
            return;
        }
        let Some(root) = self.work_root() else {
            self.toast("Add a project first", true);
            cx.notify();
            return;
        };
        let tid = match self.active_thread.clone() {
            Some(t) if self.store.state.thread(&t).is_some() => t,
            _ => match self.create_thread(cx) {
                Some(t) => t,
                None => return,
            },
        };
        let Some(thread) = self.store.state.thread(&tid) else {
            return;
        };
        let was_empty = thread.items.is_empty();
        let needs_title = thread.title == "New thread";
        let gray = provider::is_gray_provider(&thread.provider);
        let running = self.turns.contains_key(&tid);
        if running && !gray {
            self.toast("A turn is already running in this thread", true);
            cx.notify();
            return;
        }
        if gray && !self.ensure_engine(&tid) {
            return;
        }
        self.composer
            .update(cx, |s, cx| s.set_value("", window, cx));
        if needs_title {
            let title: String = text.lines().next().unwrap_or("").chars().take(48).collect();
            self.persist(Event::ThreadRenamed {
                id: tid.clone(),
                title,
            });
        }
        let last_checkpoint = self.last_checkpoint();
        if git::is_repo(&root)
            && let Some(tree) = git::checkpoint(&root)
            && last_checkpoint.as_deref() != Some(tree.as_str())
        {
            self.persist(Event::ActivityAdded {
                thread_id: tid.clone(),
                id: new_id(),
                kind: "checkpoint".into(),
                label: "Checkpoint".into(),
                detail: tree,
                at: now(),
            });
        }
        self.persist(Event::MessageAdded {
            thread_id: tid.clone(),
            id: new_id(),
            role: Role::User,
            text: text.clone(),
            at: now(),
        });
        let attachments = std::mem::take(&mut self.attachments);
        if gray {
            self.engine_prompt(&tid, &text, &attachments);
        } else {
            let Some(thread) = self.store.state.thread(&tid) else {
                return;
            };
            let mut prompt = expand_mentions(&text, &root);
            for a in &attachments {
                prompt.push_str(&format!("\n[Attached image: {}]", a.display()));
            }
            let turn = provider::start(TurnRequest {
                provider: thread.provider.clone(),
                model: thread.model.clone(),
                mode: thread.mode.clone(),
                prompt,
                cwd: root,
                effort: thread.effort.clone(),
                session: thread
                    .session
                    .as_ref()
                    .filter(|(p, _)| p == &thread.provider)
                    .map(|(_, sid)| sid.clone()),
            });
            self.turns.insert(
                tid,
                ActiveTurn {
                    turn: Some(turn),
                    approval: None,
                    text: String::new(),
                    thinking: String::new(),
                    started: Instant::now(),
                },
            );
        }
        self.follow = true;
        self.scroll.scroll_to_bottom();
        if was_empty {
            self.dock_slide_at = Some(Instant::now());
        }
        cx.notify();
    }

    pub(super) fn dispatch_slash(
        &mut self,
        cmd: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gray = self
            .active_thread
            .as_ref()
            .and_then(|t| self.store.state.thread(t))
            .map(|t| provider::is_gray_provider(&t.provider))
            .unwrap_or_else(|| provider::is_gray_provider(&self.defaults().0));
        if gray {
            self.engine_slash(cmd, window, cx);
        } else {
            self.slash(cmd, window, cx);
        }
    }

    pub(super) fn slash(&mut self, cmd: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
        let Some(c) = self.local_slash(name, arg.trim()) else {
            self.toast(format!("Unknown command /{name}"), true);
            cx.notify();
            return;
        };
        self.run(c, window, cx);
    }

    pub(super) fn active_approval(&self) -> Option<&(String, String)> {
        self.turns
            .get(self.active_thread.as_ref()?)?
            .approval
            .as_ref()
    }

    pub(super) fn answer_approval(&mut self, tid: &str, ok: bool, auto: bool) {
        let Some(t) = self.turns.get_mut(tid) else {
            return;
        };
        let Some((_, label)) = t.approval.take() else {
            return;
        };
        let delivered = t
            .turn
            .as_ref()
            .and_then(|turn| turn.pending.lock().ok()?.take())
            .is_some_and(|tx| tx.send(ok).is_ok());
        if !delivered {
            self.toast("Decision not delivered.", true);
            return;
        }
        let result = if !ok {
            "Rejected"
        } else if auto {
            "Auto-approved"
        } else {
            "Approved"
        };
        self.persist(Event::ActivityAdded {
            thread_id: tid.to_string(),
            id: new_id(),
            kind: "approval".into(),
            label: result.into(),
            detail: label,
            at: now(),
        });
    }

    pub(super) fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticks += 1;
        self.autosave_tick(cx);
        if let Some(rx) = &self.grep_rx
            && let Ok((q, items)) = rx.try_recv()
        {
            if q == self.grep_q {
                self.grep_items = items;
            }
            self.grep_rx = None;
            cx.notify();
        }
        if let Some(path) = std::env::var_os("GRAY_GUI_CMDS")
            && let Ok(text) = std::fs::read_to_string(&path)
            && !text.trim().is_empty()
        {
            let _ = std::fs::write(&path, "");
            self.pending_cmds.extend(
                text.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty()),
            );
            cx.notify();
        }
        let mut changed = self.drain_engines(window, cx);
        let mut finished: Vec<(String, Result<(), String>)> = Vec::new();
        let mut activities: Vec<(String, String, String, String)> = Vec::new();
        let mut sessions: Vec<(String, String)> = Vec::new();
        let mut approvals: Vec<(String, String)> = Vec::new();
        for (tid, active) in self.turns.iter_mut() {
            let Some(turn) = active.turn.as_ref() else {
                continue;
            };
            loop {
                match turn.rx.try_recv() {
                    Ok(ProviderEvent::Text(d)) => {
                        active.text.push_str(&d);
                        changed = true;
                    }
                    Ok(ProviderEvent::Replace(t)) => {
                        active.text = t;
                        changed = true;
                    }
                    Ok(ProviderEvent::Activity {
                        kind,
                        label,
                        detail,
                    }) => {
                        activities.push((tid.clone(), kind, label, detail));
                        changed = true;
                    }
                    Ok(ProviderEvent::Session(sid)) => sessions.push((tid.clone(), sid)),
                    Ok(ProviderEvent::Approval { label }) => {
                        approvals.push((tid.clone(), label));
                        changed = true;
                    }
                    Ok(ProviderEvent::Done) => {
                        finished.push((tid.clone(), Ok(())));
                        break;
                    }
                    Ok(ProviderEvent::Error(e)) => {
                        finished.push((tid.clone(), Err(e)));
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        finished.push((tid.clone(), Ok(())));
                        break;
                    }
                }
            }
        }
        for (tid, label) in approvals {
            let Some(t) = self.turns.get_mut(&tid) else {
                continue;
            };
            t.approval = Some((new_id(), label.clone()));
            if self.store.state.setting("auto_accept", "false") == "true" {
                self.answer_approval(&tid, true, true);
            } else {
                self.notify_turn(
                    &tid,
                    format!("Approve: {label}"),
                    NotificationType::Warning,
                    window,
                    cx,
                );
            }
        }
        for (tid, sid) in sessions {
            let provider = self.store.state.thread(&tid).map(|t| t.provider.clone());
            let known = self
                .store
                .state
                .thread(&tid)
                .and_then(|t| t.session.as_ref())
                .map(|(p, s)| Some(p) == provider.as_ref() && s == &sid)
                .unwrap_or(false);
            if let (Some(provider), false) = (provider, known) {
                self.persist(Event::ThreadSession {
                    id: tid,
                    provider,
                    session: sid,
                });
            }
        }
        for (tid, kind, label, detail) in activities {
            self.persist(Event::ActivityAdded {
                thread_id: tid,
                id: new_id(),
                kind,
                label,
                detail,
                at: now(),
            });
        }
        for (tid, result) in finished {
            changed = true;
            self.finish_turn(&tid, result, false, window, cx);
        }
        while let Ok(cmds) = self.gray_cmd_rx.try_recv() {
            changed = true;
            self.gray_cmds = cmds;
        }
        while let Ok(list) = self.cli_providers_rx.try_recv() {
            changed = true;
            self.cli_providers = list;
        }
        while let Ok(catalog) = self.model_catalog_rx.try_recv() {
            changed = true;
            self.model_catalog.finish_loading(catalog, Instant::now());
        }
        while let Ok(msg) = self.plugin_rx.try_recv() {
            changed = true;
            match msg {
                PluginMsg::Hub(Ok(h)) => {
                    self.hub = h;
                    self.hub_error = None;
                }
                PluginMsg::Hub(Err(e)) => self.hub_error = Some(e),
                PluginMsg::Installed(i) => self.installed = i,
                PluginMsg::Done(label, r) => {
                    self.plugin_busy = None;
                    match r {
                        Ok(line) => self.toast(format!("{label}: {line}"), false),
                        Err(line) => self.toast(format!("{label} failed: {line}"), true),
                    }
                }
            }
        }
        if !self.terminal_rx.is_empty() {
            let ts = &self.terminal_scroll;
            let term_at_bottom = ts.max_offset().y + ts.offset().y <= px(24.);
            let before = self.terminal_lines.len();
            let mut i = 0;
            while i < self.terminal_rx.len() {
                let mut closed = false;
                loop {
                    match self.terminal_rx[i].try_recv() {
                        Ok(workspace::ShellMsg::Line(line)) => {
                            self.terminal_lines.push(line);
                            changed = true;
                        }
                        Ok(workspace::ShellMsg::Cwd(dir)) => {
                            if let Some(root) = self.work_root() {
                                self.terminal_cwd = Some((root, dir));
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            closed = true;
                            break;
                        }
                    }
                }
                if closed {
                    self.terminal_rx.remove(i);
                    self.refresh_workspace(cx);
                    changed = true;
                } else {
                    i += 1;
                }
            }
            if self.terminal_lines.len() > 2000 {
                let cut = self.terminal_lines.len() - 2000;
                self.terminal_lines.drain(..cut);
            }
            if term_at_bottom && self.terminal_lines.len() != before {
                self.terminal_scroll.scroll_to_bottom();
            }
        }
        if !window.is_window_active() {
            for (msg, err) in std::mem::take(&mut self.toast_queue) {
                let kind = if err {
                    NotificationType::Error
                } else {
                    NotificationType::Info
                };
                window.push_notification(Notification::new().with_type(kind).message(msg), cx);
                if let Some(active) = &mut self.toast {
                    active.in_stack = true;
                }
            }
        } else {
            self.toast_queue.clear();
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|t| t.shown_at.elapsed() > motion::ms(motion::TOAST_MS))
        {
            self.toast = None;
            changed = true;
        }
        let mut notify = false;
        for j in 0..self.panes.len() {
            notify |= self.with_pane(j, |this| this.follow_step(changed, cx));
        }
        if notify {
            cx.notify();
        } else if !self.turns.is_empty() && self.ticks.is_multiple_of(3) {
            cx.notify();
        }
        self.apply_scroll_target(cx);
    }

    pub(super) fn finish_turn(
        &mut self,
        tid: &str,
        result: Result<(), String>,
        interrupted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(th) = self.store.state.thread(tid)
            && let Some(Row::Group(r)) = timeline_rows(&th.items).last()
        {
            self.group_open.remove(&group_id(&th.items[r.start]));
        }
        let active = self.turns.remove(tid);
        let (text, thinking) = active.map(|a| (a.text, a.thinking)).unwrap_or_default();
        if !thinking.trim().is_empty() {
            self.persist(Event::ActivityAdded {
                thread_id: tid.to_string(),
                id: new_id(),
                kind: "thinking".into(),
                label: "Thinking".into(),
                detail: thinking.trim_end().to_string(),
                at: now(),
            });
        }
        if result.is_ok() && (!self.thread_visible(tid) || !window.is_window_active()) {
            self.done_unseen.insert(tid.to_string());
        }
        let body = match &result {
            Err(e) => format!("Turn failed: {}", e.lines().next().unwrap_or("")),
            Ok(()) if interrupted => "Interrupted".to_string(),
            Ok(()) if text.trim().is_empty() => "Finished".to_string(),
            Ok(()) => preview(text.trim(), 120),
        };
        let kind = if result.is_ok() {
            NotificationType::Success
        } else {
            NotificationType::Error
        };
        let notified = self.notify_turn(tid, body, kind, window, cx);
        if !text.trim().is_empty() {
            self.persist(Event::MessageAdded {
                thread_id: tid.to_string(),
                id: new_id(),
                role: Role::Assistant,
                text: text.trim_end().to_string(),
                at: now(),
            });
        }
        let status = if interrupted {
            "interrupted".to_string()
        } else {
            match result {
                Ok(()) => "completed".to_string(),
                Err(e) => {
                    self.persist(Event::ActivityAdded {
                        thread_id: tid.to_string(),
                        id: new_id(),
                        kind: "error".into(),
                        label: "Turn failed".into(),
                        detail: e.clone(),
                        at: now(),
                    });
                    let msg = format!("Turn failed: {}", e.lines().next().unwrap_or(""));
                    if !notified {
                        self.toast(msg, true);
                    }
                    "error".to_string()
                }
            }
        };
        self.persist(Event::TurnFinished {
            thread_id: tid.to_string(),
            status,
            at: now(),
        });
        self.refresh_workspace(cx);
    }

    fn follow_step(&mut self, mut changed: bool, cx: &mut Context<Self>) -> bool {
        if self.active_thread != self.follow_thread {
            self.follow_thread = self.active_thread.clone();
            self.follow = true;
            if let Some(id) = &self.active_thread {
                self.done_unseen.remove(id);
            }
            changed = true;
        } else {
            let off = self.scroll.offset().y;
            let at_bottom = self.scroll.max_offset().y + off <= px(24.);
            let was = self.follow;
            if at_bottom {
                self.follow = true;
            } else if off != self.last_offset {
                self.follow = false;
            } else if self.follow && self.scroll.max_offset().y != self.last_max {
                changed = true;
            }
            if was != self.follow {
                cx.notify();
            }
        }
        if changed && self.follow {
            self.scroll.scroll_to_bottom();
        }
        self.last_offset = self.scroll.offset().y;
        self.last_max = self.scroll.max_offset().y;
        changed
    }

    pub(super) fn apply_scroll_target(&mut self, cx: &mut Context<Self>) {
        let Some((tid, ix, tries)) = self.scroll_target.clone() else {
            return;
        };
        if self.active_thread.as_deref() != Some(tid.as_str()) || tries > 30 {
            self.scroll_target = None;
            return;
        }
        if tries < 2 {
            self.scroll_target = Some((tid, ix, tries + 1));
            cx.notify();
            return;
        }
        let row = self
            .store
            .state
            .thread(&tid)
            .and_then(|th| timeline_rows(&th.items).iter().position(|r| r.contains(ix)))
            .unwrap_or(ix);
        let (Some(item), Some(first)) = (
            self.items_scroll.bounds_for_item(row),
            self.items_scroll.bounds_for_item(0),
        ) else {
            self.scroll_target = Some((tid, ix, tries + 1));
            cx.notify();
            return;
        };
        let max = self.scroll.max_offset().y;
        let y = (item.top() - first.top() - px(16.)).max(px(0.)).min(max);
        self.scroll.set_offset(point(px(0.), -y));
        self.scroll_target = None;
        cx.notify();
    }

    pub(super) fn run_terminal(&mut self, cmd: String, cx: &mut Context<Self>) {
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        if cmd == "clear" {
            self.terminal_lines.clear();
            cx.notify();
            return;
        }
        let Some(root) = self.work_root() else {
            return;
        };
        let cwd = self
            .terminal_cwd
            .as_ref()
            .filter(|(r, d)| *r == root && d.is_dir())
            .map(|(_, d)| d.clone())
            .unwrap_or(root);
        self.terminal_lines.push(format!("$ {cmd}"));
        self.terminal_rx.push(workspace::run_shell(&cwd, &cmd));
        self.terminal_scroll.scroll_to_bottom();
        cx.notify();
    }
}

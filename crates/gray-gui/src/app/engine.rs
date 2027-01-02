use super::*;

impl Gray {
    pub fn token(&mut self) -> usize {
        self.keys += 1;
        self.keys
    }

    pub fn ensure_engine(
        &mut self,
        key: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut idle: Vec<(usize, usize)> = self
            .convs
            .iter()
            .filter(|c| c.engine.is_some() && !c.running && !c.worked && c.key != key)
            .filter(|c| self.side_of(c.key).is_none())
            .filter(|c| c.ready && !c.near() && Self::can_recycle(c))
            .map(|c| (c.used, c.key))
            .collect();
        idle.sort();
        let excess = (idle.len() + 1).saturating_sub(LIVE_ENGINES);
        for (_, old) in idle.into_iter().take(excess) {
            if let Some(conv) = self.by_key(old) {
                conv.release();
            }
        }
        self.keys += 1;
        let generation = self.keys;
        let Some(conv) = self.by_key(key) else {
            return false;
        };
        if conv.stale && Self::can_recycle(conv) {
            if conv.near() {
                conv.stale = !conv.engine.as_ref().is_some_and(Engine::renew);
                return true;
            }
            conv.release();
        }
        if conv.engine.is_some() {
            return true;
        }
        let (engine, rx) = match Engine::open(&conv.cwd, conv.session.as_deref()) {
            Ok(started) => started,
            Err(e) => {
                conv.trouble = Some(e);
                return false;
            }
        };
        conv.engine = Some(engine);
        conv.ready = false;
        conv.generation = generation;
        conv.trouble = None;
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    for msg in batch {
                        this.receive(key, generation, msg, window, cx);
                    }
                    this.sync(cx);
                    this.seen(key)
                });
                let pause = match alive {
                    Ok(true) => 16,
                    Ok(false) => 200,
                    Err(_) => break,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(pause))
                    .await;
            }
        })
        .detach();
        true
    }

    pub fn receive(
        &mut self,
        key: usize,
        generation: usize,
        msg: EngineMsg,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_of(key);
        let seen = self.seen(key);
        let Some(conv) = self.by_key(key).filter(|c| c.generation == generation) else {
            return;
        };
        let row = match msg {
            EngineMsg::Died(reason) => {
                let reason = match reason.is_empty() {
                    true => "Gray stopped unexpectedly".into(),
                    false => reason,
                };
                return self.lost(key, reason, window, cx);
            }
            EngineMsg::Link(away) => {
                conv.loading &= away.is_none();
                conv.away = away;
                return;
            }
            EngineMsg::Row(row) => row,
        };
        if self.heard_far(key, &row, cx) {
            return;
        }
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let kind = row["type"].as_str().unwrap_or_default().to_string();
        let id = row["session_id"].as_str();
        if kind == "hello" {
            if conv.session.is_some() && conv.session.as_deref() != id {
                let reason = conv
                    .trouble
                    .take()
                    .unwrap_or_else(|| "This chat could not be opened".into());
                return self.lost(key, reason, window, cx);
            }
            conv.greet(&row);
            conv.ready = true;
            conv.trouble = None;
            for (kind, row) in std::mem::take(&mut conv.outbox) {
                conv.post(kind, row);
            }
            self.sign_in.unconfigured = row["unconfigured"].as_bool().unwrap_or(false);
            return;
        }
        if !conv.ready {
            if kind == "say" {
                conv.trouble = Some(text_of(&row, "text"));
            }
            return;
        }
        if self.overheard(key, &row, window, cx) {
            return;
        }
        let Some(conv) = self.by_key(key) else {
            return;
        };
        let mut relist = false;
        let mut moves = false;
        let mut writes = false;
        if let Some(id) = id
            && conv.session.as_deref() != Some(id)
        {
            let old = conv.slot();
            conv.session = Some(id.to_string());
            let new = conv.slot();
            relist = true;
            if self.making == Some(key) {
                self.making = None;
                self.main = Some(id.to_string());
                prefs::settle(&main_path(), keep_main_chat(id));
            }
            if old != new
                && let Some(text) = self.drafts.remove(&old)
            {
                self.drafts.insert(new, text);
                self.keep(cx);
            }
            self.save_window(cx);
        }
        let tells = self.prefs.shows("cache_misses");
        let modal = self
            .picking
            .command_picker
            .as_ref()
            .is_some_and(|p| p.key == key)
            || self
                .picking
                .command_panel
                .as_ref()
                .is_some_and(|p| p.key == key);
        if matches!(kind.as_str(), "turn_end" | "tool_result" | "statuses")
            && let Some(session) = self.known(key).and_then(|c| c.session.clone())
        {
            let name = row["name"].as_str().unwrap_or_default();
            self.pages.touch(&session, &kind, name);
        }
        let mut clear_unconfigured = false;
        let mut usual_status = None;
        let Some(conv) = self.by_key(key) else {
            return;
        };
        if !matches!(
            kind.as_str(),
            "statuses" | "notice" | "hello" | "usage" | "cache" | "result" | "ghost"
        ) {
            conv.compacting = None;
            if let Some(turn) = conv.turns.last_mut() {
                turn.compacting = false;
            }
        }
        if matches!(
            kind.as_str(),
            "text" | "thinking" | "tool_start" | "tool_call" | "tool_progress"
        ) && let Some(turn) = conv.turns.last_mut()
        {
            turn.items.pop_if(|i| {
                matches!(&i.kind, Kind::Notice { level: Level::Warn, text } if text.starts_with("Retrying (attempt"))
            });
        }
        if !matches!(
            kind.as_str(),
            "statuses" | "hello" | "usage" | "cache" | "result" | "ghost"
        ) && let Some(turn) = conv.turns.last_mut()
        {
            turn.heard = model::now();
        }
        match kind.as_str() {
            "compacting" => match conv.turns.last_mut().filter(|t| t.running) {
                Some(turn) => turn.compacting = true,
                None => conv.compacting = Some(model::now()),
            },
            "turn_start" => {
                conv.ghost = None;
                conv.begin(&row);
                moves = true;
                if conv.halting {
                    conv.post("interrupt", json!({"type": "interrupt"}));
                } else {
                    conv.pass_all();
                }
                if self
                    .picking
                    .command_picker
                    .as_ref()
                    .is_some_and(|p| p.key == key)
                {
                    self.picking.command_picker = None;
                }
                if self
                    .picking
                    .command_panel
                    .as_ref()
                    .is_some_and(|p| p.key == key)
                {
                    self.picking.command_panel = None;
                }
                relist = true;
            }
            "text" => conv.turn().say(row["delta"].as_str().unwrap_or_default()),
            "thinking" => conv.turn().think(row["delta"].as_str().unwrap_or_default()),
            "tool_start" | "tool_call" => {
                conv.turn().tool(&row);
                conv.time_command();
                writes = conv.began_code();
            }
            "tool_progress" => {
                conv.turn().drafting(&row);
                conv.time_command();
                writes = conv.began_code();
            }
            "tool_output" => {
                conv.turn().printed(&row);
                conv.time_command();
            }
            "tool_result" => {
                conv.turn().tool(&row);
                conv.time_command();
                if row["name"] == "bash" {
                    conv.ask_jobs();
                }
                if side == Some(0) && self.pane_view.pane == Some("changes") {
                    self.refresh_changes(cx);
                }
            }
            "steered" => {
                let text = text_of(&row, "text");
                let files = conv.unqueue(&text);
                match row["items"].as_array() {
                    Some(items) => items.iter().for_each(|i| conv.turn().ask(i)),
                    None if conv.turn().woke(&text) => {}
                    None => conv.turn().push(Kind::User { text, files }),
                }
            }
            "usage" => {
                conv.turn().seal_text();
                conv.usage.step(&row, &conv.provider, &conv.model);
                if let Some(said) = row["cache_miss"]["notice"].as_str()
                    && tells
                {
                    conv.turn().push(Kind::Notice {
                        level: Level::Warn,
                        text: said.to_string(),
                    });
                }
            }
            "statuses" => {
                conv.statuses = said(&row["statuses"]);
                conv.ask_jobs();
            }
            "ghost" => {
                let text = text_of(&row, "text");
                conv.ghost = (!text.is_empty() && !conv.running).then_some(text);
            }
            "cache" => conv.usage.renew(&row),
            "compacted" => {
                conv.usage.compacted(&row);
                conv.turn().push(Kind::Compacted(Shrunk::read(&row)));
            }
            "picker" => {
                self.open_command_picker(key, &row, window, cx);
                return;
            }
            "panel" => {
                self.open_command_panel(key, &row, window, cx);
                return;
            }
            "say"
                if row["kind"] == "btw"
                    || row["req"].as_u64().and_then(|id| conv.pending.get(&id)) == Some(&"btw") =>
            {
                conv.btw = Some(text_of(&row, "text"));
                return;
            }
            "say" if row["kind"] == "in_turn" => return,
            "say" | "error" => {
                if kind == "say"
                    && !row["card"].is_null()
                    && let Ok(card) = serde_json::from_value::<crate::chat::command_ui::CardSpec>(
                        row["card"].clone(),
                    )
                {
                    conv.spoke = true;
                    conv.turn().push(Kind::Card(card));
                    return;
                }
                let level = match row["level"].as_str() {
                    Some("info") => Level::Info,
                    Some("warn") => Level::Warn,
                    _ => Level::Error,
                };
                let text = text_of(&row, if kind == "say" { "text" } else { "message" });
                if text.trim_start().starts_with("no provider configured") {
                    self.sign_in.unconfigured = true;
                    if self.conv().key == key {
                        self.need_provider(window, cx);
                    }
                    return;
                }
                let retry = row["kind"] == "provider_retry";
                let text = match row["details"].as_str() {
                    Some(why) if retry && !why.trim().is_empty() => {
                        let why = retry_reason(why);
                        match text.trim() {
                            "" => why,
                            head => format!("{head} \u{2014} {why}"),
                        }
                    }
                    _ => text,
                };
                conv.notice(level, text, retry, window, cx);
            }
            "ask" => {
                let questions = row["questions"].as_array().cloned().unwrap_or_default();
                if questions.is_empty() {
                    return;
                }
                let reply = cx.new(|cx| InputState::new(window, cx));
                let sub = cx.subscribe_in(
                    &reply,
                    window,
                    move |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::PressEnter { .. } => this.answer(key, None, window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                );
                let mut ask = Ask {
                    id: row["ask_id"].clone(),
                    questions,
                    at: 0,
                    picked: BTreeSet::new(),
                    cursor: 0,
                    scope: Vec::new(),
                    answers: Map::new(),
                    reply,
                    focus: cx.focus_handle(),
                    disturbed: Instant::now(),
                    _sub: sub,
                };
                ask.preselect();
                let question = text_of(ask.question(), "question");
                conv.ask = Some(ask);
                self.prepare_reply(key, window, cx);
                self.tell(key, question, window, cx);
                if self
                    .picking
                    .command_picker
                    .as_ref()
                    .is_some_and(|p| p.key == key)
                {
                    self.picking.command_picker = None;
                }
                if self
                    .picking
                    .command_panel
                    .as_ref()
                    .is_some_and(|p| p.key == key)
                {
                    self.picking.command_panel = None;
                }
                let calm = self.picking.picker.is_none()
                    && self.picking.command_picker.is_none()
                    && self.picking.command_panel.is_none();
                if seen && calm && side == Some(self.at) {
                    self.refocus(window, cx);
                }
            }
            "turn_end" => {
                let ok = row["ok"].as_bool().unwrap_or(false);
                let interrupted = row["interrupted"].as_bool().unwrap_or(false);
                let turn = conv.turn();
                let took = model::now().saturating_sub(turn.started);
                let took = row["duration_ms"].as_u64().unwrap_or(took);
                turn.finish(ok, interrupted, Some(took));
                let broke = turn.broke();
                let mut unsent = Vec::new();
                if row["error"] == "no_provider"
                    && let Some(turn) = conv.turns.pop()
                {
                    unsent.extend(turn.items.into_iter().filter_map(|item| match item.kind {
                        Kind::User { text, files } => Some(Prompt::new(text, files)),
                        _ => None,
                    }));
                }
                conv.running = false;
                let asked = conv.ask.take().is_some();
                conv.post("status", json!({"type": "status"}));
                relist = true;
                let session = conv.session.clone();
                if ok && !broke {
                    let listed = self.sessions.iter_mut();
                    for listed in listed.filter(|s| Some(&s.id) == session.as_ref()) {
                        listed.cut = false;
                    }
                }
                self.count_changes(key, cx);
                if side == Some(0) {
                    self.files_view.review.pr.stale = true;
                    self.refresh_changes(cx);
                }
                if !seen {
                    self.unread.extend(session);
                    self.keep(cx);
                } else if side == Some(self.at)
                    && self.picking.picker.is_none()
                    && self.picking.command_picker.is_none()
                    && self.picking.command_panel.is_none()
                    && (asked || self.root_focus.is_focused(window) || window.focused(cx).is_none())
                {
                    self.focus_composer(self.at, window, cx);
                }
                self.put_back(key, unsent, window, cx);
                self.after_turn(key, ok && !interrupted && !broke, window, cx);
                if !interrupted && !self.known(key).is_some_and(|c| c.running) {
                    let done = ok && !broke;
                    let took = self.known(key).and_then(|c| c.turns.last()?.duration);
                    if !done || took.unwrap_or_default() >= self.prefs.notify_after() * 1000 {
                        let said = if done { "Finished" } else { "Failed" };
                        self.tell(key, said.into(), window, cx);
                    }
                }
            }
            "result" => {
                let asked = row["id"].as_u64().and_then(|id| conv.pending.remove(&id));
                let stale_pick = matches!(asked, Some("pick-model" | "retry-model"))
                    && row["id"]
                        .as_u64()
                        .zip(conv.pending_pick_id)
                        .is_some_and(|(id, newest)| id != newest);
                let ok = row["ok"].as_bool().unwrap_or(false);
                if asked == Some("btw") {
                    if !ok {
                        conv.btw = Some(text_of(&row, "error"));
                    }
                    return;
                }
                if asked == Some("unqueue") {
                    return self.taken_back(key, &row, window, cx);
                }
                if !ok && !matches!(asked, Some("prompt" | "jobs")) {
                    window.push_notification(
                        Notification::new()
                            .message(text_of(&row, "error"))
                            .with_type(NotificationType::Error),
                        cx,
                    );
                }
                match asked {
                    Some("undo-find") => return self.undo_found(key, &row, window, cx),
                    Some("undo") => return self.undone(key, &row, window, cx),
                    Some("command") => {
                        conv.compacting = None;
                        let spoke = std::mem::take(&mut conv.spoke);
                        if std::mem::take(&mut conv.rewriting) {
                            conv.post("history", json!({"type": "history"}));
                        } else if ok
                            && !conv.running
                            && !modal
                            && let Some(turn) = conv.turns.last_mut()
                        {
                            slash::close(turn, spoke);
                        }
                        conv.post("status", json!({"type": "status"}));
                        let idle = !conv.running;
                        self.refresh_changes(cx);
                        if idle {
                            self.after_turn(key, true, window, cx);
                        }
                    }
                    Some("command-pick") => {
                        conv.compacting = None;
                        let _ = std::mem::take(&mut conv.spoke);
                        conv.post("status", json!({"type": "status"}));
                        let idle = !conv.running;
                        if self
                            .picking
                            .command_picker
                            .as_ref()
                            .is_some_and(|p| p.key == key && p.busy)
                        {
                            self.picking.command_picker = None;
                            self.refocus(window, cx);
                        }
                        if let Some(panel) = self
                            .picking
                            .command_panel
                            .as_mut()
                            .filter(|p| p.key == key && p.busy)
                        {
                            panel.busy = false;
                        }
                        self.refresh_changes(cx);
                        if idle {
                            self.after_turn(key, true, window, cx);
                        }
                    }
                    Some("set_model" | "pick-model" | "retry-model") if !stale_pick => {
                        let retry = (ok && asked == Some("retry-model") && !conv.running)
                            .then(|| conv.turns.last().filter(|turn| turn.broke()))
                            .flatten()
                            .and_then(|turn| {
                                turn.items
                                    .iter()
                                    .position(|i| matches!(i.kind, Kind::User { .. }))
                            })
                            .map(|i| (conv.turns.len() - 1, i));
                        conv.post("status", json!({"type": "status"}));
                        let picked = matches!(asked, Some("pick-model" | "retry-model"));
                        if ok {
                            if let Some(model) = row["model"].as_str() {
                                conv.model = model.to_string();
                            }
                            if let Some(provider) = row["provider_id"].as_str() {
                                conv.provider = provider.to_string();
                            }
                            if let Some(effort) = row["effort"].as_str() {
                                conv.effort = effort.to_string();
                            }
                            if let Some(fast) = row["fast"].as_bool() {
                                conv.fast = fast;
                            }
                            if row
                                .as_object()
                                .is_some_and(|row| row.contains_key("composite"))
                            {
                                conv.composite = row["composite"].clone();
                            }
                            let limits_key = text_of(&row, "limits_key");
                            if !limits_key.is_empty() {
                                conv.limits = limits_key;
                            }
                            conv.usage.read(&row);
                            conv.trouble = None;
                            clear_unconfigured = true;
                        }
                        if picked {
                            conv.pending_pick = None;
                        }
                        if let (Some(side), Some(at)) = (side, retry)
                            && side == self.at
                            && self.undo.is_none()
                        {
                            self.undo_to(side, at, window, cx);
                            if let Some(undo) = &mut self.undo {
                                undo.retry = true;
                            }
                        }
                    }
                    Some("history") if ok && !conv.running => {
                        if let Some(items) = row["items"].as_array() {
                            let mut turns = model::from_history(items);
                            crate::models::limits::restore(conv.session.as_deref(), &mut turns);
                            crate::code::edited::restore(conv.session.as_deref(), &mut turns);
                            conv.bookmarks = crate::chat::bookmarks::load(conv.session.as_deref());
                            if turns.len() == conv.turns.len() {
                                for (new, old) in turns.iter_mut().zip(&mut conv.turns) {
                                    new.open = old.open;
                                    if old.changed.is_some() {
                                        new.changed = old.changed;
                                        new.edited = std::mem::take(&mut old.edited);
                                    }
                                    for (a, b) in new.items.iter_mut().zip(&old.items) {
                                        a.open = b.open;
                                        a.spread = b.spread;
                                        a.whole = b.whole;
                                    }
                                }
                            }
                            let emptied = conv.emptied;
                            model::still(&mut turns);
                            conv.turns = turns;
                            if emptied {
                                self.keep(cx);
                            }
                        }
                    }
                    Some("context") => {
                        conv.post("status", json!({"type": "status"}));
                    }
                    Some("interrupt") if row["interrupted"] == false => conv.jumping = false,
                    Some("chat_account") if ok => conv.account = row["account"].clone(),
                    Some("status") if ok => {
                        let status = &row["status"];
                        conv.greet(status);
                        conv.ask_jobs();
                        if conv.blank() {
                            let machine = remote::machine(&conv.cwd);
                            usual_status = Some((machine, status.clone()));
                        }
                        let idle = !conv.running
                            && status["turn_in_flight"] != true
                            && status["queued_inputs"].as_u64() == Some(0)
                            && !conv.pending.values().any(|k| *k == "unqueue");
                        if idle && conv.queued.iter().any(|p| p.sent) {
                            conv.halting = false;
                            let mut edits = Vec::new();
                            for mut prompt in std::mem::take(&mut conv.queued) {
                                if !prompt.sent {
                                    conv.queued.push(prompt);
                                    continue;
                                }
                                match prompt.back.take() {
                                    Some(Back::Edit) => edits.push(prompt),
                                    Some(Back::Drop) => {}
                                    Some(Back::Later) => {
                                        prompt.sent = false;
                                        prompt.later = true;
                                        prompt.req = None;
                                        conv.queued.push(prompt);
                                    }
                                    None => {
                                        prompt.sent = false;
                                        prompt.req = None;
                                        conv.queued.push(prompt);
                                    }
                                }
                            }
                            if !edits.is_empty() {
                                self.put_back(key, edits, window, cx);
                            }
                        }
                    }
                    Some("jobs") => self.take_jobs(key, &row, cx),
                    _ => {}
                }
            }
            _ => {}
        }
        if clear_unconfigured {
            self.sign_in.unconfigured = false;
        }
        if let Some((machine, status)) = usual_status {
            self.usual.insert(machine, status);
        }
        if writes {
            self.settle_code(key, window);
        }
        if moves {
            self.mark_move(key);
        }
        if relist {
            self.refresh_sessions(cx);
        }
    }

    pub fn count_changes(&self, key: usize, cx: &mut Context<Self>) {
        let Some(conv) = self.known(key) else {
            return;
        };
        let Some((at, before)) = conv
            .turns
            .last()
            .and_then(|t| Some((t.started, t.before.clone()?)))
        else {
            return;
        };
        let (cwd, tree) = (conv.cwd.clone(), conv.tree.clone());
        let task = cx.background_executor().spawn(async move {
            match tree {
                Some(tree) => {
                    let files = crate::code::edited::counted(&git::diff(&cwd, Some(&tree)));
                    (Some(files.len()), files)
                }
                None if git::top(&cwd).is_none() => (None, Vec::new()),
                None => (Some(git::differing(&before, &git::marks(&cwd))), Vec::new()),
            }
        });
        cx.spawn(async move |this, cx| {
            let (changed, files) = task.await;
            let _ = this.update(cx, |this, cx| {
                let conv = this.by_key(key);
                let turn = conv.and_then(|c| c.turns.iter_mut().find(|t| t.started == at));
                if let Some(turn) = turn {
                    turn.changed = changed;
                    turn.edited.files = files;
                    let session = this.known(key).and_then(|c| c.session.as_deref());
                    let turns = this.known(key).map(|c| c.turns.as_slice());
                    if let Some(turn) = turns.and_then(|t| t.iter().find(|t| t.started == at)) {
                        crate::code::edited::remember(session, turn);
                    }
                    this.sync(cx);
                }
            });
        })
        .detach();
    }

    pub fn mark_changes(&self, key: usize, cx: &mut Context<Self>) {
        let Some(cwd) = self.known(key).map(|c| c.cwd.clone()) else {
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { (git::tree(&cwd), git::marks(&cwd)) });
        cx.spawn(async move |this, cx| {
            let (tree, marks) = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(conv) = this.by_key(key) {
                    conv.tree = tree;
                    this.refresh_changes(cx);
                }
                let turn = this.by_key(key).and_then(|c| c.turns.last_mut());
                if let Some(turn) = turn.filter(|t| t.running) {
                    turn.before = Some(marks);
                }
            });
        })
        .detach();
    }

    pub fn lost(
        &mut self,
        key: usize,
        reason: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rejoins(key, &reason, cx) {
            return;
        }
        let far = self.known(key).is_some_and(|c| remote::far(&c.cwd));
        let taken = !far && reason.contains(follow::TAKEN);
        let reason = match far && reason.contains(follow::TAKEN) {
            true => "This chat is open in another Gray on that machine. Close it there, then open it here again.".into(),
            false => reason,
        };
        if !taken && !reason.is_empty() && self.known(key).is_some_and(|c| c.running) {
            self.tell(key, "Failed".into(), window, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        conv.release();
        conv.apart_until = Some(Instant::now() + follow::APART);
        conv.running = false;
        conv.loading = false;
        conv.ask = None;
        self.undo.take_if(|u| u.key == key);
        let Some(conv) = self.by_key(key) else { return };
        let mut unsent: Vec<Prompt> = Vec::new();
        if conv.turns.last().is_some_and(|t| t.running && !t.confirmed) {
            let turn = conv.turns.pop().unwrap_or_default();
            for item in turn.items {
                if let Kind::User { text, files } = item.kind {
                    unsent.push(Prompt::new(text, files));
                }
            }
        } else if let Some(turn) = conv.turns.last_mut().filter(|t| t.running) {
            let took = model::now().saturating_sub(turn.started);
            turn.finish(false, false, Some(took));
        }
        unsent.append(&mut conv.queued);
        if taken {
            conv.trouble = None;
            if unsent.is_empty() {
                self.refuse(key, "Do this", window, cx);
            }
            for prompt in unsent {
                self.relay(key, prompt, window, cx);
            }
            return;
        }
        conv.trouble = Some(reason);
        self.put_back(key, unsent, window, cx);
    }

    pub fn sync(&mut self, cx: &mut Context<Self>) {
        if self.swap_catalog() {
            self.load_catalog(cx);
        }
        let steps = self.prefs.steps();
        for side in 0..self.talks.len() {
            let rows = match self.known(self.talks[side].key) {
                Some(conv) => model::rows(&conv.turns, steps),
                None => Vec::new(),
            };
            let talk = &mut self.talks[side];
            if rows != talk.rows {
                let head = rows
                    .iter()
                    .zip(&talk.rows)
                    .take_while(|(a, b)| a == b)
                    .count();
                let tail = rows[head..]
                    .iter()
                    .rev()
                    .zip(talk.rows[head..].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                let (list, end) = (&talk.list, talk.rows.len() - tail);
                follow::keep_place(list, &talk.rows, &rows, || {
                    list.splice(head..end, rows.len() - tail - head)
                });
                talk.rows = rows;
            }
            if talk.list.is_following_tail()
                || talk.list.is_scrolled_to_end() != Some(false)
                || talk.rows.len() < talk.seen
            {
                talk.seen = talk.rows.len();
            }
            let key = talk.key;
            if self.seen(key)
                && let Some(id) = self.known(key).and_then(|c| c.session.clone())
                && self.unread.remove(&id)
            {
                self.sidebar_view.opened = Some(id);
                self.keep(cx);
            }
        }
        self.find_again(cx);
        let empty = self.inbox().is_empty();
        let typed = !self.typed_in(0, cx).trim().is_empty();
        self.boxed = self.pages.open.is_none() && (empty || self.boxed && typed);
        self.home &= !self.boxed || self.conv_at(0).blank();
        self.snapshot(cx);
        cx.notify();
    }
}

impl Conv {
    pub fn bare(&self) -> bool {
        self.files.is_empty() && self.notes.is_empty()
    }

    pub fn blank(&self) -> bool {
        self.fresh && !self.emptied && self.turns.is_empty()
    }

    pub fn greeted(&self) -> bool {
        self.reading == 0
    }

    pub fn rested(&self) -> bool {
        self.reading == 0 && self.rest.is_none_or(|until| Instant::now() >= until)
    }

    pub(crate) fn slot(&self) -> String {
        match &self.session {
            Some(id) if !self.blank() => id.clone(),
            _ => {
                let twin = match self.twin {
                    0 => String::new(),
                    n => (n + 1).to_string(),
                };
                format!("new{twin}:{}", self.cwd.display())
            }
        }
    }

    pub fn limits_key(&self) -> String {
        if !self.limits.is_empty() {
            return self.limits.clone();
        }
        match self.provider.is_empty() {
            true => String::new(),
            false => format!("plugin:{}|{}", self.provider, self.model),
        }
    }

    pub fn greet(&mut self, row: &Value) {
        self.model = text_of(row, "model");
        self.effort = text_of(row, "effort");
        self.fast = row["fast"] == true;
        self.composite = row["composite"].clone();
        self.provider = text_of(row, "provider_id");
        self.limits = text_of(row, "limits_key");
        self.account = row["account"].clone();
        self.usage.read(row);
        if row["statuses"].is_object() {
            self.statuses = said(&row["statuses"]);
        }
    }

    pub fn release(&mut self) {
        if let Some(engine) = self.engine.take() {
            engine.end();
        }
        self.halting = false;
        self.stale = false;
        self.late = None;
        self.pending_context = None;
        self.ready = false;
        self.generation = 0;
        self.aside = None;
        self.away = None;
        self.outbox.clear();
        self.pending.clear();
        self.jobs = Jobs::default();
        self.statuses.clear();
        self.pending_pick = None;
        self.pending_pick_id = None;
    }

    pub fn live(&self) -> bool {
        self.engine.is_some()
    }

    pub fn again(&self) {
        if let Some(engine) = &self.engine {
            engine.again();
        }
    }

    pub fn hurry(&self) {
        if let Some(engine) = &self.engine {
            engine.hurry();
        }
    }

    pub fn owes(&self, kind: &str) -> bool {
        self.outbox.iter().any(|(k, _)| *k == kind)
    }

    pub fn welcome(&mut self, hello: &Value) {
        if hello.is_object() {
            self.greet(hello);
        }
        self.ready = true;
        let machine = remote::split(&self.cwd).map(|(m, _)| m);
        self.trouble = (hello["unconfigured"] == true).then(|| match machine {
            Some(machine) => {
                format!("No model is chosen on {machine}. Open the model menu to choose one.")
            }
            None => NO_MODEL.into(),
        });
        for (kind, row) in std::mem::take(&mut self.outbox) {
            self.post(kind, row);
        }
    }

    pub fn post(&mut self, kind: &'static str, row: Value) -> Option<u64> {
        let id = self.engine.as_mut()?.request(row);
        self.pending.insert(id, kind);
        Some(id)
    }

    pub fn turn(&mut self) -> &mut Turn {
        if self.turns.is_empty() {
            self.turns.push(Turn::new(model::now()));
        }
        let last = self.turns.len() - 1;
        &mut self.turns[last]
    }

    pub fn begin(&mut self, row: &Value) {
        self.running = true;
        self.worked = true;
        if let Some(turn) = self.turns.last_mut().filter(|t| t.running && !t.confirmed) {
            turn.confirmed = true;
            if row["req"].is_null()
                && let Some(Kind::User { text, files }) = turn.items.first().map(|i| &i.kind)
            {
                let mut prompt = Prompt::new(text.clone(), files.clone());
                prompt.sent = true;
                let asked = self.pending.iter().find(|(_, kind)| **kind == "prompt");
                prompt.req = asked.map(|(id, _)| *id);
                turn.items.remove(0);
                self.queued.insert(0, prompt);
            }
            turn.heard = model::now();
            return;
        }
        let items = row["items"].as_array();
        let asked = items.and_then(|i| i.first()).map(|i| text_of(i, "text"));
        let command = self.turns.last_mut().filter(|t| {
            t.duration.is_none()
                && matches!(t.items.first().map(|i| &i.kind), Some(Kind::User { text, .. })
                    if text.starts_with('/') && Some(text) == asked.as_ref())
        });
        if let Some(turn) = command {
            turn.running = true;
            return;
        }
        let noted = |t: &&mut Turn| {
            !t.running
                && t.duration.is_none()
                && !t.items.is_empty()
                && t.items.iter().all(|i| matches!(i.kind, Kind::Goal(_)))
        };
        if let Some(turn) = self.turns.last_mut().filter(noted) {
            turn.running = true;
            turn.confirmed = true;
            items.into_iter().flatten().for_each(|i| turn.ask(i));
            return;
        }
        let ago = row["ago"].as_u64().unwrap_or_default();
        let mut turn = Turn::new(model::now().saturating_sub(ago));
        turn.running = true;
        turn.heard = model::now();
        turn.confirmed = true;
        match items {
            Some(items) if items.is_empty() => {
                turn.woke(&text_of(row, "prompt"));
            }
            Some(items) => {
                self.unqueue(&text_of(row, "prompt"));
                items.iter().for_each(|i| turn.ask(i));
            }
            None => {
                let text = text_of(row, "prompt");
                let files = self.unqueue(&text);
                if !turn.woke(&text) {
                    turn.push(Kind::User { text, files });
                }
            }
        }
        crate::models::limits::go_on(self.session.as_deref(), &mut self.turns, &mut turn);
        if let [
            Item {
                kind: Kind::Notice { text: now, .. },
                ..
            },
        ] = &turn.items[..]
            && model::is_resume(now)
            && let Some(prev) = self.turns.last_mut()
        {
            let again = |i: &mut Item| matches!(&i.kind, Kind::Notice { text, .. } if text == now);
            if prev.items.pop_if(again).is_some() && prev.items.is_empty() {
                self.turns.pop();
            }
        }
        self.turns.push(turn);
    }

    pub fn notice(
        &mut self,
        level: Level,
        text: String,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Gray>,
    ) {
        let text = slash::readable(&text);
        let text = if level == Level::Info {
            model::woken(&text).unwrap_or(text)
        } else {
            text
        };
        if text.trim().is_empty() {
            self.spoke = true;
            return;
        }
        let quiet = self
            .pending
            .values()
            .any(|k| matches!(*k, "set_model" | "pick-model" | "retry-model" | "context"));
        if quiet && level == Level::Info {
            return;
        }
        if let Some(note) = model::GoalNote::read(&text) {
            if model::GoalNote::repeat(&mut self.turns, &note) {
                return;
            }
            let ended = !self.running
                && note.id.is_empty()
                && self
                    .turns
                    .last()
                    .and_then(|t| t.items.last())
                    .is_some_and(|i| !matches!(i.kind, Kind::User { .. }));
            if ended {
                self.turns.push(Turn::new(model::now()));
            }
            self.turn().push(Kind::Goal(note));
            return;
        }
        if (self.rewriting || quiet) && !self.running {
            window.push_notification(Notification::new().message(text), cx);
            return;
        }
        if level == Level::Info && crate::models::limits::carried_on(&mut self.turns, &text) {
            crate::models::limits::remember(self.session.as_deref(), &self.turns);
            return;
        }
        if level == Level::Info
            && crate::models::limits::took_over(self.session.as_deref(), &mut self.turns, &text)
        {
            return;
        }
        if level == Level::Info
            && model::is_resume(&text)
            && self.turns.last().and_then(|t| t.items.last()).is_some_and(
                |i| matches!(&i.kind, Kind::Notice { text: prev, .. } if prev == &text),
            )
        {
            return;
        }
        let turn = self.turn();
        if level == Level::Info && text.starts_with(FRESH) {
            turn.push(Kind::Fresh);
            return;
        }
        if matches!(turn.items.last().map(|i| &i.kind), Some(Kind::Fresh))
            && text.starts_with(['❯', '›', '>'])
        {
            return;
        }
        if retry
            && let Some(Kind::Notice { text: old, .. }) = turn.items.last_mut().map(|i| &mut i.kind)
        {
            *old = text;
            return;
        }
        let retried = |i: &&mut Item| {
            matches!(
                i.kind,
                Kind::Notice {
                    level: Level::Warn,
                    ..
                }
            )
        };
        match turn.items.last_mut().filter(retried) {
            Some(last) if level == Level::Error && crate::models::limits::reached(&text) => {
                last.kind = Kind::Notice { level, text };
            }
            _ => turn.push(Kind::Notice { level, text }),
        }
        crate::models::limits::note(&mut self.turns, &self.provider);
        crate::models::limits::remember(self.session.as_deref(), &self.turns);
    }
}

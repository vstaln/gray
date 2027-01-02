use super::*;

impl Gray {
    pub fn typed_in(&self, side: usize, cx: &App) -> String {
        self.talks[side].composer.read(cx).value().to_string()
    }

    pub fn focus_composer(&self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.talks[side]
            .composer
            .update(cx, |c, cx| c.focus(window, cx));
    }

    pub(crate) fn redraft(&mut self, slot: String, text: String, cx: &mut Context<Self>) {
        if self.draft(&slot) == text {
            return;
        }
        if text.is_empty() {
            self.drafts.remove(&slot);
        } else {
            self.drafts.insert(slot, json!(text));
        }
        self.keep(cx);
    }

    pub(crate) fn draft(&self, slot: &str) -> &str {
        self.drafts
            .get(slot)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn fill(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .picking
            .picker
            .as_ref()
            .is_some_and(|p| p.kind.inline())
        {
            self.picking.picker = None;
        }
        self.talks[self.at].composer.update(cx, |c, cx| {
            c.set_value(text.to_string(), window, cx);
            c.set_selected_range(text.len()..text.len(), cx);
            let line = text.matches('\n').count() as u32;
            let last = text.rsplit('\n').next().unwrap_or_default();
            let column = last.encode_utf16().count() as u32;
            c.set_cursor_position(Position::new(line, column), window, cx);
            c.focus(window, cx);
        });
        self.remember(self.at, cx);
    }

    pub fn mention(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        let before = value.get(..cursor).unwrap_or(&value);
        let after = value.get(cursor..).unwrap_or_default();
        let start = before.rfind(char::is_whitespace).map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        });
        let (kept, token) = before.split_at(start);
        let joint = if token.starts_with('@') { "" } else { token };
        let gap = if joint.is_empty() { "" } else { " " };
        let head = format!("{kept}{joint}{gap}@{path} ");
        self.fill(&format!("{head}{}", after.trim_start()), window, cx);
    }

    pub fn browse(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) if folder => {
                    if let Some(path) = paths.into_iter().next() {
                        this.act(Act::Folder(path), window, cx);
                    }
                }
                Ok(Ok(Some(paths))) => this.attach(&paths, window, cx),
                Ok(Err(_)) => complain(
                    match folder {
                        true => "The file chooser could not be opened. Type the folder's path instead.",
                        false => "The file chooser could not be opened. Drop the file on the window, or type @ and its name.",
                    }
                    .into(),
                    window,
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    pub fn browse_extra(&mut self, moves: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.into_iter().next() {
                        match moves {
                            true => this.move_chat(&folder.display().to_string(), window, cx),
                            false => this.set_folder(folder, true, window, cx),
                        }
                    }
                }
                Ok(Err(_)) => complain(
                    "The file chooser could not be opened. Type the folder's path instead.".into(),
                    window,
                    cx,
                ),
                _ => {}
            });
        })
        .detach();
    }

    pub fn attach(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if self.send_files(paths, window, cx) {
            return;
        }
        if let [folder] = paths
            && folder.is_dir()
            && self.conv().turns.is_empty()
            && !self.conv().loading
        {
            return self.act(Act::Folder(folder.clone()), window, cx);
        }
        for path in paths {
            if parcel::picture(path) {
                let files = &mut self.conv_mut().files;
                if !files.contains(path) {
                    files.push(path.clone());
                }
            } else {
                let cwd = self.conv().cwd.clone();
                let shown = path
                    .strip_prefix(&cwd)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                self.mention(&shown, window, cx);
            }
        }
        self.sync(cx);
    }

    pub fn detach(&mut self, side: usize, at: usize, cx: &mut Context<Self>) {
        self.at = side;
        self.conv_mut().files.remove(at);
        self.sync(cx);
    }

    pub fn paste(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut taken = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let dir = crate::data_dir().join("pasted");
                    let ext = match image.format {
                        ImageFormat::Jpeg => "jpg",
                        ImageFormat::Webp => "webp",
                        ImageFormat::Gif => "gif",
                        ImageFormat::Png => "png",
                        _ => continue,
                    };
                    let path = dir.join(format!("{}.{ext}", model::now()));
                    if std::fs::create_dir_all(&dir)
                        .and_then(|_| std::fs::write(&path, &image.bytes))
                        .is_ok()
                    {
                        self.attach(&[path], window, cx);
                        taken = true;
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.attach(paths.paths(), window, cx);
                    taken = true;
                }
                ClipboardEntry::String(said) => {
                    taken |= self.paste_long(said.text(), window, cx);
                }
            }
        }
        taken
    }

    pub fn cold(&self, side: usize) -> Option<String> {
        let conv = self.conv_at(side);
        if !self.prefs.flag(&["warn_cold"], true) {
            return None;
        }
        conv.usage.cold(&conv.provider, &conv.model)
    }

    pub fn holds_cold(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let resend = match text.starts_with('/') {
            false => Some(Resend::Message),
            true => retries(text).then_some(Resend::Retry),
        };
        let held = resend.filter(|resend| {
            self.conv().warned != Some(*resend)
                && !self.held_elsewhere(self.conv().key)
                && self.cold(self.at).is_some()
        });
        self.conv_mut().warned = held;
        if held.is_some() {
            self.picking.picker = None;
            cx.notify();
        }
        held.is_some()
    }

    pub fn send_anyway(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.conv().warned == Some(Resend::Retry) && !retries(&self.typed_in(side, cx)) {
            self.act(Act::Slash("retry".into()), window, cx)
        } else {
            self.submit(window, cx)
        }
    }

    pub fn carry_on(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        if self.awaits_files(false, window, cx) {
            return;
        }
        let mut line = format!("continue {}", self.typed_in(side, cx).trim());
        let conv = self.conv_mut();
        conv.warned = None;
        for file in std::mem::take(&mut conv.files) {
            let file = remote::split(&file).map_or(file, |(_, path)| path);
            line.push_str(&format!("\n{}", file.display()));
        }
        self.fill("", window, cx);
        self.run_command(&line, window, cx);
        self.sync(cx);
        let talk = &mut self.talks[side];
        talk.slack = px(0.);
        talk.place = None;
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
    }

    pub fn choose(&mut self, side: usize, said: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        self.conv_mut().offer_picks = (0, Vec::new());
        let draft = self.typed_in(side, cx);
        if draft.trim().is_empty() {
            self.fill(said, window, cx);
            return self.submit(window, cx);
        }
        let files = std::mem::take(&mut self.conv_mut().files);
        self.fill(said, window, cx);
        self.submit(window, cx);
        if self.typed_in(side, cx).is_empty() {
            self.conv_mut().files = files;
            self.fill(&draft, window, cx);
            return self.sync(cx);
        }
        self.stash_away(draft, files, window, cx);
    }

    pub fn pick_offer(
        &mut self,
        side: usize,
        total: usize,
        said: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if total <= 1 {
            return self.choose(side, said, window, cx);
        }
        self.at = side;
        let conv = self.conv_mut();
        let turn_count = conv.turns.len();
        if conv.offer_picks.0 != turn_count {
            conv.offer_picks = (turn_count, Vec::new());
        }
        conv.offer_picks.1.push(said.to_string());
        if conv.offer_picks.1.len() < total {
            return self.sync(cx);
        }
        let combined = conv
            .offer_picks
            .1
            .iter()
            .enumerate()
            .map(|(i, answer)| format!("{}. {answer}", i + 1))
            .collect::<Vec<_>>()
            .join("\n");
        self.choose(side, &combined, window, cx);
    }

    pub fn offer_back(&mut self, side: usize, cx: &mut Context<Self>) {
        self.at = side;
        let conv = self.conv_mut();
        if conv.offer_picks.0 == conv.turns.len() {
            conv.offer_picks.1.pop();
        }
        self.sync(cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finish_job(true, cx) {
            return;
        }
        self.keep_note(cx);
        let named = |line: &str| self.route(line).is_some();
        let typed = self.typed_in(self.at, cx).trim().to_string();
        let exact = typed.strip_prefix('/').is_some_and(named);
        let arg_empty = typed.split_once(char::is_whitespace).is_none();
        let choosing = |p: &Picker| {
            p.kind.inline()
                && !(p.slash_cmd.is_none() && exact && p.at == 0)
                && !(p.slash_cmd.is_some() && arg_empty && p.at == 0)
        };
        if self.picking.picker.as_ref().is_some_and(choosing) && self.accept(window, cx) {
            return;
        }
        let text = self.talks[self.at]
            .composer
            .read(cx)
            .value()
            .trim()
            .to_string();
        if text.is_empty() && self.conv().bare() || self.conv().loading {
            return;
        }
        if self.adrift(self.conv().key, window, cx) {
            return;
        }
        if self.awaits_files(true, window, cx) || self.holds_cold(&text, cx) {
            return;
        }
        if self.isolating(&text, window, cx) {
            return;
        }
        self.recall = None;
        recall::record(&text, &self.conv().files);
        self.bring_back(self.conv().key, cx);
        if self.steer(self.conv().key, text.clone(), window, cx) {
            return self.sync(cx);
        }
        if let Some(line) = text.strip_prefix('/') {
            let name = line.split_whitespace().next().unwrap_or_default();
            let asked = !name.is_empty() && !name.contains('/');
            let route = self.route(line);
            if let Some(route) = route.or(asked.then_some(Route::Engine)) {
                if matches!(route, Route::Engine) {
                    let key = self.talks[self.at].key;
                    if self.refuse(key, &format!("Run /{name}"), window, cx) {
                        return;
                    }
                }
                self.picking.picker = None;
                self.fill("", window, cx);
                self.ran(name.to_lowercase(), cx);
                match route {
                    Route::Window(act) => return self.act(act, window, cx),
                    Route::Engine => self.run_command(line, window, cx),
                    Route::Terminal => {
                        let said = slash::needs_terminal(line);
                        window.push_notification(Notification::new().message(said), cx);
                    }
                }
                self.sync(cx);
                return;
            }
        }
        let key = self.talks[self.at].key;
        let held = self.held_elsewhere(key);
        if self.sign_in.unconfigured && !held {
            let linked = crate::models::accounts::rows(&self.catalog["providers"])
                .any(|p| p["connected"] == true);
            if linked {
                return self.act(Act::Pick(Kinds::Models), window, cx);
            }
            return self.need_provider(window, cx);
        }
        if !held && !self.ensure_engine(key, window, cx) {
            self.sync(cx);
            return;
        }
        self.home = false;
        let side = self.at;
        let conv = self.conv_mut();
        let files = std::mem::take(&mut conv.files);
        let text = changes::told(text, &std::mem::take(&mut conv.notes));
        let prompt = Prompt::new(text, files);
        if held {
            self.fill("", window, cx);
            self.relay(key, prompt, window, cx);
        } else if conv.running {
            if conv.halting && conv.turns.last().is_some_and(|t| t.confirmed) {
                conv.halting = false;
                conv.jumping = true;
            }
            conv.queued.push(prompt);
            conv.tray.scroll_to_bottom();
            conv.pass_all();
            self.fill("", window, cx);
        } else {
            self.fill("", window, cx);
            self.ask_model(key, prompt, window, cx);
        }
        self.sync(cx);
        let talk = &mut self.talks[side];
        talk.slack = px(0.);
        talk.place = None;
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
    }

    pub fn ask_model(
        &mut self,
        key: usize,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.known(key).is_some_and(Conv::blank) {
            self.depart(key, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        let Prompt { text, files, .. } = prompt;
        let row = json!({"type": "prompt", "text": text, "attachments": files});
        let mut turn = Turn::new(model::now());
        turn.running = true;
        turn.push(Kind::User { text, files });
        conv.turns.push(turn);
        conv.running = true;
        conv.worked = true;
        if conv.follow == Follow::Shut {
            conv.follow = Follow::Idle;
        }
        self.mark_changes(key, cx);
        self.send(key, "prompt", row, window, cx);
    }

    pub fn tell(&self, key: usize, said: String, window: &Window, cx: &App) {
        if window.is_window_active() || !plugins::owned(Owner::Notify) {
            return;
        }
        if let Some(conv) = self.known(key) {
            if self.prefs.flag(&["sound"], false) {
                crate::system::chime::ring(window, cx);
            }
            if !self.prefs.notify() {
                return;
            }
            cx.show_system_notification(SystemNotification {
                tag: key.to_string().into(),
                title: self.title_of(conv).into(),
                body: said.into(),
                actions: Vec::new(),
            });
        }
    }

    pub fn after_turn(
        &mut self,
        key: usize,
        normal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.by_key(key) else { return };
        let normal = std::mem::take(&mut conv.jumping) || normal;
        if !normal {
            let (sent, unsent) = std::mem::take(&mut conv.queued)
                .into_iter()
                .partition(|p| p.sent);
            conv.queued = sent;
            conv.halting &= !conv.queued.is_empty();
            self.put_back(key, unsent, window, cx);
            return;
        }
        conv.halting = false;
        if let Some(size) = conv.pending_context.take() {
            let row = json!({"type": "command", "line": format!("/context {size}")});
            self.send(key, "context", row, window, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        if !conv.queued.is_empty() && conv.queued.iter().all(|p| !p.sent) {
            let next = conv.queued.remove(0);
            match next.text.strip_prefix('/').filter(|_| next.command) {
                Some(line) => self.order(key, line, window, cx),
                None => self.ask_model(key, next, window, cx),
            }
        } else {
            self.recycle_stale(window, cx);
            self.maybe_auto_restart(window, cx);
        }
    }

    pub fn send(
        &mut self,
        key: usize,
        kind: &'static str,
        row: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ensure_engine(key, window, cx) {
            return false;
        }
        if let Some(conv) = self.by_key(key) {
            if conv.ready {
                conv.post(kind, row);
            } else {
                conv.outbox.push((kind, row));
            }
        }
        true
    }

    pub fn send_now(&mut self, side: usize, q: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = side;
        let key = self.talks[side].key;
        let conv = self.conv_mut();
        if !conv.ready {
            return;
        }
        if !conv.running {
            let Some(prompt) = conv.queued.get(q) else {
                return;
            };
            if prompt.relay.is_some() {
                return;
            }
            let prompt = conv.queued.remove(q);
            conv.halting = false;
            match prompt.text.strip_prefix('/').filter(|_| prompt.command) {
                Some(line) => self.order(key, line, window, cx),
                None => self.ask_model(key, prompt, window, cx),
            }
            self.sync(cx);
            return;
        }
        let command = conv.queued.get(q).is_some_and(|p| p.command);
        if command {
            let prompt = conv.queued.remove(q);
            conv.queued.insert(0, prompt);
        } else {
            conv.pass(q);
        }
        if command || conv.queued.get(q).is_some_and(|p| p.sent) {
            conv.jumping = true;
            let row = if command {
                Some(json!({"type": "interrupt"}))
            } else {
                conv.queued
                    .get(q)
                    .map(|prompt| match prompt.req.filter(|_| prompt.steers()) {
                        Some(req) => json!({"type": "interrupt", "steer": req}),
                        None => json!({"type": "interrupt"}),
                    })
            };
            if let Some(row) = row {
                conv.post("interrupt", row);
            }
        }
        self.sync(cx);
    }

    pub fn defer(&mut self, side: usize, q: usize, cx: &mut Context<Self>) {
        self.at = side;
        let conv = self.conv_mut();
        let Some(prompt) = conv.queued.get_mut(q) else {
            return;
        };
        if prompt.sent {
            conv.recall(&[q], Back::Later);
        } else {
            prompt.later = !prompt.later;
            conv.pass_all();
        }
        self.sync(cx);
    }

    pub fn taken_back(
        &mut self,
        key: usize,
        row: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.by_key(key) else { return };
        let removed = row["removed"].as_array().cloned().unwrap_or_default();
        let idle = !conv.running;
        let mut edits = Vec::new();
        for mut prompt in std::mem::take(&mut conv.queued) {
            let mine = prompt.req.is_some_and(|req| removed.contains(&json!(req)));
            let back = prompt.back.take();
            match back.filter(|_| mine || idle) {
                Some(Back::Edit) => edits.push(prompt),
                Some(Back::Drop) => {}
                Some(Back::Later) => {
                    prompt.sent = false;
                    prompt.later = true;
                    prompt.req = None;
                    conv.queued.push(prompt);
                }
                None => conv.queued.push(prompt),
            }
        }
        let edited = !edits.is_empty();
        self.put_back(key, edits, window, cx);
        if let Some(side) = self.side_of(key).filter(|_| edited) {
            self.focus_composer(side, window, cx);
        }
        if idle {
            self.after_turn(key, true, window, cx);
        }
        self.sync(cx);
    }

    pub fn edit_queued(
        &mut self,
        side: usize,
        q: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let key = self.talks[side].key;
        let command = self.conv().queued.get(q).is_some_and(|p| p.command);
        if command && !self.typed_in(side, cx).trim().is_empty() {
            let said = "Send or clear the message in the box first.";
            return window.push_notification(Notification::new().message(said), cx);
        }
        self.conv_mut().recall(&[q], Back::Edit);
        if let Some(prompt) = self.unsent(q) {
            self.put_back(key, vec![prompt], window, cx);
            self.focus_composer(side, window, cx);
        }
        self.sync(cx);
    }

    pub fn drop_queued(&mut self, side: usize, q: usize, cx: &mut Context<Self>) {
        self.at = side;
        self.conv_mut().recall(&[q], Back::Drop);
        self.unsent(q);
        self.sync(cx);
    }

    pub fn move_queued(&mut self, side: usize, q: usize, delta: isize, cx: &mut Context<Self>) {
        self.at = side;
        let conv = self.conv_mut();
        let target = q as isize + delta;
        if target < 0 || (target as usize) >= conv.queued.len() {
            return;
        }
        let target = target as usize;
        let movable = |p: &Prompt| !p.passing() && !p.sent && p.relay.is_none();
        if movable(&conv.queued[q]) && movable(&conv.queued[target]) {
            conv.queued.swap(q, target);
            self.sync(cx);
        }
    }

    pub fn unsent(&mut self, q: usize) -> Option<Prompt> {
        let conv = self.conv_mut();
        let session = conv.session.clone().unwrap_or_default();
        let idle = !conv.running;
        let queued = &mut conv.queued;
        let mine = match queued.get(q)? {
            p if p.sent => p.req.is_none() && idle,
            Prompt { relay: None, .. } => true,
            Prompt {
                relay: Some(Relay::Waiting(id)),
                ..
            } => live::withdraw(&session, id),
            _ => false,
        };
        mine.then(|| queued.remove(q))
    }

    pub fn continues(&self, line: &str) -> Option<String> {
        let mut words = line.split_whitespace();
        words.next().filter(|name| *name == "continue")?;
        let conv = self.conv();
        let named = words.next();
        let named = named.and_then(|id| self.sessions.iter().find(|s| s.id == id));
        let latest = || {
            self.sessions
                .iter()
                .filter(|s| conv.blank() && s.cwd == conv.cwd)
                .filter(|s| !self.archived.contains(&s.id) && self.main.as_ref() != Some(&s.id))
                .max_by_key(|s| s.at)
        };
        let chat = named.or_else(latest)?;
        (conv.session.as_ref() != Some(&chat.id)).then(|| chat.id.clone())
    }

    pub fn run_command(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.talks[self.at].key;
        self.home = false;
        let line = line.trim();
        let name = line.split_whitespace().next().unwrap_or_default();
        if let Some(chat) = self.continues(line) {
            return self.page_run_in(chat, format!("/{line}"), window, cx);
        }
        if self.refuse(key, &format!("Run /{name}"), window, cx) {
            return;
        }
        self.bring_back(key, cx);
        if name == "btw" {
            let row = json!({"type": "command", "line": format!("/{line}")});
            if self.send(key, "btw", row, window, cx) {
                let conv = self.conv_mut();
                conv.worked = true;
                conv.btw = Some(format!("Asking… {}", line[name.len()..].trim()));
            }
            return;
        }
        let conv = self.conv_mut();
        if !conv.running {
            return self.order(key, line, window, cx);
        }
        if REWRITES.contains(&name) {
            window.push_notification(
                Notification::new().message("Stop the current turn first."),
                cx,
            );
            return;
        }
        conv.queued.push(Prompt::command(line));
        conv.tray.scroll_to_bottom();
    }

    pub fn order(&mut self, key: usize, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = line.split_whitespace().next().unwrap_or_default();
        let rewrites = REWRITES.contains(&name);
        if !rewrites && self.known(key).is_some_and(Conv::blank) {
            self.depart(key, cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        conv.rewriting = rewrites;
        conv.emptied |= rewrites && !conv.turns.is_empty();
        conv.spoke = false;
        conv.worked = true;
        if !rewrites {
            let mut turn = Turn::new(model::now());
            turn.confirmed = true;
            turn.push(Kind::User {
                text: format!("/{line}"),
                files: Vec::new(),
            });
            conv.turns.push(turn);
        }
        let row = json!({"type": "command", "line": format!("/{line}")});
        self.send(key, "command", row, window, cx);
    }

    pub fn prepare_reply(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.known(key).and_then(|c| c.ask.as_ref()) else {
            return;
        };
        let masked = ask.question()["masked"] == true;
        let hint = if ask.open() {
            "Your answer"
        } else {
            "Something else"
        };
        ask.reply.clone().update(cx, |r, cx| {
            r.set_masked(masked, window, cx);
            r.set_placeholder(hint, window, cx);
            r.set_value("", window, cx);
        });
    }

    pub fn typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(self.at, cx);
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        if value.trim().is_empty() && self.conv().files.is_empty() {
            self.conv_mut().warned = None;
        }
        if !value.is_empty() && self.conv().session.is_none() && !self.conv().loading {
            self.ensure_engine(self.talks[self.at].key, window, cx);
        }
        let before = value.get(..cursor).unwrap_or(&value);
        let token = before
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let inline = if let Some((slash_cmd, query)) = slash::input(&value, cursor) {
            if self.picking.commands.is_empty() && !self.cataloguing {
                self.load_catalog(cx);
            }
            match slash_cmd {
                Some(cmd) => self.has_slash_args(&cmd, &query).then_some((
                    Kinds::Slash,
                    Some(cmd),
                    query,
                    value.as_str(),
                )),
                None => Some((Kinds::Slash, None, query, value.as_str())),
            }
        } else {
            token
                .strip_prefix('@')
                .map(|path| (Kinds::Files, None, path.to_string(), token))
        };
        let Some((kind, slash_cmd, query, key)) =
            inline.filter(|(_, _, _, k)| self.picking.dismissed != *k)
        else {
            if self
                .picking
                .picker
                .as_ref()
                .is_some_and(|p| p.kind.inline())
            {
                self.picking.picker = None;
            }
            if value.is_empty() || (!value.starts_with('/') && token.is_empty()) {
                self.picking.dismissed.clear();
            }
            self.sync(cx);
            return;
        };
        let _ = key;
        if kind == Kinds::Files {
            self.load_files(cx);
        }
        if self
            .picking
            .picker
            .as_ref()
            .is_none_or(|p| p.kind != kind || p.slash_cmd != slash_cmd)
        {
            let all = match kind {
                Kinds::Slash => self.slash_choices(slash_cmd.as_deref()),
                _ => self.choices(kind, cx),
            };
            self.picking.picker = Some(Picker {
                retry_turn: None,
                kind,
                slash_cmd,
                all,
                shown: Vec::new(),
                at: 0,
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
        }
        self.narrow(&query, cx);
    }

    pub fn settle_ghosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..self.talks.len() {
            let ghost = self
                .known(self.talks[side].key)
                .and_then(|c| c.ghost.clone());
            let talk = &mut self.talks[side];
            if talk.offered == ghost {
                continue;
            }
            let hint = match &ghost {
                Some(text) => format!("{text}  (Tab)"),
                None => ASK.to_string(),
            };
            talk.offered = ghost;
            talk.composer.clone().update(cx, |c, cx| {
                c.set_placeholder(hint, window, cx);
            });
        }
    }

    pub fn take_ghost(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let talk = &self.talks[self.at];
        let composer = talk.composer.read(cx);
        if !composer.value().is_empty() || !composer.focus_handle(cx).is_focused(window) {
            return false;
        }
        let key = talk.key;
        let Some(text) = self.by_key(key).and_then(|c| c.ghost.take()) else {
            return false;
        };
        self.fill(&text, window, cx);
        cx.notify();
        true
    }

    pub fn complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slash = self
            .picking
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Slash)
            .and_then(|p| p.shown.get(p.at))
            .filter(|c| {
                matches!(c.act, Act::Slash(_))
                    || c.title
                        .strip_prefix('/')
                        .is_some_and(|n| self.picking.command_args.contains_key(&n.to_lowercase()))
            })
            .map(|c| c.title.clone());
        match slash {
            Some(title) => {
                self.picking.picker = None;
                self.fill(&format!("{title} "), window, cx);
                self.typed(window, cx);
            }
            None => {
                self.accept(window, cx);
            }
        }
    }
}

impl Conv {
    pub fn queue(&mut self, kind: &'static str, row: Value) {
        if self.ready {
            self.post(kind, row);
        } else {
            self.outbox.push((kind, row));
        }
    }

    pub fn answers(&mut self, row: &Value) -> Option<&'static str> {
        let id = row["id"].as_u64().filter(|_| row["type"] == "result")?;
        let kind = self.pending.get(&id).copied();
        if kind == Some("aside") {
            self.pending.remove(&id);
        }
        kind
    }

    pub fn near(&self) -> bool {
        self.engine.as_ref().is_some_and(Engine::near)
    }

    pub fn carried(&self) -> bool {
        self.ready
            && self.outbox.is_empty()
            && (self.session.is_some() || !self.running)
            && self.engine.as_ref().is_some_and(Engine::settled)
    }

    pub fn sent_already(&mut self, text: String, files: Vec<PathBuf>) {
        let req = self.pending.iter().find(|(_, k)| **k == "prompt");
        let mut prompt = Prompt::new(text, files);
        prompt.req = req.map(|(id, _)| *id);
        prompt.sent = true;
        self.queued.insert(0, prompt);
    }

    pub fn pass(&mut self, q: usize) {
        if !self.running || !self.ready {
            return;
        }
        let Some(prompt) = self.queued.get(q) else {
            return;
        };
        if prompt.sent || prompt.relay.is_some() {
            return;
        }
        let row = json!({"type": "steer", "text": prompt.text, "attachments": prompt.files});
        let req = self.post("steer", row);
        let prompt = &mut self.queued[q];
        prompt.sent = req.is_some();
        prompt.req = req;
    }

    pub fn pass_all(&mut self) {
        for q in 0..self.queued.len() {
            if self.queued[q].steers() && !self.queued[q].later {
                self.pass(q);
            }
        }
    }

    pub fn recall(&mut self, which: &[usize], back: Back) {
        let mut requests = Vec::new();
        for q in which {
            if let Some(prompt) = self.queued.get_mut(*q).filter(|p| p.sent)
                && let Some(req) = prompt.req
            {
                prompt.back = Some(back);
                requests.push(req);
            }
        }
        if !requests.is_empty() {
            self.post("unqueue", json!({"type": "unqueue", "requests": requests}));
        }
    }

    pub fn unqueue(&mut self, text: &str) -> Vec<PathBuf> {
        let exact = |q: &Prompt| q.sent && q.text.trim() == text.trim();
        if let Some(at) = self.queued.iter().position(exact) {
            return self.queued.remove(at).files;
        }
        let mut files = Vec::new();
        self.queued.retain_mut(|q| {
            let used = q.sent && text.contains(&q.text);
            if used {
                files.append(&mut q.files);
            }
            !used
        });
        files
    }
}

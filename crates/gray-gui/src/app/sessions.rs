use super::*;

pub struct SidebarView {
    pub sidebar: bool,
    pub sidebar_width: f32,
    pub show_archived: bool,
    pub show_snoozed: bool,
    pub pinned: Vec<String>,
    pub renaming: Option<(String, Entity<InputState>, Subscription)>,
    pub renaming_tab: bool,
    pub menu: Option<String>,
    /// The finished chat just opened. It stays under "Done" while it is open,
    /// so that a click does not move the row it lands on.
    pub opened: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    Asks,
    Runs,
    Done,
    Cut,
    Rests,
}

impl Gray {
    pub fn conv(&self) -> &Conv {
        self.conv_at(self.at)
    }

    pub fn conv_at(&self, side: usize) -> &Conv {
        self.convs
            .iter()
            .find(|c| c.key == self.talks[side].key)
            .unwrap_or(&self.convs[0])
    }

    pub fn conv_mut(&mut self) -> &mut Conv {
        let key = self.talks[self.at].key;
        let at = self.convs.iter().position(|c| c.key == key).unwrap_or(0);
        &mut self.convs[at]
    }

    pub fn new_key(&mut self) -> usize {
        self.keys += 1;
        self.keys
    }

    pub fn known(&self, key: usize) -> Option<&Conv> {
        self.convs.iter().find(|c| c.key == key)
    }

    pub fn by_key(&mut self, key: usize) -> Option<&mut Conv> {
        self.convs.iter_mut().find(|c| c.key == key)
    }

    pub fn watch_sessions(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(ids) = this.update(cx, |this, _| {
                    let sessions = this.convs.iter().filter_map(|c| c.session.clone());
                    sessions.collect::<Vec<_>>()
                }) else {
                    break;
                };
                let scan = cx.background_executor().spawn(async move {
                    let titles: Vec<(String, Option<String>)> = ids
                        .into_iter()
                        .map(|id| {
                            let title = live::title(&id);
                            (id, title)
                        })
                        .collect();
                    (crate::chat::live::scan(), titles)
                });
                let (live, titles) = scan.await;
                let there = this.update(cx, |this, cx| {
                    for (id, title) in titles {
                        let changed = match title {
                            Some(title) => {
                                this.titles.insert(id, title.clone()).as_ref() != Some(&title)
                            }
                            None => this.titles.remove(&id).is_some(),
                        };
                        if changed {
                            cx.notify();
                        }
                    }
                    if this.live != live {
                        let moved = |id: &&String| this.live.get(*id) != live.get(*id);
                        let mut moved = this.live.keys().chain(live.keys()).filter(moved);
                        let listed = moved.any(|id| !crate::chat::live::helper(id));
                        this.live = live;
                        if listed {
                            this.refresh_sessions(cx);
                        } else {
                            this.sync(cx);
                        }
                        cx.notify();
                    }
                });
                if there.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    pub fn open_elsewhere(&self, id: &str) -> Option<bool> {
        let mine = self.of_session(id).is_some_and(|c| c.engine.is_some());
        let live = self.live.get(id).copied();
        live.or_else(|| self.machines.working(id)).filter(|_| !mine)
    }

    pub fn working_elsewhere(&self, side: usize) -> bool {
        let session = self.conv_at(side).session.as_ref();
        session.is_some_and(|id| self.open_elsewhere(id) == Some(true))
    }

    pub fn of_session(&self, id: &str) -> Option<&Conv> {
        self.convs.iter().find(|c| c.session.as_deref() == Some(id))
    }

    pub fn side_of(&self, key: usize) -> Option<usize> {
        self.talks.iter().position(|t| t.key == key)
    }

    pub fn seen(&self, key: usize) -> bool {
        !self.home && self.settings.is_none() && self.side_of(key).is_some()
    }

    pub fn remember(&mut self, side: usize, cx: &mut Context<Self>) {
        let text = self.typed_in(side, cx);
        let key = self.talks[side].key;
        let Some(slot) = self.known(key).map(Conv::slot) else {
            return;
        };
        self.redraft(slot, text, cx);
    }

    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let queued = this.update(cx, |this, _| prefs::queue(unsent(), this.unsent_row()));
            if queued.is_ok() {
                cx.background_executor()
                    .spawn(async { prefs::flush() })
                    .detach();
            }
        }));
    }

    pub(crate) fn keep_now(&self) -> Result<(), String> {
        prefs::queue(unsent(), self.unsent_row());
        prefs::flush()
    }

    pub fn unsent_row(&self) -> Map<String, Value> {
        let mut row = Map::new();
        row.insert("drafts".into(), Value::Object(self.drafts.clone()));
        row.insert("unread".into(), json!(self.unread));
        let emptied: Map<String, Value> = self
            .convs
            .iter()
            .filter(|c| c.emptied && c.turns.is_empty())
            .filter_map(|c| Some((c.session.clone()?, json!(c.cwd))))
            .collect();
        row.insert("emptied".into(), Value::Object(emptied));
        row
    }

    pub fn inbox(&self) -> Inbox {
        let mut out = Inbox::default();
        let mut convs: Vec<&Conv> = self.convs.iter().collect();
        convs.sort_by_key(|c| std::cmp::Reverse(c.turns.last().map_or(0, |t| t.started)));
        for conv in convs {
            if conv.ask.is_some() {
                out.waiting.push(conv.key);
            } else if conv.running {
                out.working.push(conv.key);
            }
        }
        out.finished = self
            .sessions
            .iter()
            .filter(|s| self.unread.contains(&s.id))
            .filter(|s| self.of_session(&s.id).is_none_or(|c| !c.running))
            .map(|s| s.id.clone())
            .collect();
        out
    }

    pub fn main_at(&self, side: usize) -> bool {
        let conv = self.conv_at(side);
        self.making == Some(conv.key) || conv.session.is_some() && conv.session == self.main
    }

    pub fn title_of(&self, conv: &Conv) -> String {
        if self.making == Some(conv.key) || conv.session.is_some() && conv.session == self.main {
            return "General".into();
        }
        if let Some(sub) = self.subagent(conv) {
            return sub.name.clone();
        }
        let listed = self
            .sessions
            .iter()
            .find(|s| conv.session.as_deref() == Some(&s.id))
            .map(|s| s.title.clone())
            .filter(|t| t != "Untitled");
        listed
            .or_else(|| self.titles.get(conv.session.as_deref()?).cloned())
            .or_else(|| {
                conv.turns
                    .iter()
                    .flat_map(|t| &t.items)
                    .find_map(|i| match &i.kind {
                        Kind::User { text, .. } => Some(text.lines().next()?.to_string()),
                        _ => None,
                    })
            })
            .unwrap_or_else(|| "New chat".into())
    }

    pub fn when(&self, conv: &Conv) -> String {
        let listed = self
            .sessions
            .iter()
            .find(|s| conv.session.as_deref() == Some(&s.id));
        let started = conv.turns.last().map_or(0, |t| t.started);
        clock(listed.map_or(started, |s| s.at.max(started)))
    }

    pub fn scrolled_up(&self) -> bool {
        self.grid
            .slots()
            .map(|slot| &self.talks[slot].list)
            .any(|list| !list.is_following_tail() && list.is_scrolled_to_end() == Some(false))
    }

    pub fn refocus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return self.settings_focus.focus(window, cx);
        }
        if self.search_inside() {
            return self.search.update(cx, |s, cx| s.focus(window, cx));
        }
        let key = if self.home && !self.boxed {
            self.inbox().waiting.first().copied()
        } else {
            Some(self.talks[self.at].key)
        };
        let ask = key.and_then(|k| self.known(k)).and_then(|c| c.ask.as_ref());
        match ask {
            Some(ask) if ask.open() => {
                let reply = ask.reply.clone();
                reply.update(cx, |r, cx| r.focus(window, cx));
            }
            Some(ask) => ask.focus.clone().focus(window, cx),
            None if self.home && !self.boxed => self.focus_page(window, cx),
            None => self.focus_composer(self.at, window, cx),
        }
    }

    pub fn leave(&mut self, side: usize) {
        let talk = &self.talks[side];
        let Some(slot) = self.known(talk.key).map(Conv::slot) else {
            return;
        };
        if talk.rows.is_empty() || talk.place.is_some() {
            return;
        }
        let top = talk.list.logical_scroll_top();
        let ended = talk.list.is_following_tail() || talk.list.is_scrolled_to_end() == Some(true);
        match talk.rows.get(top.item_ix).filter(|_| !ended) {
            Some(row) => self.places.insert(slot, (*row, top.offset_in_item)),
            None => self.places.remove(&slot),
        };
    }

    pub fn arrive(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &self.talks[side];
        let key = talk.key;
        let place = self
            .known(key)
            .and_then(|c| self.places.get(&c.slot()))
            .and_then(|(row, offset)| {
                Some(ListOffset {
                    item_ix: talk.rows.iter().position(|r| r == row)?,
                    offset_in_item: *offset,
                })
            });
        let talk = &mut self.talks[side];
        talk.place = place;
        talk.list.reset(talk.rows.len());
        talk.list.set_follow_mode(FollowMode::Tail);
        let Some(place) = place else {
            talk.list.scroll_to_end();
            return;
        };
        talk.list.scroll_to(place);
        cx.spawn(async move |this, cx| {
            let mut steady = 0;
            for _ in 0..24 {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                let held = this.update(cx, |this, cx| {
                    let talk = &this.talks[side];
                    if talk.key != key || talk.place.is_none() {
                        return false;
                    }
                    let top = talk.list.logical_scroll_top();
                    let tall = talk
                        .list
                        .bounds_for_item(place.item_ix)
                        .is_some_and(|b| b.size.height > place.offset_in_item);
                    if top.item_ix != place.item_ix || top.offset_in_item != place.offset_in_item {
                        steady = 0;
                        talk.list.scroll_to(place);
                        cx.notify();
                    } else if tall {
                        steady += 1;
                    }
                    steady < 3
                });
                if !matches!(held, Ok(true)) {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| {
                if this.talks[side].key == key {
                    this.talks[side].place = None;
                }
            });
        })
        .detach();
    }

    pub fn spare(&self, key: usize) -> bool {
        self.known(key).is_some_and(|c| {
            c.blank()
                && c.bare()
                && c.drawer.is_none()
                && self.making != Some(c.key)
                && self.draft(&c.slot()).is_empty()
        })
    }

    pub fn show(&mut self, side: usize, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let staying = std::mem::take(&mut self.staying);
        if side == 0 && !staying && self.regroup(key, window, cx) {
            return;
        }
        self.unpark(key);
        self.keys += 1;
        let used = self.keys;
        self.at = side;
        if side == 0 {
            self.home = false;
            self.keep_note(cx);
            self.files_view.changes = None;
            self.files_view.stats = (0, 0);
        }
        self.leave(side);
        let before = std::mem::replace(&mut self.talks[side].key, key);
        if before != key && before != 0 {
            self.switched[side] = Some(Instant::now());
        }
        let apart = std::mem::take(&mut self.apart);
        let swap = std::mem::take(&mut self.swap);
        if side == 0 {
            let spare = self.spare(before);
            let at = self.tabs.iter().position(|k| *k == before && before != key);
            match (self.tabs.contains(&key), at) {
                (false, Some(at)) if !apart && (spare || swap) => self.tabs[at] = key,
                (false, _) => self.tabs.push(key),
                (true, Some(at)) if swap && spare => {
                    self.tabs.remove(at);
                }
                _ => {}
            }
        }
        if side == 0 {
            for stray in self.stray_subagents() {
                self.vacate(stray);
            }
            self.at = 0;
        }
        let conv = self.conv_mut();
        conv.used = used;
        let slot = conv.slot();
        let draft = self.draft(&slot).to_string();
        let shown = self.talks.each_ref().map(|t| t.key);
        let drafts = &self.drafts;
        let tabs = &self.tabs;
        let parked = &self.parked;
        self.convs.retain(|c| {
            shown.contains(&c.key)
                || parked.iter().any(|p| p.holds(c.key))
                || tabs.contains(&c.key)
                || c.engine.is_some()
                || !c.bare()
                || !c.queued.is_empty()
                || c.creating
                || c.drawer.is_some()
                || c.session.is_some() && drafts.contains_key(&c.slot())
        });
        self.picking.picker = None;
        self.settings = None;
        self.recording = None;
        let steps = self.prefs.steps();
        let conv = self.conv();
        let rows = model::rows(&conv.turns, steps);
        let talk = &mut self.talks[side];
        talk.rows = rows;
        talk.slack = px(0.);
        self.arrive(side, cx);
        let talk = &mut self.talks[side];
        talk.composer.update(cx, |c, cx| {
            let end = draft.len();
            c.set_value(draft, window, cx);
            c.set_selected_range(end..end, cx);
        });
        self.refocus(window, cx);
        if let Some(id) = self.conv_at(0).session.clone()
            && let Some(title) = live::title(&id)
        {
            self.titles.insert(id, title);
        }
        window.set_window_title(&self.title_of(self.conv_at(0)));
        self.refresh_changes(cx);
        self.settle_code(self.conv().key, window);
        self.save_window(cx);
        self.sync(cx);
    }

    pub fn show_new(
        &mut self,
        side: usize,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keys += 1;
        let key = self.keys;
        let usual = self.usual.get(&remote::machine(&cwd));
        let usual = usual.cloned().unwrap_or_default();
        let mut twin = 0;
        while (self.convs.iter()).any(|c| c.blank() && c.cwd == cwd && c.twin == twin) {
            twin += 1;
        }
        let isolate = self.prefs.flag(&["isolate"], false) && worktree::of(&cwd).is_none();
        let mut usage = Usage::default();
        usage.read(&usual);
        self.convs.push(Conv {
            key,
            cwd,
            model: text_of(&usual, "model"),
            provider: text_of(&usual, "provider_id"),
            limits: text_of(&usual, "limits_key"),
            effort: text_of(&usual, "effort"),
            fast: usual["fast"] == true,
            composite: usual["composite"].clone(),
            usage,
            twin,
            isolate,
            fresh: true,
            ..Conv::default()
        });
        self.show(side, key, window, cx);
        self.reread(key, cx);
    }

    pub fn open_blank(
        &mut self,
        side: usize,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = reading_dir(&worktree::project_of(&cwd));
        let blank = self
            .convs
            .iter()
            .filter(|c| self.making != Some(c.key))
            .find(|c| c.blank() && c.cwd == cwd && self.side_of(c.key).is_none_or(|s| s == side))
            .map(|c| c.key);
        match blank {
            Some(key) => self.show(side, key, window, cx),
            None => self.show_new(side, cwd, window, cx),
        }
    }

    pub fn slot_tab(
        &mut self,
        carried: &Carried,
        before: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.carrying = false;
        let Some(key) = carried.key else {
            if let Some(id) = carried.session.clone() {
                self.act(Act::Tabbed(id), window, cx);
            }
            return;
        };
        let place = |key| self.tabs.iter().position(|k| *k == key);
        if let (Some(from), Some(to)) = (place(key), place(before)) {
            let key = self.tabs.remove(from);
            self.tabs.insert(to, key);
            self.save_window(cx);
            cx.notify();
        }
    }

    pub fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox().is_empty() {
            return flash::show("Nothing new in Activity", cx);
        }
        self.at = 0;
        self.home = true;
        self.pages.open = None;
        self.settings = None;
        self.boxed = false;
        self.refocus(window, cx);
        window.set_window_title("Gray");
    }

    pub fn show_session(
        &mut self,
        side: usize,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.of_session(id).map(|c| c.key) {
            if let Some(shown) = self.side_of(key).filter(|s| *s != side) {
                self.home = false;
                self.settings = None;
                self.at = shown;
                self.refocus(window, cx);
                return;
            }
            self.show(side, key, window, cx);
            self.reread(key, cx);
            return;
        }
        let Some(cwd) = self
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.cwd.clone())
            .or_else(|| live::folder(id))
        else {
            return;
        };
        self.show_saved(side, id, cwd, window, cx);
    }

    pub fn show_saved(
        &mut self,
        side: usize,
        id: &str,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.of_session(id).is_some() {
            return self.show_session(side, id, window, cx);
        }
        let key = self.token();
        self.convs.push(Conv {
            key,
            cwd,
            session: Some(id.to_string()),
            loading: true,
            ..Conv::default()
        });
        self.show(side, key, window, cx);
        self.reread(key, cx);
    }

    pub fn came_back(&mut self, away_secs: u64) {
        for key in self.talks.each_ref().map(|t| t.key) {
            if self.known(key).is_some_and(|c| self.subagent(c).is_some()) {
                continue;
            }
            if let Some(conv) = self.by_key(key).filter(|c| c.ready && !c.running) {
                conv.post(
                    "returned",
                    json!({"type": "returned", "away_secs": away_secs}),
                );
            }
        }
    }

    pub fn reread(&mut self, key: usize, cx: &mut Context<Self>) {
        let reading = self.token();
        let began = Instant::now();
        let (far, dir, session, sight, queued_empty) = {
            let Some(conv) = self.by_key(key).filter(|c| c.engine.is_none()) else {
                return;
            };
            if remote::far(&conv.cwd) && conv.session.is_some() {
                return self.join_chat(key, cx);
            }
            conv.reading = reading;
            let dir = reading_dir(&conv.cwd);
            let session = conv.session.clone();
            let sight = session.as_deref().map(live::sight);
            conv.sight = sight.clone();
            (
                remote::far(&conv.cwd),
                dir,
                session,
                sight,
                conv.queued.is_empty(),
            )
        };
        if let Some((id, sight)) = session.as_ref().zip(sight) {
            self.see(id, sight.working, cx);
        }
        let no_sub = self
            .known(key)
            .is_some_and(|conv| self.subagent(conv).is_none());
        let joinable = session.is_some()
            && !far
            && crate::system::engine::lasting()
            && queued_empty
            && no_sub
            && self.side_of(key).is_some();
        let request = match &session {
            Some(id) => json!({"type": "history", "session": id}),
            None => json!({"type": "status"}),
        };
        let task = cx.background_executor().spawn(async move {
            let held = match joinable {
                true => remote::held(),
                false => Vec::new(),
            };
            (held, query(&dir, &[request]))
        });
        cx.spawn(async move |this, cx| {
            let (held, answer) = task.await;
            let _ = this.update(cx, |this, cx| {
                let side = this.side_of(key);
                let working = session.as_ref().and_then(|id| this.open_elsewhere(id));
                let sub = this.known(key).and_then(|c| this.subagent(c)).cloned();
                let Some(conv) = this.by_key(key).filter(|c| c.reading == reading) else {
                    return;
                };
                conv.reading = 0;
                conv.rest = Some(follow::rest_after(began.elapsed()));
                if conv.engine.is_some() {
                    return;
                }
                let first = std::mem::take(&mut conv.loading);
                if first
                    && conv.session.is_some()
                    && conv.session == session
                    && conv.queued.is_empty()
                    && sub.is_none()
                    && side.is_some()
                    && conv
                        .session
                        .as_ref()
                        .is_some_and(|id| held.iter().any(|(known, _)| known == id))
                {
                    this.join_chat(key, cx);
                    return;
                }
                let mut unconfigured = None;
                let mut usual = None;
                let machine = remote::machine(&conv.cwd);
                let reached = answer.is_ok();
                match answer {
                    Ok((hello, answers)) => {
                        conv.greet(&hello);
                        usual = Some(hello.clone());
                        let here = !remote::far(&conv.cwd);
                        unconfigured = hello["unconfigured"].as_bool().filter(|_| here);
                        if first || std::mem::take(&mut conv.misread) {
                            conv.trouble = None;
                        }
                        if session.is_some() {
                            conv.account = answers[0]["account"].clone();
                            if let Some(model) =
                                answers[0]["model"].as_str().filter(|m| !m.is_empty())
                            {
                                let provider = text_of(&answers[0], "provider_id");
                                let differs = conv.model != model || conv.provider != provider;
                                if answers[0]
                                    .as_object()
                                    .is_some_and(|r| r.contains_key("composite"))
                                {
                                    let composite = answers[0]["composite"].clone();
                                    if composite.is_object() || composite.is_null() {
                                        conv.composite = composite;
                                    }
                                } else if differs {
                                    conv.composite = Value::Null;
                                }
                                conv.model = model.to_string();
                                conv.provider = provider;
                                conv.limits = text_of(&answers[0], "limits_key");
                                conv.effort = text_of(&answers[0], "effort");
                                conv.fast = answers[0]["fast"] == true;
                            }
                            if let Some(sub) = &sub {
                                sub.dress(conv);
                            }
                            match answers[0]["items"].as_array() {
                                Some(items) => {
                                    if let Some(end) =
                                        items.iter().rfind(|i| i["usage"].is_object())
                                    {
                                        conv.usage.look(&end["usage"]);
                                    }
                                    conv.usage.saved(&answers[0]);
                                    let mut turns = model::from_history(items);
                                    crate::models::limits::restore(
                                        conv.session.as_deref(),
                                        &mut turns,
                                    );
                                    crate::code::edited::restore(
                                        conv.session.as_deref(),
                                        &mut turns,
                                    );
                                    conv.bookmarks =
                                        crate::chat::bookmarks::load(conv.session.as_deref());
                                    if working == Some(true) {
                                        follow::resume(&mut turns, items);
                                    }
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
                                    model::still(&mut turns);
                                    conv.turns = turns;
                                    conv.lane = Some(Lane::of(conv));
                                }
                                None => {
                                    conv.trouble = Some(text_of(&answers[0], "error"));
                                    conv.misread = true;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        conv.trouble = Some(e);
                        conv.misread = true;
                    }
                }
                if let Some(value) = unconfigured {
                    this.sign_in.unconfigured = value;
                }
                if let Some(hello) = usual {
                    this.usual.insert(machine, hello);
                }
                this.sync(cx);
                if reached && side == Some(this.at) && this.machines.unlisted.is_some() {
                    this.load_catalog(cx);
                }
                if let Some(side) = side.filter(|_| first) {
                    this.arrive(side, cx);
                }
            });
        })
        .detach();
    }

    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        if self.listing {
            self.list_again = true;
            return;
        }
        self.listing = true;
        let task = cx.background_executor().spawn(async move {
            query(
                &home(),
                &[json!({"type": "list_sessions", "all": true, "limit": NEWEST})],
            )
        });
        cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |this, cx| {
                this.listing = false;
                if let Ok((_, answers)) = answer {
                    let newest: Vec<&Value> = answers[0]["sessions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .collect();
                    let at = |s: &Value| s["last_message_at"].as_u64().unwrap_or_default();
                    let oldest = newest.last().map_or(0, |s| at(s));
                    let older = this.older.iter().flatten().filter(|s| at(s) < oldest);
                    this.sessions = newest
                        .iter()
                        .copied()
                        .chain(older)
                        .map(|s| Session {
                            id: text_of(s, "id"),
                            cwd: text_of(s, "cwd").into(),
                            title: ["title", "first_user_text", "last_user_text"]
                                .iter()
                                .filter_map(|k| {
                                    s[*k].as_str()?.lines().find(|l| !l.trim().is_empty())
                                })
                                .map(|l| l.trim().to_string())
                                .next()
                                .unwrap_or_else(|| "Untitled".into()),
                            model: text_of(s, "model"),
                            at: s["last_message_at"].as_u64().unwrap_or_default(),
                            cut: cut_off(s),
                        })
                        .collect();
                    this.merge_machines();
                    let warm: Vec<String> = this
                        .sessions
                        .iter()
                        .take(15)
                        .map(|s| s.id.clone())
                        .collect();
                    this.warm_previews(warm, cx);
                    if let Some(wanted) = &mut this.resume {
                        let known = |id: &String| this.sessions.iter().any(|s| s.id == *id);
                        let newest = this.sessions.first().map(|s| s.id.clone());
                        *wanted = wanted.take().filter(known).or(newest);
                    }
                }
                if std::mem::take(&mut this.list_again) {
                    this.refresh_sessions(cx);
                }
                this.sync(cx);
            });
        })
        .detach();
    }

    pub fn load_older(&mut self, cx: &mut Context<Self>) {
        if self.older.is_some() || self.sessions.len() < NEWEST {
            return;
        }
        self.older = Some(Vec::new());
        let task = cx
            .background_executor()
            .spawn(async move { query(&home(), &[json!({"type": "list_sessions", "all": true})]) });
        cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok((_, answers)) = answer {
                    this.older = answers[0]["sessions"].as_array().cloned();
                    this.refresh_sessions(cx);
                }
            });
        })
        .detach();
    }

    pub fn reread_after_undo(&mut self, key: usize) {
        if let Some(conv) = self.by_key(key) {
            conv.worked = true;
            conv.emptied = true;
            conv.warned = None;
            conv.post("history", json!({"type": "history"}));
            conv.post("status", json!({"type": "status"}));
        }
    }

    pub fn put_back(
        &mut self,
        key: usize,
        unsent: Vec<Prompt>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.side_of(key);
        let Some(conv) = self.by_key(key) else { return };
        let slot = conv.slot();
        let typed = match side {
            Some(side) => self.typed_in(side, cx),
            None => self.draft(&slot).to_string(),
        };
        let alone = unsent.len() == 1 && typed.trim().is_empty();
        let (skipped, unsent): (Vec<_>, Vec<_>) =
            unsent.into_iter().partition(|p| p.command && !alone);
        for prompt in skipped {
            let said = format!("{} did not run.", prompt.text);
            window.push_notification(Notification::new().message(said), cx);
        }
        let Some(conv) = self.by_key(key) else { return };
        let mut texts = Vec::new();
        for prompt in unsent {
            texts.push(prompt.text);
            conv.files.extend(prompt.files);
        }
        if texts.is_empty() {
            return;
        }
        texts.push(typed);
        texts.retain(|t| !t.is_empty());
        let text = texts.join("\n\n");
        if let Some(side) = side {
            self.talks[side].composer.update(cx, |c, cx| {
                c.set_value(text.clone(), window, cx);
                c.set_selected_range(text.len()..text.len(), cx);
            });
        }
        self.redraft(slot, text, cx);
    }

    pub fn load_files(&mut self, cx: &mut Context<Self>) {
        let cwd = self.conv().cwd.clone();
        if self
            .picking
            .picker
            .as_ref()
            .is_some_and(|p| p.kind == Kinds::Files)
        {
            return;
        }
        let dir = cwd.clone();
        let task = cx
            .background_executor()
            .spawn(async move { git::files(&dir) });
        cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                this.files_view.files = Some((cwd, files));
                this.refill(Kinds::Files, cx);
            });
        })
        .detach();
    }

    pub fn branches_loaded(&self) -> bool {
        self.files_view.branches.is_some()
    }

    pub fn load_branches(&mut self, cx: &mut Context<Self>) {
        let cwd = self.conv_at(0).cwd.clone();
        if self
            .files_view
            .branches
            .as_ref()
            .is_some_and(|(dir, _)| *dir != cwd)
        {
            self.files_view.branches = None;
        }
        let dir = cwd.clone();
        let task = cx
            .background_executor()
            .spawn(async move { git::branches(&dir) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.conv_at(0).cwd != cwd {
                    return;
                }
                let found = Some((cwd, found));
                if this.files_view.branches != found {
                    this.files_view.branches = found;
                    this.refill(Kinds::Branches, cx);
                }
            });
        })
        .detach();
    }

    pub fn warm_previews(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let known: HashMap<String, Option<live::Stamp>> = ids
            .iter()
            .filter_map(|id| self.previews.get(id).map(|(s, _)| (id.clone(), *s)))
            .collect();
        let task = cx.background_executor().spawn(async move {
            let mut updates = Vec::new();
            for id in ids {
                let stamp = live::stamp(&id);
                if stamp.is_some() && known.get(&id).copied().flatten() == stamp {
                    continue;
                }
                updates.push((id.clone(), stamp, live::preview(&id)));
            }
            updates
        });
        cx.spawn(async move |this, cx| {
            let updates = task.await;
            if updates.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for (id, stamp, preview) in updates {
                    this.previews.insert(id, (stamp, preview));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ensure_preview(&mut self, id: String, cx: &mut Context<Self>) {
        let prev_stamp = self.previews.get(&id).and_then(|(s, _)| *s);
        let id_bg = id.clone();
        let task = cx.background_executor().spawn(async move {
            let stamp = live::stamp(&id_bg);
            if stamp.is_some() && stamp == prev_stamp {
                return None;
            }
            Some((stamp, live::preview(&id_bg)))
        });
        cx.spawn(async move |this, cx| {
            let Some((stamp, preview)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.previews.insert(id, (stamp, preview));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reuse(
        &mut self,
        side: usize,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.at = side;
        let key = self.talks[side].key;
        self.put_back(key, vec![prompt], window, cx);
        self.focus_composer(side, window, cx);
        self.sync(cx);
    }

    pub fn onward(&self, by: isize) -> Option<usize> {
        let here = self.conv_at(0).session.as_ref();
        let to = if by < 0 && self.trail.get(self.place) != here {
            self.place
        } else {
            self.place.checked_add_signed(by)?
        };
        (to < self.trail.len()).then_some(to)
    }

    pub fn step_session(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut shown = self.listed();
        for shelf in self.chat_shelves() {
            if self.shelf_open(&shelf) {
                shown.extend(shelf.chats);
            }
        }
        let order: Vec<String> = shown
            .into_iter()
            .map(|i| self.sessions[i].id.clone())
            .collect();
        let at = self
            .conv()
            .session
            .as_ref()
            .and_then(|id| order.iter().position(|o| o == id));
        let next = match at {
            Some(at) => at as isize + by,
            None => 0,
        };
        if let Some(id) = usize::try_from(next).ok().and_then(|i| order.get(i)) {
            self.swap = true;
            self.act(Act::Open(id.clone()), window, cx);
            let row = |s: &Side| matches!(s, Side::Session(i) if self.sessions[*i].id == *id);
            if let Some(ix) = self.side.iter().position(row) {
                self.side_list.scroll_to_reveal_item(ix);
            }
        }
    }

    pub fn rename(&mut self, id: &str, said: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(80).collect();
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        if title == session.title || id.contains(['/', '\\']) {
            return;
        }
        let path = prefs::gray_home()
            .join("sessions")
            .join(format!("{id}.title"));
        let written = match title.is_empty() {
            true if !path.exists() => Ok(()),
            true => std::fs::remove_file(path),
            false => std::fs::write(path, &title),
        };
        match written {
            Ok(()) if title.is_empty() => {}
            Ok(()) => session.title = title,
            Err(e) => complain(format!("The chat could not be renamed: {e}"), window, cx),
        }
        self.refresh_sessions(cx);
    }

    pub fn mark_finished(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        session.cut = false;
        let at = session.at;
        if let Some((name, _)) = remote::split(&session.cwd) {
            let asked = json!({"op": "dismiss", "session": id, "at": at});
            return self.change_far(name, asked, window, cx);
        }
        let path = prefs::gray_home()
            .join("sessions")
            .join(format!("{id}.dismissed"));
        match std::fs::write(path, at.to_string()) {
            Ok(()) => {
                let mut older = self.older.iter_mut().flatten();
                if let Some(saved) = older.find(|s| s["id"] == id) {
                    saved["dismissed_at"] = json!(at);
                }
            }
            Err(e) => complain(
                format!("The chat could not be marked as finished: {e}"),
                window,
                cx,
            ),
        }
        self.refresh_sessions(cx);
    }

    pub fn pinned(&self) -> Vec<usize> {
        self.sidebar_view
            .pinned
            .iter()
            .filter(|id| {
                self.archived.contains(*id) == self.sidebar_view.show_archived
                    && self.snoozed.contains_key(*id) == self.sidebar_view.show_snoozed
            })
            .filter_map(|id| self.sessions.iter().position(|s| s.id == *id))
            .filter(|i| self.prefs.shows("machines") && self.machines.shows(&self.sessions[*i].cwd))
            .collect()
    }

    fn standing(&self, listed: &Session) -> Standing {
        let session = listed.id.as_str();
        let conv = self.of_session(session);
        let open = || self.conv_at(0).session.as_deref() == Some(session);
        if conv.is_some_and(|c| c.ask.is_some()) {
            Standing::Asks
        } else if self.working(session) {
            Standing::Runs
        } else if self.unread.contains(session)
            || self.sidebar_view.opened.as_deref() == Some(session) && open()
        {
            Standing::Done
        } else if listed.cut && matches!(model::day(listed.at), "Today" | "Yesterday") {
            Standing::Cut
        } else {
            Standing::Rests
        }
    }

    pub fn under_unfinished(&self, session: &Session) -> bool {
        self.prefs.group() == "status"
            && !self.sidebar_view.show_archived
            && !self.sidebar_view.show_snoozed
            && !self.sidebar_view.pinned.contains(&session.id)
            && self.standing(session) == Standing::Cut
            && !self.chat_shelves().iter().any(|shelf| {
                let mut chats = shelf.chats.iter();
                chats.any(|i| self.sessions[*i].id == session.id)
            })
    }

    pub fn in_list(&self, i: usize) -> bool {
        let id = &self.sessions[i].id;
        self.prefs.shows("machines")
            && self.machines.shows(&self.sessions[i].cwd)
            && !self.sidebar_view.pinned.contains(id)
            && (self.main.as_ref() != Some(id) || !self.prefs.items().iter().any(|i| i == "main"))
            && self.archived.contains(id) == self.sidebar_view.show_archived
            && self.snoozed.contains_key(id) == self.sidebar_view.show_snoozed
    }

    pub fn listed(&self) -> Vec<usize> {
        let shelves = self.chat_shelves();
        let shelved = |i: &usize| shelves.iter().any(|s| s.chats.contains(i));
        let mut rest: Vec<usize> = (0..self.sessions.len())
            .filter(|i| self.in_list(*i) && !shelved(i))
            .collect();
        if self.sidebar_view.show_snoozed {
            rest.sort_by_key(|i| self.snoozed.get(&self.sessions[*i].id).map(|n| n.until));
        } else if self.prefs.group() == "status" && !self.sidebar_view.show_archived {
            rest.sort_by_cached_key(|i| self.standing(&self.sessions[*i]));
        } else if self.prefs.group() == "project" {
            let first: HashMap<PathBuf, usize> = rest
                .iter()
                .rev()
                .map(|i| (worktree::project_of(&self.sessions[*i].cwd), *i))
                .collect();
            rest.sort_by_key(|i| {
                let project = worktree::project_of(&self.sessions[*i].cwd);
                first.get(&project).copied()
            });
        }
        let mut out = self.pinned();
        out.append(&mut rest);
        out
    }

    pub fn arrange(&mut self) {
        let listed = self.listed();
        let pinned = self.pinned().len();
        let group = self.prefs.group();
        let mut side = Vec::with_capacity(listed.len() + 5);
        let mut last = None;
        for (at, i) in listed.into_iter().enumerate() {
            let label = if at < pinned {
                "Pinned".into()
            } else if let Some(nap) = self.snoozed.get(&self.sessions[i].id) {
                snooze::until(nap.until)
            } else {
                let standing = match group {
                    "status" if !self.sidebar_view.show_archived => {
                        self.standing(&self.sessions[i])
                    }
                    _ => Standing::Rests,
                };
                match group {
                    _ if standing == Standing::Asks => "Needs you".into(),
                    _ if standing == Standing::Runs => "Running".into(),
                    _ if standing == Standing::Done => "Done".into(),
                    _ if standing == Standing::Cut => "Unfinished".into(),
                    "project" => folder_name(&self.sessions[i].cwd),
                    "none" => "Chats".into(),
                    _ => day(self.sessions[i].at).to_string(),
                }
            };
            if last.as_ref() != Some(&label) {
                side.push(Side::Label(label.clone()));
                last = Some(label);
            }
            side.push(Side::Session(i));
            let under = self.chat_rows(&self.sessions[i].id);
            side.extend(under.into_iter().map(Side::Under));
        }
        for shelf in self.chat_shelves() {
            let open = self.shelf_open(&shelf);
            let chats = shelf.chats.clone().into_iter().filter(|_| open);
            side.push(Side::Shelf(shelf));
            side.extend(chats.map(Side::Session));
        }
        if side.is_empty() {
            let why = self
                .prefs
                .shows("machines")
                .then(|| self.machines.empty())
                .flatten()
                .unwrap_or_else(|| {
                    let none = match (
                        self.sidebar_view.show_archived,
                        self.sidebar_view.show_snoozed,
                    ) {
                        (true, _) => "No archived chats",
                        (_, true) => "No snoozed chats",
                        _ if self.listing => "Loading chats…",
                        _ => "No chats yet",
                    };
                    none.into()
                });
            side.push(Side::Label(why));
        }
        let alike = |(a, b): &(&Side, &Side)| discriminant(*a) == discriminant(*b);
        let head = self.side.iter().zip(&side).take_while(alike).count();
        let room = self.side.len().min(side.len()) - head;
        let tail = self
            .side
            .iter()
            .rev()
            .zip(side.iter().rev())
            .take(room)
            .take_while(alike)
            .count();
        let (old, new) = (self.side.len() - tail, side.len() - tail);
        if self.side.is_empty() {
            self.side_list.reset(side.len());
        } else if old > head || new > head {
            self.side_list.splice(head..old, new - head);
        }
        self.side = side;
    }

    pub fn shown(&self, side: usize) -> Vec<Value> {
        let Some(conv) = self.known(self.talks[side].key) else {
            return Vec::new();
        };
        let item = |t: usize, i: usize| {
            let item = &conv.turns[t].items[i];
            match &item.kind {
                Kind::User { text, files } => json!({"user": text, "files": files}),
                Kind::Thinking(text) => {
                    json!({"thinking": text, "open": conv.turns[t].only_thought() || self.unfolded(side, t, i)})
                }
                Kind::Text(text) => json!({"text": text}),
                Kind::Tool(tool) => json!({
                    "tool": tool.title(), "lines": tool.lines(self.prefs.steps().hidden).into_iter().map(|(_, a, b)| [a, b]).collect::<Vec<_>>(), "glimpse": tool.glimpse(), "fault": tool.fault(), "subject": tool.subject(), "output": tool.output,
                    "exit": tool.exit, "failed": tool.failed, "done": tool.done, "open": self.unfolded(side, t, i),
                    "pictures": tool.images.len(), "looking": conv.turns[t].looking(i, false).is_some(),
                }),
                Kind::Notice { text, level } => {
                    json!({"notice": text, "level": format!("{level:?}")})
                }
                Kind::Card(card) => {
                    json!({"card": card.title, "rows": card.rows.len()})
                }
                Kind::Compacted(s) => {
                    json!({"compacted": [s.before, s.after], "summary": s.summary.len()})
                }
                Kind::Fresh => json!("fresh"),
                Kind::Goal(note) => json!({"goal": note.title, "count": note.count}),
                Kind::Relay {
                    from,
                    name,
                    text,
                    files,
                } => json!({
                    "relay": from, "name": name, "text": text, "files": files,
                }),
                Kind::Report(r) => json!({
                    "report": r.name, "text": r.text, "files": r.files, "failed": r.failed,
                    "open": self.unfolded(side, t, i),
                }),
            }
        };
        let rows = self.talks[side].rows.iter();
        rows.map(|row| match *row {
            Row::Head(t) => json!({"head": conv.turns[t].headline()}),
            Row::Group(t, i) => json!({"group": conv.turns[t].tally(&conv.turns[t].group(i, self.prefs.steps())).said()}),
            Row::Item(t, i) => item(t, i),
            Row::Foot(_) => json!({"foot": ""}),
        })
        .collect()
    }

    pub fn snapshot(&self, cx: &App) {
        let Some(path) = std::env::var_os("GRAY_GUI_STATE") else {
            return;
        };
        let shown = self.shown(0);
        let panes = self.grid_state();
        let conv = self.conv_at(0);
        let inbox = self.inbox();
        let named = |keys: &[usize]| -> Vec<String> {
            let convs = keys.iter().filter_map(|k| self.known(*k));
            convs.map(|c| self.title_of(c)).collect()
        };
        let state = json!({
            "home": self.home,
            "boxed": self.boxed,
            "at": self.at,
            "carrying": self.carrying,
            "inbox": {
                "waiting": named(&inbox.waiting),
                "finished": inbox.finished,
                "working": named(&inbox.working),
            },
            "unread": self.unread,
            "drafts": self.drafts,
            "pane": {
                "view": self.pane_view.pane,
                "width": self.pane_view.pane_width,
            },
            "grid": panes,
            "drawer": self.pane_view.drawer,
            "worked": self.convs.iter().filter(|c| c.engine.is_some() && c.worked).count(),
            "session": conv.session,
            "folder": conv.cwd,
            "sidebar": {"width": self.sidebar_view.sidebar_width, "pinned": self.sidebar_view.pinned},
            "title": self.title_of(conv),
            "running": conv.running,
            "loading": conv.loading,
            "live": self.convs.iter().filter(|c| c.engine.is_some()).count(),
            "model": conv.model,
            "effort": conv.effort,
            "fast": conv.fast,
            "has_fast": self.has_fast(conv),
            "slots": self.slots(conv),
            "efforts": self.efforts(),
            "usage": conv.usage.rows(),
            "statuses": conv.statuses.iter().map(|(_, t)| t).collect::<Vec<_>>(),
            "wake": conv.wake,
            "jobs": conv.jobs.shown(),
            "trouble": conv.trouble,
            "away": conv.away,
            "unconfigured": self.sign_in.unconfigured,
            "rows": shown,
            "following": self.talks[0].list.is_following_tail(),
            "behind": self.talks[0].behind().map(f32::from),
            "ask": conv.ask.as_ref().map(|a| a.question()),
            "draft": self.typed_in(0, cx),
            "terminals": self.convs.iter().filter(|c| c.drawer.is_some()).count(),
            "files": conv.files,
            "notes": conv.notes.iter().map(|n| n.quoted()).collect::<Vec<_>>(),
            "sessions": self.sessions.iter().map(|s| &s.title).collect::<Vec<_>>(),
            "listed": self.listed().into_iter().map(|i| &self.sessions[i].title).collect::<Vec<_>>(),
            "models": self.providers().map(|p| p["models"].as_array().map_or(0, Vec::len)).sum::<usize>(),
            "commands": self.picking.commands.iter().map(|c| &c.0).collect::<Vec<_>>(),
            "undo": self.undo.as_ref().map(Undo::state),
            "picker": self.picking.picker.as_ref().map(|p| json!({
                "kind": format!("{:?}", p.kind),
                "at": p.at,
                "items": p.shown.iter().take(40).map(|c| &c.title).collect::<Vec<_>>(),
            })),
            "look": {
                "mode": self.prefs.mode().name(),
                "theme": self.prefs.theme(cx.theme().mode.is_dark()),
                "dark": cx.theme().mode.is_dark(),
                "background": cx.theme().background.to_string(),
                "accent": cx.theme().primary.to_string(),
                "ink": cx.theme().foreground.to_string(),
                "font": cx.theme().font_family,
                "text": f32::from(cx.theme().font_size),
            },
            "studio": self.studio.as_ref().map(|s| s.0.read(cx).state(cx)),
            "find": self.find.as_ref().map(Find::state),
            "wall": self.wall_state(cx),
            "settings": self.settings.map(|t| format!("{t:?}")),
            "front": self.tabs_shown().iter().position(|k| *k == self.front()),
            "tabs": self.tabs_shown().iter().filter_map(|k| match self.leaf_of(*k) {
                Some(leaf) => leaf.shown().map(|l| l.0),
                None => self.known(*k).map(|c| self.title_of(c)),
            }).collect::<Vec<_>>(),
            "prefs": self.prefs.own,
            "cataloguing": self.cataloguing,
            "accounts": self.accounts_state(),
            "spend": self.spend_state(),
            "fallbacks": self.fallbacks_state(),
            "recording": self.recording,
            "skins": self.skins.iter().map(|s| &s.id).collect::<Vec<_>>(),
            "plugins": self.plugin_page.plugins.iter().map(|p| json!([
                p.name, p.enabled, p.options.iter().map(|o| &o.value).collect::<Vec<_>>(),
            ])).collect::<Vec<_>>(),
            "widget": self.widget,
            "told": self.told,
            "subagents": self.subagent_choices().iter().map(|c| json!([c.title, c.detail])).collect::<Vec<_>>(),
            "held": self.live,
            "queued": conv.queued.iter().map(|q| json!([q.text, format!("{:?}", q.relay)])).collect::<Vec<_>>(),
            "job": self.job.as_ref().map(|j| &j.text),
            "changes": {"open": self.pane_view.pane == Some("changes"), "added": self.files_view.stats.0, "removed": self.files_view.stats.1},
        });
        let path = PathBuf::from(path);
        let part = path.with_extension("part");
        if std::fs::write(&part, state.to_string()).is_ok() {
            let _ = std::fs::rename(part, path);
        }
    }

    pub fn move_chat(&mut self, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        let conv = self.conv();
        let (key, from) = (conv.key, conv.cwd.clone());
        let (busy, session) = (
            conv.running || !conv.jobs.shown().is_empty(),
            conv.session.clone(),
        );
        if remote::far(&from) {
            return complain(remote::NOT_YET.into(), window, cx);
        }
        let to = to.trim().trim_matches(['"', '\'']);
        let place = match to.starts_with('~') {
            true => typed_folder(to),
            false => from.join(to).canonicalize().ok().filter(|p| p.is_dir()),
        };
        let Some(place) = place else {
            return complain(format!("There is no folder at {to}."), window, cx);
        };
        if place == from {
            let said = format!("This chat is already in {}.", folder_name(&place));
            return complain(said, window, cx);
        }
        let Some(session) = session.filter(|_| !self.conv().blank()) else {
            return self.act(Act::Folder(place), window, cx);
        };
        if self.refuse(key, "Move it", window, cx) {
            return;
        }
        if busy {
            let said = "Wait for Gray to finish, or stop it, before you move this chat.";
            return complain(said.into(), window, cx);
        }
        if let Some(conv) = self.by_key(key) {
            conv.release();
        }
        let ask = json!({"type": "relocate", "session": session, "cwd": place});
        let task = cx
            .background_executor()
            .spawn(async move { query(&home(), &[ask]) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let trouble = match &said {
                    Ok((_, answers)) if answers[0]["ok"] == true => None,
                    Ok((_, answers)) => Some(text_of(&answers[0], "error")),
                    Err(e) => Some(e.clone()),
                };
                if let Some(why) = trouble {
                    complain(format!("This chat could not be moved: {why}"), window, cx);
                    return this.reread(key, cx);
                }
                if let Some(row) = this.sessions.iter_mut().find(|s| s.id == session) {
                    row.cwd = place.clone();
                }
                if let Some(conv) = this.by_key(key).filter(|c| c.engine.is_none()) {
                    conv.cwd = place.clone();
                }
                let said = format!("Moved to {}.", folder_name(&place));
                window.push_notification(Notification::new().message(said), cx);
                this.refresh_changes(cx);
                this.save_window(cx);
                this.refresh_sessions(cx);
                this.reread(key, cx);
            });
        })
        .detach();
    }
}

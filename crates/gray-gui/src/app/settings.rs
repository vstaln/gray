use super::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Goods {
    Plugins,
    Bots,
    Skills,
}

pub struct PluginPage {
    pub plugins: Vec<Plugin>,
    pub busy: BTreeSet<String>,
    pub optioned: BTreeSet<String>,
    pub parts: HashMap<String, Vec<plugins::Part>>,
    pub offers: Vec<plugins::Offer>,
    pub skills: Vec<plugins::Offer>,
    pub bots: Vec<plugins::Offer>,
    pub confirm: Option<(&'static str, String)>,
    pub details: Option<plugins::Details>,
    pub scroll: ScrollHandle,
    pub finder: Entity<InputState>,
}

pub struct Intro {
    pub play_intro: bool,
    pub intro_started: Option<Instant>,
    pub intro_done: bool,
}

impl Gray {
    pub fn intro_active(&self) -> bool {
        if !self.intro.play_intro || self.intro.intro_done || !plugins::owned(Owner::Intro) {
            return false;
        }
        self.intro
            .intro_started
            .is_some_and(|started| started.elapsed() < crate::art::intro::INTRO_DURATION)
    }

    pub fn skip_intro(&mut self, cx: &mut Context<Self>) {
        if !self.intro.intro_done {
            self.intro.intro_done = true;
            cx.notify();
        }
    }

    pub fn repaint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = theme::painted(cx).then(|| theme::ink(cx).page);
        self.paint(window, cx);
        let ripple = before.and_then(|page| Ripple::over(page, window, cx));
        self.ripple = ripple.or(self.ripple);
    }

    pub fn paint(&self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = theme::is_dark(self.prefs.mode(), window);
        let Some(skin) = self.skin(dark) else {
            return;
        };
        let preview = self.preview(cx);
        theme::paint(preview.as_ref().unwrap_or(skin), &self.prefs, window, cx);
        for (name, state) in &self.swatches {
            let color = skin.shade.named(name);
            state.update(cx, |state, cx| {
                if state.value().map(theme::rgb_of) != Some(color) {
                    state.set_value(theme::hex(color), window, cx);
                }
            });
        }
    }

    pub fn skin(&self, dark: bool) -> Option<&Skin> {
        theme::find(&self.skins, &self.prefs.theme(dark), dark)
            .or_else(|| theme::find(&self.skins, "Gray", dark))
    }

    pub fn colors(&self, cx: &App) -> Map<String, Value> {
        let dark = cx.theme().mode.is_dark();
        self.skin(dark)
            .map(|s| self.prefs.colors(dark, &s.id))
            .unwrap_or_default()
    }

    pub fn recolor(
        &mut self,
        colors: Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dark = cx.theme().mode.is_dark();
        let Some(id) = self.skin(dark).map(|s| s.id.clone()) else {
            return;
        };
        let group = prefs::colors_key(dark);
        let value = (!colors.is_empty()).then_some(Value::Object(colors));
        self.prefs.put(&[group, &id], value.clone());
        self.skins = theme::skins(&self.prefs, &self.skins).0;
        self.paint(window, cx);
        self.coloring = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.save(&[group, &id], value, window, cx);
            });
        }));
    }

    pub fn renew_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stamps = prefs::stamps();
        let steps = self.prefs.steps();
        let problem = self.prefs.problem.clone();
        match Prefs::load() {
            Ok(prefs) => self.prefs = prefs,
            Err(e) => complain(e, window, cx),
        }
        if let Some(new) = self
            .prefs
            .problem
            .clone()
            .filter(|p| problem.as_ref() != Some(p))
        {
            complain(new, window, cx);
        }
        plugins::refresh_owned();
        self.close_owned(window, cx);
        let broken = icons::reload(cx);
        for name in broken.iter().filter(|b| !self.broken.contains(b)) {
            complain(
                format!("{name} is not a drawing Gray can use, so the built-in icon stays."),
                window,
                cx,
            );
        }
        self.broken = broken;
        (self.skins, self.torn) = theme::skins(&self.prefs, &self.skins);
        self.replug(window, cx);
        self.fill_fields(window, cx);
        for dark in [true, false] {
            let id = self.prefs.theme(dark);
            if theme::find(&self.skins, &id, dark).is_none() {
                let kind = if dark { "dark" } else { "light" };
                complain(format!("There is no {kind} theme called {id}."), window, cx);
            }
        }
        bind_keys(&self.base_keys, &self.prefs, cx);
        self.repaint(window, cx);
        if steps != self.prefs.steps() {
            for turn in self.convs.iter_mut().flat_map(|c| &mut c.turns) {
                turn.open = None;
                for item in &mut turn.items {
                    item.open = None;
                }
            }
        }
        for talk in &self.talks {
            talk.list.remeasure();
        }
        self.side_list.remeasure();
        self.sync(cx);
        cx.refresh_windows();
    }

    pub fn close_owned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !plugins::owned(Owner::Spend) && self.settings == Some(Tab::Spend) {
            self.settings = None;
        }
        if !plugins::owned(Owner::Themes) {
            self.studio = None;
        }
        if !plugins::owned(Owner::Browser) && self.pane_view.pane == Some("browser") {
            self.pane_view.pane = None;
            self.unfollow(true);
        }
        if !self.prefs.limits_shown() {
            self.limits = None;
        }
        if !self.prefs.shows("snooze") {
            self.sidebar_view.show_snoozed = false;
        }
        if !self.prefs.shows("inbox") && self.home && !self.boxed {
            self.home = false;
        }
        if !plugins::owned(Owner::Subagents) {
            self.pane_view.inspector = None;
            if self
                .picking
                .picker
                .as_ref()
                .is_some_and(|p| p.kind == Kinds::Subagents)
            {
                self.picking.picker = None;
            }
            let sides: Vec<usize> = self
                .grid
                .slots()
                .filter(|s| *s != 0 && self.subagent(self.conv_at(*s)).is_some())
                .collect();
            for side in sides {
                self.close_side(side, window, cx);
            }
        }
        if !self.prefs.shows("machines") {
            let far: Vec<usize> = self
                .grid
                .slots()
                .filter(|s| remote::far(&self.conv_at(*s).cwd))
                .collect();
            for side in far {
                if side == 0 {
                    self.open_blank(0, home(), window, cx);
                } else {
                    self.close_side(side, window, cx);
                }
            }
        }
    }

    pub fn replug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plugin_page.plugins = plugins::list();
        self.plugin_page.offers = plugins::offers();
        self.plugin_page.skills = crate::extend::skills::offers();
        self.plugin_page.bots = crate::extend::bots::offers();
        actions::reload(cx);
        pages::reload();
        crate::art::brands::reload();
        if let Err(e) = self.prefs.meet_pages() {
            complain(e, window, cx);
        }
    }

    pub fn fill_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        for plugin in self.plugin_page.plugins.iter().filter(|p| p.enabled) {
            for option in plugin.options.iter().filter(|o| o.field != Field::Pick) {
                let text = match &option.value {
                    _ if option.field == Field::Timer => {
                        option.number().map(|n| n.to_string()).unwrap_or_default()
                    }
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                let id = (plugin.name.clone(), option.key.clone());
                if option.off() && self.fields.contains_key(&id) {
                    continue;
                }
                wanted.push((id.0, id.1, option.field, text));
            }
        }
        for (plugin, key, field, text) in wanted {
            let id = (plugin.clone(), key.clone());
            if let Some(input) = self.fields.get(&id).cloned() {
                input.update(cx, |input, cx| {
                    if !input.focus_handle(cx).is_focused(window) && input.value() != text.as_str()
                    {
                        input.set_value(text, window, cx);
                    }
                });
                continue;
            }
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(text, window, cx);
                input
            });
            self.field_subs.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, ev: &InputEvent, window, cx| {
                    if !matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        return;
                    }
                    let text = input.read(cx).value().to_string();
                    this.set_field(&plugin, &key, field, &text, window, cx);
                },
            ));
            self.fields.insert(id, input);
        }
    }

    pub fn set_field(
        &mut self,
        plugin: &str,
        key: &str,
        field: Field,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let option = self
            .plugin_page
            .plugins
            .iter()
            .filter(|p| p.name == plugin)
            .flat_map(|p| &p.options)
            .find(|o| o.key == key);
        let value = match field {
            Field::Timer => {
                let Some(option) = option.filter(|o| !o.off()) else {
                    return;
                };
                let value = json!(format!("{} {}", text.trim(), option.unit));
                if plugins::amount(&value, &option.unit).is_none() {
                    complain("Type a whole number from 1 to 9999.".into(), window, cx);
                    return;
                }
                value
            }
            Field::Number => match serde_json::from_str::<Value>(text.trim()) {
                Ok(value) if value.is_number() => value,
                _ => {
                    if !text.trim().is_empty() {
                        complain(format!("{text} is not a number."), window, cx);
                    }
                    return;
                }
            },
            _ => json!(text),
        };
        let now = option.map(|o| &o.value);
        if now == Some(&value) || now == Some(&Value::Null) && text.is_empty() {
            return;
        }
        self.act(Act::Choose(plugin.into(), key.into(), value), window, cx);
    }

    pub(crate) fn save(
        &mut self,
        at: &[&str],
        value: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.prefs.clone().set(at, value) {
            Ok(()) => self.reload(window, cx),
            Err(e) => complain(e, window, cx),
        }
    }

    pub fn watch_widget(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let front = |this: &mut Self, _: &mut Context<Self>| {
                let conv = this.conv_at(0);
                (conv.cwd.clone(), conv.session.clone())
            };
            while let Ok(at) = this.update(cx, front) {
                let from = at.clone();
                let task = cx
                    .background_executor()
                    .spawn(async move { plugins::widget(&from.0, from.1.as_deref()) });
                let text = task.await;
                let wait = if text.is_some() { 500 } else { 5000 };
                let _ = this.update(cx, |this, cx| {
                    if front(this, cx) == at && this.widget != text {
                        this.widget = text;
                        this.sync(cx);
                    }
                });
                let until = Instant::now() + Duration::from_millis(wait);
                while Instant::now() < until && this.update(cx, front).is_ok_and(|now| now == at) {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                }
            }
        })
        .detach();
    }

    pub fn change_plugin(
        &mut self,
        verb: &'static str,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.plugin_page.busy.insert(name.clone()) {
            return;
        }
        self.plugin_page.confirm = None;
        cx.notify();
        let target = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { plugins::change(verb, &target) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.plugin_page.busy.remove(&name);
                let added = done.is_ok() && matches!(verb, "install" | "update");
                match done {
                    Ok(()) => this.renew(window, cx),
                    Err(e) => complain(e, window, cx),
                }
                this.reload(window, cx);
                this.load_parts(&name, window, cx);
                let asks = |p: &plugins::Plugin| p.name == name && !p.asks.is_empty();
                if added && this.plugin_page.plugins.iter().any(asks) {
                    this.plugin_page.confirm = Some(("capabilities", name));
                }
            });
        })
        .detach();
    }

    pub fn load_parts(&self, of: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((plugin, _)) = of.split_once('/') else {
            return;
        };
        let plugin = plugin.to_string();
        let target = plugin.clone();
        let task = cx
            .background_executor()
            .spawn(async move { plugins::parts(&target) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match said {
                    Ok(parts) => {
                        this.plugin_page.parts.insert(plugin, parts);
                    }
                    Err(e) => complain(e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for conv in &mut self.convs {
            if conv.engine.is_some() && !remote::far(&conv.cwd) {
                conv.stale = true;
            }
        }
        self.recycle_stale(window, cx);
        self.load_catalog(cx);
    }

    pub fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let live = self.needs_live();
        self.load_catalog_mode(live, cx);
    }

    pub fn load_catalog_live(&mut self, cx: &mut Context<Self>) {
        self.load_catalog_mode(true, cx);
    }

    pub fn load_catalog_mode(&mut self, live: bool, cx: &mut Context<Self>) {
        self.swap_catalog();
        self.machines.unlisted = None;
        let machine = self.machines.catalog_of.clone();
        let dir = reading_dir(&self.conv().cwd);
        self.cataloguing = true;
        if machine.is_some() && self.machines.own.is_null() {
            self.load_own(cx);
        }
        let signing = self.sign_in.signing.clone();
        let refresh = self.wanted_lane.clone().or_else(|| signing.clone());
        let live = signing.is_some() || live;
        let place = dir.clone();
        let commands = cx
            .background_executor()
            .spawn(async move { query_with_plugins(&place, &[json!({"type": "list_commands"})]) });
        let models = cx.background_executor().spawn(async move {
            let mut asks = vec![match refresh {
                Some(id) => json!({"type": "list_models", "live": true, "provider": id}),
                None => json!({"type": "list_models", "live": live}),
            }];
            if let Some(id) = signing {
                asks.insert(0, json!({"type": "connect", "provider": id}));
            }
            query(&dir, &asks)
        });
        self.catalog_load = Some(cx.spawn(async move |this, cx| {
            let models = models.await;
            let _ = this.update(cx, |this, cx| {
                if this.machines.catalog_of != machine {
                    return;
                }
                this.machines.unlisted = models.as_ref().err().cloned();
                if let Ok((hello, mut answers)) = models {
                    if answers.len() > 1
                        && answers[0]["ok"] == true
                        && answers[0]["needs"].is_null()
                    {
                        this.sign_in.signing = None;
                        this.wanted_lane = answers[0]["provider"].as_str().map(str::to_string);
                    }
                    if let Some(answer) = answers.last_mut()
                        && answer["ok"] != true
                    {
                        this.machines.unlisted = Some(plainly(text_of(answer, "error")));
                    } else if let Some(answer) = answers.last_mut() {
                        this.catalog = this.keep_models(answer["catalog"].take());
                        if machine.is_none() {
                            this.machines.own = this.catalog.clone();
                        }
                        this.names.take();
                        this.meet(hello["unconfigured"] == true);
                    }
                    if let Some(lane) = this.wanted_lane.take().map(|id| this.lane_key(&id))
                        && let Some(picker) = &mut this.picking.picker
                    {
                        picker.lane = lane;
                    }
                }
                this.refresh_open_picker(cx);
                this.snapshot(cx);
                cx.notify();
            });
            let commands = commands.await;
            let _ = this.update(cx, |this, cx| {
                this.cataloguing = false;
                if this.machines.catalog_of != machine {
                    return;
                }
                if let Ok((_, answers)) = commands {
                    this.apply_commands(&answers[0]);
                }
                this.refresh_open_picker(cx);
                this.snapshot(cx);
                cx.notify();
            });
        }));
    }

    pub fn apply_commands(&mut self, answer: &Value) {
        const HIDDEN: [&str; 9] = [
            "new", "sessions", "update", "reload", "agentsmd", "help", "qol", "intro", "hotkeys",
        ];
        let rows = answer["commands"].as_array();
        self.sign_in.sign_ins = rows
            .into_iter()
            .flatten()
            .filter(|c| c["sign_in"] == true)
            .map(|c| text_of(c, "name"))
            .collect();
        self.picking.plugged = rows
            .into_iter()
            .flatten()
            .filter(|c| c["source"] == "plugin" && c["sign_in"] != true)
            .map(|c| text_of(c, "name"))
            .collect();
        self.picking.commands = rows
            .into_iter()
            .flatten()
            .filter(|c| c["source"] == "plugin" || c["surface"] == "text")
            .map(|c| (text_of(c, "name"), text_of(c, "description")))
            .filter(|(name, _)| !HIDDEN.contains(&name.as_str()))
            .collect();
        const NO_ARGS: [&str; 8] = [
            "btw", "sessions", "resume", "machines", "machine", "remote", "agentsmd", "sys",
        ];
        let mut arg_map: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for c in rows.into_iter().flatten() {
            let name = text_of(c, "name").to_lowercase();
            if name.is_empty() || NO_ARGS.contains(&name.as_str()) {
                continue;
            }
            let args: Vec<(String, String)> = c["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    let arg = a["arg"].as_str()?.trim();
                    (!arg.is_empty()).then(|| (arg.to_string(), text_of(a, "description")))
                })
                .collect();
            if args.is_empty() {
                continue;
            }
            arg_map.insert(name, args.clone());
            for alias in c["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let key = alias.to_lowercase();
                if !key.is_empty() {
                    arg_map.entry(key).or_insert_with(|| args.clone());
                }
            }
        }
        self.picking.command_args = arg_map;
    }

    pub fn providers(&self) -> impl Iterator<Item = &Value> {
        self.catalog["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| {
                let some = p["models"].as_array().is_some_and(|m| !m.is_empty());
                p["connected"] == true || (p["kind"] == "free" && some)
            })
    }

    pub fn needs_live(&self) -> bool {
        !self.catalog.is_object()
            || self
                .providers()
                .any(|p| p["models"].as_array().is_none_or(|m| m.is_empty()))
    }

    pub fn keep_models(&self, mut fresh: Value) -> Value {
        let Some(providers) = fresh["providers"].as_array_mut() else {
            return fresh;
        };
        for p in providers.iter_mut() {
            let empty = p["models"].as_array().is_none_or(|m| m.is_empty());
            if !empty || p["connected"] != true {
                continue;
            }
            let id = text_of(p, "id");
            let held = self.catalog["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|q| q["id"] == id.as_str())
                .map(|q| q["models"].clone());
            if let Some(models) = held.filter(|m| m.as_array().is_some_and(|a| !a.is_empty())) {
                p["models"] = models;
            }
        }
        fresh
    }

    pub fn origin(&self, conv: &Conv) -> String {
        if !conv.provider.is_empty() {
            return conv.provider.clone();
        }
        let has = |p: &&Value| {
            let mut models = p["models"].as_array().into_iter().flatten();
            models.any(|m| m["id"] == conv.model.as_str())
        };
        self.providers()
            .filter(has)
            .max_by_key(|p| p["active"] == true)
            .map(|p| text_of(p, "id"))
            .unwrap_or_default()
    }

    pub fn lane_mates(&self, id: &str) -> Vec<&Value> {
        let maker = |id: &str| id.split_once(':').map(|(plugin, _)| plugin.to_string());
        let full = |p: &&Value| p["models"].as_array().is_some_and(|m| !m.is_empty());
        let all = || self.providers().chain(self.lent()).filter(full);
        let Some(own) = all().find(|p| p["id"] == id) else {
            return self.providers().filter(|p| p["id"] == id).collect();
        };
        let name = lane_name(own);
        all()
            .filter(|p| {
                p["id"] == id
                    || maker(id).is_some()
                        && maker(&text_of(p, "id")) == maker(id)
                        && lane_name(p) == name
            })
            .collect()
    }

    pub fn lane_key(&self, id: &str) -> String {
        let mates = self.lane_mates(id);
        mates
            .first()
            .map_or_else(|| id.to_string(), |p| text_of(p, "id"))
    }

    pub fn joined_lanes(&self, lanes: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        lanes
            .into_iter()
            .map(|(id, name)| (self.lane_key(&id), name))
            .filter(|(id, _)| seen.insert(id.clone()))
            .collect()
    }

    pub fn lanes(&self) -> Vec<(String, String)> {
        let recent = !self.recents().is_empty();
        let recent = recent.then(|| (RECENT.to_string(), "Recent".to_string()));
        let named = self
            .providers()
            .chain(self.lent())
            .filter(|p| self.lane_key(&text_of(p, "id")) == text_of(p, "id"))
            .map(|p| (text_of(p, "id"), lane_name(p)));
        let mut mixed: Vec<(String, String)> = Vec::new();
        for (_, _, name) in self.mixed() {
            let lane = format!("{MIXED}{name}");
            if !mixed.iter().any(|(known, _)| *known == lane) {
                mixed.push((lane, name));
            }
        }
        let offers = self.has_offers();
        let offers = offers.then(|| (OFFERS.to_string(), "Add provider".to_string()));
        recent
            .into_iter()
            .chain(mixed)
            .chain(self.joined_lanes(named.collect()))
            .chain(offers)
            .collect()
    }

    pub fn mixed(&self) -> Vec<(String, String, String)> {
        let of = |p: &Value| {
            let provider = text_of(p, "id");
            let models = p["models"].as_array().into_iter().flatten();
            models
                .filter(|m| {
                    m["group"] == "composite"
                        && m["shared"]
                            .as_bool()
                            .unwrap_or_else(|| text_of(m, "id") == "gray-fusion")
                })
                .map(|m| {
                    let id = text_of(m, "id");
                    let name = Self::fusion_label(&id, &provider)
                        .map(str::to_string)
                        .unwrap_or_else(|| text_of(m, "name"));
                    (provider.clone(), id, name)
                })
                .collect::<Vec<_>>()
        };
        self.providers().chain(self.lent()).flat_map(of).collect()
    }

    pub fn is_shared_composite(&self, conv: &Conv) -> bool {
        let origin = self.origin(conv);
        self.mixed()
            .iter()
            .any(|(p, m, _)| p == &origin && m == &conv.model)
    }

    pub fn part_lanes(&self, at: usize) -> Vec<(String, String)> {
        let conv = self.conv();
        let Some(slot) = self.slots(conv).get(at) else {
            return Vec::new();
        };
        if at == 0 && self.is_shared_composite(conv) {
            let model = conv.model.as_str();
            let lanes: Vec<(String, String)> = self
                .providers()
                .filter(|p| {
                    p["models"].as_array().is_some_and(|ms| {
                        ms.iter().any(|m| m["id"] == model)
                            && ms.iter().any(|m| m["group"] != "composite")
                    })
                })
                .map(|p| (text_of(p, "id"), lane_name(p)))
                .collect();
            let lanes = self.joined_lanes(lanes);
            return if lanes.len() > 1 { lanes } else { Vec::new() };
        }
        let mut seen = std::collections::HashSet::new();
        for option in slot["options"].as_array().into_iter().flatten() {
            let id = text_of(option, "id");
            if let Some(p) = self.provider_for_part(&id) {
                seen.insert(text_of(p, "id"));
            }
        }
        if seen.len() <= 1 {
            return Vec::new();
        }
        let lanes = self
            .providers()
            .chain(self.lent())
            .filter(|p| seen.contains(&text_of(p, "id")))
            .map(|p| (text_of(p, "id"), lane_name(p)))
            .collect();
        self.joined_lanes(lanes)
    }

    pub fn recents(&self) -> Vec<(String, String)> {
        let offered = |(provider, id): &&(String, String)| {
            self.providers()
                .chain(self.lent())
                .filter(|p| p["id"] == provider.as_str())
                .flat_map(|p| p["models"].as_array().into_iter().flatten())
                .any(|m| m["id"] == id.as_str())
        };
        self.recent.iter().filter(offered).cloned().collect()
    }

    pub fn show_lane(&mut self, lane: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.picking.picker {
            picker.lane = lane;
        }
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.narrow("", cx);
    }

    pub fn step_lane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.command_panel_step_tab(by, cx) {
            return true;
        }
        if self.step_gallery(by, 0, cx) {
            return true;
        }
        if let Some(kind) = self.picking.picker.as_ref().map(|p| p.kind)
            && Self::place_kind(kind)
        {
            let free = kind != Kinds::Password && self.search.read(cx).value().is_empty();
            if free {
                self.step_place(kind, by, window, cx);
            }
            return free;
        }
        let lanes = match self.picking.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Models) => self.lanes(),
            Some(Kinds::Part(at)) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let lane = match &self.picking.picker {
            Some(p) if !lanes.is_empty() => &p.lane,
            _ => return false,
        };
        if !self.search.read(cx).value().is_empty() {
            return false;
        }
        let at = lanes.iter().position(|(id, _)| id == lane).unwrap_or(0) as isize;
        let next = (at + by).rem_euclid(lanes.len() as isize) as usize;
        self.show_lane(lanes[next].0.clone(), window, cx);
        true
    }

    pub fn efforts(&self) -> Vec<String> {
        self.efforts_of(self.conv())
    }

    pub fn known_model(&self, conv: &Conv) -> Option<Value> {
        if conv.model.is_empty() {
            return None;
        }
        let matching = |p: &&Value| conv.provider.is_empty() || p["id"] == conv.provider.as_str();
        let found = self
            .providers()
            .filter(matching)
            .chain(self.providers())
            .flat_map(|p| p["models"].as_array().into_iter().flatten())
            .find(|m| m["id"] == conv.model.as_str())
            .cloned();
        match found {
            Some(model) => {
                self.seen_models
                    .borrow_mut()
                    .insert(conv.model.clone(), model.clone());
                Some(model)
            }
            None => self.seen_models.borrow().get(&conv.model).cloned(),
        }
    }

    pub fn has_fast(&self, conv: &Conv) -> bool {
        if self.subagent(conv).is_some() {
            return false;
        }
        match conv.composite["fast"].as_bool() {
            Some(fast) => fast,
            None => self.known_model(conv).is_some_and(|m| m["fast"] == true),
        }
    }

    pub fn tunes(&self, conv: &Conv) -> bool {
        self.has_fast(conv) || !self.efforts_of(conv).is_empty()
    }

    pub fn efforts_of(&self, conv: &Conv) -> Vec<String> {
        let paired = conv.composite["efforts"]
            .as_array()
            .filter(|_| self.subagent(conv).is_none())
            .cloned();
        let held = match paired {
            Some(efforts) => Some(efforts),
            None => self
                .known_model(conv)
                .and_then(|model| model["efforts"].as_array().cloned()),
        };
        held.into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect()
    }

    pub fn slots<'a>(&self, conv: &'a Conv) -> &'a [Value] {
        match self.subagent(conv) {
            Some(_) => &[],
            None => conv.composite["slots"]
                .as_array()
                .map_or(&[], Vec::as_slice),
        }
    }

    pub fn provider_for_part<'a>(&'a self, id: &str) -> Option<&'a Value> {
        let (token, _) = id.split_once(':')?;
        let plugin_id = token.replacen('/', ":", 1);
        self.providers().chain(self.lent()).find(|p| {
            let known = p["id"].as_str().unwrap_or_default();
            let stripped = known.strip_prefix("plugin:").unwrap_or(known);
            stripped == plugin_id
                || stripped == token
                || known.replace(|c: char| !(c.is_ascii_alphanumeric() || c == '-'), "-") == token
        })
    }

    pub fn part_origin(&self, id: &str) -> String {
        self.provider_for_part(id)
            .map(lane_name)
            .unwrap_or_default()
    }

    pub fn slot_provider(&self, conv: &Conv, at: usize, id: &str) -> String {
        if let Some(p) = self.provider_for_part(id) {
            return lane_name(p);
        }
        if at == 0 && self.is_shared_composite(conv) {
            let origin = self.origin(conv);
            return self
                .providers()
                .chain(self.lent())
                .find(|p| p["id"] == origin.as_str())
                .map(lane_name)
                .unwrap_or_default();
        }
        String::new()
    }

    pub fn fusion_label(model: &str, provider: &str) -> Option<&'static str> {
        if model == "gray-fusion" {
            return Some("Fusion");
        }
        let unprefixed = provider.strip_prefix("devin-sub:").unwrap_or(provider);
        if model == "fusion" && unprefixed == "devin-subscription" {
            return Some("Devin Fusion");
        }
        None
    }

    pub fn lane_called(&self, lane: &Lane) -> (String, String) {
        if !lane.parts.is_empty() {
            let names: Vec<String> = lane
                .parts
                .iter()
                .map(|slot| {
                    let (_, name) = Self::slot_name(slot);
                    name.strip_prefix("Claude ").unwrap_or(&name).to_string()
                })
                .collect();
            let fusion = Self::fusion_label(&lane.model, &lane.provider).unwrap_or("Fusion");
            return (format!("{fusion} ({})", names.join(" · ")), String::new());
        }
        let provider = self.providers().find(|p| p["id"] == lane.provider.as_str());
        let provider = provider.map(|p| text_of(p, "name")).unwrap_or_default();
        (self.model_called(&lane.model, &lane.provider), provider)
    }

    pub fn model_name(&self, conv: &Conv) -> String {
        self.model_called(&conv.model, &conv.provider)
    }

    pub fn model_called(&self, model: &str, provider: &str) -> String {
        if let Some(name) = Self::fusion_label(model, provider) {
            return name.into();
        }
        let of = (model.to_string(), provider.to_string());
        if let Some(name) = self.names.borrow().get(&of) {
            return name.clone();
        }
        let matching = |p: &&Value| provider.is_empty() || p["id"] == provider;
        let known: Vec<&Value> = self
            .providers()
            .filter(matching)
            .chain(self.providers())
            .flat_map(|p| p["models"].as_array().into_iter().flatten())
            .collect();
        let name = names::called(model, &known);
        self.names.borrow_mut().insert(of, name.clone());
        name
    }

    pub fn turn_dial(&mut self, at: usize, cx: &mut Context<Self>) {
        let last = self.efforts().len().saturating_sub(1);
        let Some(picker) = self.picking.picker.as_mut() else {
            return;
        };
        match picker.kind {
            Kinds::Efforts => picker.at = at.min(last),
            Kinds::Part(_) => picker.level = at.min(last),
            _ => return,
        }
        cx.notify();
    }

    pub fn set_dial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = match &self.picking.picker {
            Some(picker) if picker.kind == Kinds::Efforts => picker.at,
            Some(picker) if matches!(picker.kind, Kinds::Part(_)) => picker.level,
            _ => return,
        };
        if let Some(effort) = self.efforts().get(at)
            && *effort != self.conv().effort
        {
            let (key, effort) = (self.conv().key, effort.clone());
            if self.tune(key, None, Some(&effort), window, cx)
                || self.refuse(key, "Change the effort", window, cx)
            {
                return;
            }
            self.set_effort(key, effort, window, cx);
        }
    }

    pub fn set_effort(
        &mut self,
        key: usize,
        effort: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = json!({"type": "set_model", "effort": effort});
        if self.send(key, "set_model", row, window, cx)
            && let Some(conv) = self.by_key(key)
        {
            conv.effort = effort;
            cx.notify();
        }
    }

    pub fn has_slash_args(&self, cmd: &str, arg: &str) -> bool {
        let Some(args) = self.picking.command_args.get(cmd) else {
            return false;
        };
        if args.is_empty() {
            return false;
        }
        if !arg.contains(char::is_whitespace) {
            return true;
        }
        let lower = arg.to_lowercase();
        args.iter()
            .any(|(a, _)| a.to_lowercase().starts_with(&lower))
    }

    pub fn load_commands(&mut self, cx: &mut Context<Self>) {
        let machine = self.machines.catalog_of.clone();
        let dir = reading_dir(&self.conv().cwd);
        let task = cx
            .background_executor()
            .spawn(async move { query_with_plugins(&dir, &[json!({"type": "list_commands"})]) });
        cx.spawn(async move |this, cx| {
            let commands = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.machines.catalog_of != machine {
                    return;
                }
                if let Ok((_, answers)) = commands {
                    this.apply_commands(&answers[0]);
                    this.refresh_open_picker(cx);
                    this.snapshot(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn grid_state(&self) -> Vec<Value> {
        self.grid
            .lanes
            .iter()
            .map(|lane| {
                let cells: Vec<Value> = lane
                    .cells
                    .iter()
                    .map(|cell| {
                        let c = self.conv_at(cell.slot);
                        json!({
                            "slot": cell.slot,
                            "share": cell.share,
                            "session": c.session,
                            "folder": c.cwd,
                            "title": self.title_of(c),
                        })
                    })
                    .collect();
                json!({"share": lane.share, "cells": cells})
            })
            .collect()
    }

    pub fn save_window(&self, cx: &App) {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .filter_map(|key| {
                if let Some(leaf) = self.leaf_of(*key) {
                    return Some(json!({"page": leaf.name()?}));
                }
                let c = self.known(*key)?;
                Some(json!({"session": c.session.as_ref()?, "folder": c.cwd}))
            })
            .collect();
        let row = json!({
            "sidebar": self.sidebar_view.sidebar,
            "width": self.sidebar_view.sidebar_width,
            "pane": self.pane_view.pane_width,
            "terminal": self.pane_view.drawer_height,
            "pinned": self.sidebar_view.pinned,
            "models": self.recent,
            "commands": self.picking.used,
            "archived": self.archived,
            "snoozed": snooze::written(&self.snoozed),
            "tabs": tabs,
            "grid": {"at": self.at, "lanes": self.grid_state()},
            "folder": self.conv_at(0).cwd,
            "session": self.conv_at(0).session,
        });
        if let Value::Object(row) = row {
            prefs::queue(crate::data_dir().join("window.json"), row);
            cx.background_executor()
                .spawn(async { prefs::flush() })
                .detach();
        }
    }
}

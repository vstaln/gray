use super::*;

impl Gray {
    pub fn ask_key(
        &mut self,
        key: usize,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        if !ask.focus.is_focused(window) {
            return;
        }
        let stroke = &ev.keystroke;
        let held = stroke.modifiers;
        let plain = !(held.control || held.alt || held.platform);
        let typed = stroke
            .key_char
            .clone()
            .filter(|t| plain && !t.chars().any(char::is_control));
        let steers = matches!(stroke.key.as_str(), "up" | "down" | "left" | "right");
        if !steers && (ev.is_held || ask.disturbed.elapsed() < SETTLE) {
            ask.disturbed = Instant::now();
            if let Some(typed) = typed.filter(|_| ask.question()["no_other"] != true) {
                ask.reply.clone().update(cx, |r, cx| {
                    let text = format!("{}{typed}", r.value());
                    r.set_value(text.clone(), window, cx);
                    r.set_selected_range(text.len()..text.len(), cx);
                });
            }
            return;
        }
        let question = ask.question();
        let multi = question["multi"] == true;
        let options = question["options"].as_array().cloned().unwrap_or_default();
        if options.is_empty() {
            return;
        }
        let label = |i: usize| options.get(i).map(|o| text_of(o, "label"));
        let pressed = stroke.key.as_str();
        let scoped = options
            .get(ask.cursor)
            .and_then(|o| o["scopes"].as_array())
            .is_some_and(|s| !s.is_empty());
        match pressed {
            "left" if scoped => self.shift_scope(key, -1, window, cx),
            "right" if scoped => self.shift_scope(key, 1, window, cx),
            "up" | "left" => ask.cursor = (ask.cursor + options.len() - 1) % options.len(),
            "down" | "right" => ask.cursor = (ask.cursor + 1) % options.len(),
            "enter" if multi => return self.answer(key, None, window, cx),
            "enter" | "space" => {
                if let Some(label) = label(ask.cursor) {
                    return self.toggle_answer(key, &label, window, cx);
                }
            }
            _ => {
                let picked = pressed.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                if let Some(label) = picked.and_then(label) {
                    return self.toggle_answer(key, &label, window, cx);
                }
                if let Some(typed) = typed.filter(|_| question["no_other"] != true) {
                    ask.reply.clone().update(cx, |r, cx| {
                        let text = format!("{}{typed}", r.value());
                        r.set_value(text.clone(), window, cx);
                        r.set_selected_range(text.len()..text.len(), cx);
                        r.focus(window, cx);
                    });
                }
            }
        }
        self.sync(cx);
    }

    pub fn shift_scope(
        &mut self,
        key: usize,
        step: isize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        let options = ask.question()["options"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let count = options
            .get(ask.cursor)
            .and_then(|o| o["scopes"].as_array())
            .map_or(0, Vec::len);
        if count == 0 {
            return;
        }
        if let Some(row) = ask.scope.get_mut(ask.at)
            && let Some(at) = row.get_mut(ask.cursor)
        {
            *at = (*at + count).wrapping_add_signed(step) % count;
        }
        self.sync(cx);
    }

    pub fn toggle_answer(
        &mut self,
        key: usize,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        if ask.question()["multi"] == true {
            if !ask.picked.remove(label) {
                ask.picked.insert(label.to_string());
            }
            self.sync(cx);
        } else {
            self.answer(key, Some(label.to_string()), window, cx);
        }
    }

    pub fn answer(
        &mut self,
        key: usize,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        let typed = ask.reply.read(cx).value().trim().to_string();
        let options: Vec<Value> = ask.question()["options"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let fills = ask.open() && !options.is_empty();
        if fills && typed.is_empty() {
            let reply = ask.reply.clone();
            return reply.update(cx, |r, cx| r.focus(window, cx));
        }
        let first = options.get(ask.cursor).map(|o| text_of(o, "label"));
        let multi = ask.question()["multi"] == true;
        let chosen = match &label {
            Some(label) => options.iter().position(|o| text_of(o, "label") == *label),
            None => fills.then_some(ask.cursor),
        };
        let mut labels: Vec<String> = match label.or(first.filter(|_| fills)) {
            Some(label) => vec![label],
            None => std::mem::take(&mut ask.picked).into_iter().collect(),
        };
        if !multi
            && let Some(at) = chosen
            && let Some(scopes) = options
                .get(at)
                .and_then(|o| o["scopes"].as_array())
                .filter(|s| !s.is_empty())
        {
            let index = ask
                .scope
                .get(ask.at)
                .and_then(|row| row.get(at))
                .copied()
                .unwrap_or(0)
                .min(scopes.len() - 1);
            if let Some(name) = scopes[index].as_str() {
                labels.push(format!("scope: {name}"));
            }
        }
        if !typed.is_empty() {
            labels.push(typed);
        }
        if labels.is_empty() {
            return;
        }
        let id = text_of(ask.question(), "id");
        ask.answers.insert(id, json!(labels));
        ask.at += 1;
        if ask.at < ask.questions.len() {
            ask.preselect();
            self.prepare_reply(key, window, cx);
        } else {
            let row = json!({"type": "approve", "ask_id": ask.id, "answers": ask.answers});
            if let Some(conv) = self.by_key(key) {
                conv.ask = None;
            }
            self.send(key, "approve", row, window, cx);
        }
        self.sync(cx);
        self.refocus(window, cx);
    }

    pub fn ask_back(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.by_key(key).and_then(|c| c.ask.as_mut()) else {
            return;
        };
        ask.at = ask.at.saturating_sub(1);
        ask.preselect();
        let question = ask.question().clone();
        let said = ask.answers.remove(&text_of(&question, "id"));
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let said_labels = said
            .iter()
            .flat_map(|s| s.as_array().into_iter().flatten())
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>();
        let scope_at = said_labels.iter().find_map(|label| {
            options.iter().position(|o| {
                o["label"] == *label && o["scopes"].as_array().is_some_and(|s| !s.is_empty())
            })
        });
        let mut typed = String::new();
        if question["multi"] == true {
            ask.picked.clear();
        }
        for label in said_labels {
            if let Some(name) = label.strip_prefix("scope: ")
                && let Some(at) = scope_at
                && let Some(index) = options[at]["scopes"]
                    .as_array()
                    .and_then(|s| s.iter().position(|v| v.as_str() == Some(name)))
                && let Some(row) = ask.scope.get_mut(ask.at)
            {
                row[at] = index;
                continue;
            }
            match options.iter().position(|o| o["label"] == label) {
                Some(_) if question["multi"] == true => {
                    ask.picked.insert(label.into());
                }
                Some(at) => ask.cursor = at,
                None => typed = label.into(),
            }
        }
        let reply = ask.reply.clone();
        self.prepare_reply(key, window, cx);
        reply.update(cx, |r, cx| r.set_value(typed, window, cx));
        self.sync(cx);
        self.refocus(window, cx);
    }
}

impl Ask {
    pub fn approval(&self) -> bool {
        self.question()["id"] == "tool-approval"
    }

    pub fn question(&self) -> &Value {
        self.questions.get(self.at).unwrap_or(&Value::Null)
    }

    pub fn open(&self) -> bool {
        self.question()["options"]
            .as_array()
            .is_none_or(|o| o.iter().all(|o| o["freeform"] == true))
    }

    pub fn preselect(&mut self) {
        self.picked.clear();
        self.cursor = 0;
        self.scope = self
            .questions
            .iter()
            .map(|q| vec![0; q["options"].as_array().map_or(0, Vec::len)])
            .collect();
        let question = &self.questions[self.at];
        if question["default_all"] == true {
            for option in question["options"].as_array().into_iter().flatten() {
                self.picked.insert(text_of(option, "label"));
            }
        }
    }
}

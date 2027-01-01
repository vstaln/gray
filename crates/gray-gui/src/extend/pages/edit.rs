use super::*;

impl Gray {
    pub fn page_do(
        &mut self,
        id: String,
        argv: Vec<String>,
        sure: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.known_pages().into_iter().find(|p| p.id == id) else {
            return;
        };
        let key = argv.join(" ");
        if !sure && self.pages.sure.as_ref() != Some(&key) {
            self.pages.sure = Some(key);
            return cx.notify();
        }
        self.pages.sure = None;
        if !self.pages.busy.insert(key.clone()) {
            return;
        }
        let made = match argv.as_slice() {
            [new, name] if page.id == projects::PAGE && new == "new" => Some(name.clone()),
            _ => None,
        };
        let from = page.clone();
        let chats = self.chats_for(&page);
        let work = cx.background_spawn(async move {
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            let done = match from.plugin.is_empty() {
                true => projects::answer(&words, &chats).map(drop),
                false => from.ask(&argv).map(drop),
            };
            (done, read(&from, &chats))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (done, said) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pages.busy.remove(&key);
                match done {
                    Err(e) => complain(e, window, cx),
                    Ok(_) => {
                        let edit = this.pages.edit.as_ref();
                        if edit.is_some_and(|e| key.starts_with(&e.argv.join(" "))) {
                            this.pages.edit = None;
                        }
                        if let Some(name) = made.filter(|_| this.page_open(projects::PAGE)) {
                            let show = vec!["show".into(), name];
                            this.page_sub(projects::PAGE.into(), show, window, cx);
                        }
                    }
                }
                this.pages.touch_all();
                this.pages.asked.retain(|id, _| *id == page.id);
                this.page_said(page, said, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn page_edit(
        &mut self,
        page: String,
        argv: Vec<String>,
        text: String,
        hint: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pages.sure = None;
        self.set_aside(cx);
        let names = page == projects::PAGE && argv == ["new"];
        let fresh = names || argv.first().is_some_and(|w| w.starts_with('/'));
        let typed = self.pages.typed.remove(&(page.clone(), argv.clone()));
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(if names { 1 } else { 2 }, 12)
                .submit_on_enter(fresh);
            input.set_placeholder(hint, window, cx);
            input.set_value(typed.unwrap_or_else(|| text.clone()), window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let _typed = cx.subscribe_in(
            &input,
            window,
            move |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { shift: false, .. } if fresh => {
                    this.page_keep(true, window, cx)
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        self.pages.edit = Some(Edit {
            page,
            argv,
            input,
            was: text,
            _typed,
        });
        cx.notify();
    }

    pub(super) fn seed_fields(
        &mut self,
        page: &str,
        said: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sections = said["sections"].as_array().into_iter().flatten();
        let lists = sections.map(|s| &s["actions"]).chain([&said["actions"]]);
        let mut gone: BTreeSet<_> = self.pages.fields.keys().cloned().collect();
        gone.retain(|(of, _)| of == page);
        for action in lists.filter_map(Value::as_array).flatten() {
            let Some(text) = action["edit"].as_str().filter(|_| action["open"] == true) else {
                continue;
            };
            let key = (page.to_string(), actions::texts(&action["argv"]));
            gone.remove(&key);
            if let Some(field) = self.pages.fields.get_mut(&key) {
                let was = std::mem::replace(&mut field.was, text.into());
                if was != text && field.input.read(cx).value() == was {
                    field.input.update(cx, |input, cx| {
                        input.set_value(text.to_string(), window, cx)
                    });
                }
                continue;
            }
            let hint = action["hint"].as_str().unwrap_or_default().to_string();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(text.to_string())
            });
            let of = key.clone();
            let _typed = cx.subscribe_in(
                &input,
                window,
                move |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.send_field(&of, window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
            let was = text.to_string();
            self.pages.fields.insert(key, Field { input, was, _typed });
        }
        self.pages.fields.retain(|key, _| !gone.contains(key));
    }

    fn send_field(
        &mut self,
        key: &(String, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.pages.fields.get(key) else {
            return;
        };
        let text = field.input.read(cx).value().trim().to_string();
        if text.is_empty() && field.was.is_empty() {
            return;
        }
        let (page, mut argv) = key.clone();
        argv.push(text);
        self.page_do(page, argv, true, window, cx);
    }

    pub(super) fn page_fields(
        &self,
        page: &str,
        actions: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mut out = Vec::new();
        for action in actions.as_array().into_iter().flatten() {
            let key = (page.to_string(), actions::texts(&action["argv"]));
            let Some(field) = self.pages.fields.get(&key) else {
                continue;
            };
            let label = action["label"].as_str().unwrap_or_default().to_string();
            let icon = action["icon"].as_str().and_then(GIcon::named);
            let typed = !field.input.read(cx).value().is_empty();
            let input = field.input.clone();
            let id = SharedString::from(format!("{page}-{}-clear", key.1.join(" ")));
            out.push(
                h_flex()
                    .h(ink.row(40.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .children(icon.map(|i| Icon::new(i).size(px(16.)).text_color(ink.mute)))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&field.input)
                                .appearance(false)
                                .text_size(ink.size(14.))
                                .aria_label(label),
                        ),
                    )
                    .when(typed, |s| {
                        s.child(
                            Button::new(id)
                                .ghost()
                                .size(px(28.))
                                .p_0()
                                .child(Icon::new(GIcon::Close).size(px(14.)).text_color(ink.mute))
                                .tooltip("Clear")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    input.update(cx, |input, cx| {
                                        input.set_value("", window, cx);
                                        input.focus(window, cx);
                                    });
                                    this.send_field(&key, window, cx);
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        out
    }

    pub(super) fn set_aside(&mut self, cx: &App) {
        let Some(edit) = self.pages.edit.take() else {
            return;
        };
        let text = edit.input.read(cx).value().to_string();
        if text != edit.was && !text.trim().is_empty() {
            self.pages.typed.insert((edit.page, edit.argv), text);
        }
    }

    pub fn page_keep(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !keep {
            self.pages.edit = None;
            return cx.notify();
        }
        let Some(edit) = &self.pages.edit else { return };
        let text = edit.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (page, mut argv) = (edit.page.clone(), edit.argv.clone());
        if let Some(command) = argv.first().filter(|w| w.starts_with('/')) {
            let line = format!("{command} {text}");
            self.pages.edit = None;
            self.at = 0;
            self.act(Act::New, window, cx);
            return self.page_run(0, &line, window, cx);
        }
        argv.push(text);
        self.page_do(page, argv, true, window, cx);
    }

    pub fn page_again(&mut self, id: String, cx: &mut Context<Self>) {
        self.pages.said.remove(&id);
        self.pages.asked.remove(&id);
        cx.notify();
    }
}

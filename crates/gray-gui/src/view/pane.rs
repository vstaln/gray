use super::*;

impl Gray {
    pub fn first_tab(&self) -> Act {
        let added = self.parts("pane");
        let shown = |tab: String| match tab.as_str() {
            _ if added.iter().any(|p| p.id == tab) => Some(Act::PagePane(tab)),
            _ if !self.prefs.shows(&format!("{tab}_tab")) => None,
            "changes" => Some(Act::Pane("changes")),
            "live" => Some(Act::Pane("live")),
            "browser" => Some(Act::Pane("browser")),
            _ => None,
        };
        let mut tabs = self.prefs.order("pane", &TABS).into_iter();
        tabs.find_map(shown).unwrap_or(Act::Pane("changes"))
    }

    pub fn pick_tab(&mut self, key: String, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let open = match self.pane_view.pane {
            Some("plugin") => self.pages.pane.clone(),
            Some(tab) => Some(format!("{tab}_tab")),
            None => None,
        };
        self.act(Act::Shown(key.clone(), on), window, cx);
        if !on && open == Some(key) {
            match self.first_tab() {
                Act::Pane(tab) if self.pane_view.pane == Some(tab) => {}
                next => self.act(next, window, cx),
            }
        }
    }

    fn tabs_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let me = cx.weak_entity();
        let added = crate::extend::pages::added("pane");
        let named = |id: String| {
            let part = TABS.iter().find(|p| p.id == id);
            let (key, title) = match part {
                Some(part) => (part.switch?[1].to_string(), part.title.to_string()),
                None => added.iter().find(|a| a.0 == id).cloned()?,
            };
            let on = self.prefs.shows(&key);
            Some((key, title, on))
        };
        let order = self.prefs.order("pane", &TABS).into_iter();
        let mut tabs: Vec<_> = order.filter_map(named).collect();
        tabs.push(("split".into(), "Chat".into(), self.prefs.shows("split")));
        Button::new("pane-tabs-pick")
            .ghost()
            .flex_none()
            .size(px(22.))
            .p_0()
            .child(Self::dots(&ink))
            .tooltip("Choose tabs")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let menu = tabs.iter().fold(menu, |menu, (key, title, on)| {
                    let act = Act::PickTab(key.clone(), !on);
                    menu.item(choice(&me, title.clone(), act).checked(*on))
                });
                menu.separator()
                    .item(choice(&me, "Arrange", Act::Tab(app::Tab::Layout)))
            })
    }

    pub fn pane(
        &mut self,
        id: &'static str,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let titled = |title: String| {
            h_flex().gap(px(10.)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
        };
        let note = |said: &'static str| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .min_h_0()
                .px(px(32.))
                .text_color(ink.mute)
                .child(div().max_w(px(320.)).min_w_0().text_center().child(said))
                .into_any_element()
        };
        let file = self
            .files_view
            .viewed
            .as_ref()
            .filter(|_| id == "file")
            .map(|(path, _)| path.clone());
        let (title, body) = match id {
            "widget" => {
                let title = plugins::widget_name().unwrap_or("Plugin widget".into());
                let body = match &self.widget {
                    Some(text) => printed(text, &ink)
                        .id("widget-pane")
                        .flex_1()
                        .min_h_0()
                        .px(px(20.))
                        .overflow_y_scroll()
                        .into_any_element(),
                    None => note("No plugin has a widget here"),
                };
                (titled(title), body)
            }
            "plugin" => match self.pane_page() {
                Some(_) => (div(), self.page_pane(cx)),
                None => (titled("Plugin".into()), note("No plugin has a tab here")),
            },
            "live" => {
                let follow_toggle = h_flex()
                    .id("pane-follow")
                    .flex_none()
                    .gap(px(6.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child("Auto-open")
                    .child(
                        self.switch(
                            "Show code here as it is written",
                            vec!["pane", "follow"],
                            self.prefs.follows(),
                            cx,
                        )
                        .small(),
                    )
                    .tooltip(|window, cx| {
                        let said = "Open this pane when Gray writes code";
                        Tooltip::new(said).build(window, cx)
                    });
                let live_head = h_flex()
                    .flex_none()
                    .min_w_0()
                    .px(px(20.))
                    .py(px(8.))
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(self.live_title(&ink, cx).flex_1().min_w_0())
                    .child(follow_toggle);
                let live_body = self.live_pane(&ink, cx);
                let body = v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(live_head)
                    .child(live_body);
                (div(), body.into_any_element())
            }
            "jobs" => (div(), self.jobs_pane(&ink, cx)),
            "browser" => match self.pane_view.browser.clone() {
                Some(browser) => {
                    let bar = browser.update(cx, |browser, cx| browser.bar(cx));
                    let body = v_flex()
                        .flex_1()
                        .min_h_0()
                        .child(bar.flex_none().h(ink.row(40.)).px(px(12.)))
                        .child(browser);
                    (div(), body.into_any_element())
                }
                None => (div(), note("The browser is closed")),
            },
            "file" => match &self.files_view.viewed {
                Some((path, shown)) => {
                    let is_md = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown")
                    });
                    let body = match shown {
                        Shown::Text(raw, _) if is_md && !self.markdown_source => div()
                            .id("file-md-preview")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(20.))
                            .child(markdown("pane-md-doc", raw, cx))
                            .into_any_element(),
                        Shown::Text(_, state) => Diff::new(state)
                            .header_visible(false)
                            .change_indicator(DiffChangeIndicator::None)
                            .soft_wrap(true)
                            .border_0()
                            .bg(gpui_kit::transparent_black())
                            .flex_1()
                            .min_h_0()
                            .into_any_element(),
                        Shown::Diff(state) => Diff::new(state)
                            .header_visible(false)
                            .hunk_separator(gpui_kit::component::diff::DiffHunkSeparator::LineInfo)
                            .line_number(
                                self.pane_view.pane_width >= crate::code::changes::NUMBERED,
                            )
                            .soft_wrap(true)
                            .border_0()
                            .bg(gpui_kit::transparent_black())
                            .flex_1()
                            .min_h_0()
                            .into_any_element(),
                        Shown::Picture => self
                            .easel_view(false, cx)
                            .unwrap_or_else(|| note("This picture cannot be shown")),
                        Shown::Nothing(said) => note(said),
                    };
                    let near = path.strip_prefix(&self.files_view.tree_of).ok();
                    let near = near.or(path.file_name().map(Path::new)).unwrap_or(path);
                    (titled(near.display().to_string()), body)
                }
                None => (div(), note("No file is open")),
            },
            _ => {
                let body = match self.files_view.changes.clone() {
                    Some(state) => self.changes_body(state, window, cx),
                    None => note(self.no_changes()),
                };
                let body = v_flex()
                    .flex_1()
                    .min_h_0()
                    .children(self.changes_bar(cx))
                    .child(body);
                (div(), body.into_any_element())
            }
        };
        let is_md_file = file.as_ref().is_some_and(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"))
        });
        let canvas_tab = |label: String, on: bool, act: Act, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("canvas-tab-{label}")))
                .ghost()
                .xsmall()
                .flex_none()
                .rounded(ink.round)
                .px(px(8.))
                .when(on, |s| s.bg(ink.pick))
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(if on { ink.text } else { ink.mute })
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !on {
                        this.act(act.clone(), window, cx)
                    }
                }))
        };
        let mut tabs = h_flex()
            .id("pane-tabs")
            .min_w_0()
            .ml(px(-8.))
            .gap(px(2.))
            .overflow_x_scroll();
        let added = self.parts("pane");
        for tab in self.prefs.order("pane", &TABS) {
            if id != tab && !self.prefs.shows(&format!("{tab}_tab")) {
                continue;
            }
            let (own, label) = match tab.as_str() {
                "changes" => ("changes", "Changes"),
                "live" => ("live", "Live"),
                "file" if self.files_view.viewed.is_some() => ("file", "File"),
                "browser" => ("browser", "Browser"),
                "jobs" if id == "jobs" => match self.team_at(self.jobs_at()) {
                    Some(_) => ("jobs", "Team"),
                    None => ("jobs", "Background"),
                },
                "widget" if self.widget.is_some() => ("widget", "Widget"),
                _ => {
                    if let Some(page) = added.iter().find(|p| p.id == tab) {
                        let on = id == "plugin" && self.pages.pane.as_ref() == Some(&tab);
                        let act = Act::PagePane(tab);
                        tabs = tabs.child(canvas_tab(page.title.clone(), on, act, cx));
                    }
                    continue;
                }
            };
            tabs = tabs.child(canvas_tab(label.into(), id == own, Act::Pane(own), cx));
        }
        if self.prefs.shows("split") {
            let act = Act::Split(Way::Right);
            tabs = tabs.child(
                canvas_tab("Chat".into(), false, act, cx).tooltip("Open a second chat here"),
            );
        }
        let title = h_flex()
            .gap(px(12.))
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(2.))
                    .child(tabs)
                    .child(self.tabs_menu(cx)),
            )
            .child(title.flex_1().min_w_0().overflow_hidden());
        v_flex()
            .size_full()
            .child(
                self.topbar(Some(title), hidden, cx)
                    .h(ink.row(40.))
                    .when(is_md_file, |s| {
                        let source = self.markdown_source;
                        s.child(
                            Button::new("md-toggle")
                                .ghost()
                                .xsmall()
                                .rounded(ink.round)
                                .px(px(8.))
                                .child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(if source { "Preview" } else { "Source" }),
                                )
                                .tooltip(if source {
                                    "Show rendered Markdown"
                                } else {
                                    "Show Markdown source"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.markdown_source = !this.markdown_source;
                                    cx.notify();
                                })),
                        )
                    })
                    .children(
                        self.files_view
                            .viewed
                            .as_ref()
                            .filter(|(_, shown)| id == "file" && matches!(shown, Shown::Picture))
                            .into_iter()
                            .flat_map(|(path, _)| {
                                let large = Act::Enlarge(path.clone());
                                let keep = Act::Keep(path.clone());
                                [
                                    self.icon_button(
                                        "large-file",
                                        GIcon::Expand,
                                        "Enlarge",
                                        large,
                                        cx,
                                    ),
                                    self.icon_button(
                                        "keep-file",
                                        GIcon::Corner,
                                        "Keep in a corner",
                                        keep,
                                        cx,
                                    ),
                                ]
                            }),
                    )
                    .children(file.into_iter().flat_map(|path| {
                        let shown = if remote::far(&path) { 1 } else { 3 };
                        [
                            self.icon_button(
                                "add-file",
                                GIcon::Clip,
                                "Add to message",
                                Act::Add(path.clone()),
                                cx,
                            ),
                            self.icon_button(
                                "edit-file",
                                GIcon::Compose,
                                "Open in editor",
                                Act::Edit(path.clone()),
                                cx,
                            ),
                            self.icon_button(
                                "reveal-file",
                                GIcon::ExternalLink,
                                "Open in its app",
                                Act::Reveal(path),
                                cx,
                            ),
                        ]
                        .into_iter()
                        .take(shown)
                    }))
                    .when(!self.prefs.shows("panel"), |s| {
                        s.child(self.icon_button(
                            "close-pane",
                            GIcon::Close,
                            "Close",
                            Act::Unpane,
                            cx,
                        ))
                    }),
            )
            .child(body)
            .children(self.commit_bar(id, window, cx))
            .children(self.pr_line(id, cx))
            .into_any_element()
    }

    pub fn connection_form(&self, id: &str, name: &str, ink: &Ink, cx: &mut Context<Self>) -> Div {
        v_flex()
            .p(px(16.))
            .gap(px(12.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(brands::logo(brands::provider(id, name), 18., ink))
                    .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                    .child(
                        Button::new("close-connect")
                            .ghost()
                            .small()
                            .icon(GIcon::Close)
                            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                    ),
            )
            .when(!self.join_hint().is_empty(), |s| {
                s.child(
                    h_flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.search).text_size(ink.size(14.))),
                        )
                        .child(
                            Button::new("connect-provider")
                                .primary()
                                .rounded(ink.round)
                                .disabled(!self.join_ready())
                                .label("Connect")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.accept(window, cx);
                                })),
                        ),
                )
            })
            .children(
                self.join_said()
                    .filter(|_| self.join_ready())
                    .map(|why| div().text_color(ink.mute).child(why)),
            )
    }

    pub fn choices_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picking.picker.as_ref()?;
        if self.join_ready() {
            return None;
        }
        let split = picker.kind == Kinds::Split;
        let share = 0.45;
        let agents = picker.kind == Kinds::Subagents;
        let fonts = matches!(picker.kind, Kinds::TextFonts | Kinds::CodeFonts);
        let models = matches!(picker.kind, Kinds::Models | Kinds::Part(_));
        let empty = self.search.read(cx).value().trim().is_empty();
        let laned = match picker.kind {
            Kinds::Models => picker.lane != RECENT && empty,
            Kinds::Part(at) => self.part_lanes(at).len() > 1 && empty,
            _ => false,
        };
        let retry = laned
            && matches!(picker.shown.as_slice(), [c] if matches!(c.act, Act::RefreshModels(_)));
        if retry && self.wanted_lane.as_ref() == Some(&picker.lane) && self.cataloguing {
            return Some(
                div()
                    .p(px(18.))
                    .text_color(ink.mute)
                    .child("Loading models…")
                    .into_any_element(),
            );
        }
        if picker.shown.is_empty() {
            let said = match picker.kind {
                kind if kind.inline() => return None,
                Kinds::Models if self.machines.unlisted.is_some() => {
                    self.machines.unlisted.clone().unwrap_or_default()
                }
                Kinds::Models if self.cataloguing => match &self.machines.catalog_of {
                    Some(machine) => format!("Loading models from {machine}…"),
                    None => "Loading models…".to_string(),
                },
                Kinds::Branches if !self.branches_loaded() => "Loading branches…".into(),
                Kinds::Models if self.search.read(cx).value().trim().is_empty() => NO_MODEL.into(),
                Kinds::Accounts if self.accounts.loading => "Loading accounts…".into(),
                Kinds::Bindable | Kinds::Placeable if self.picking.commands.is_empty() => {
                    "Start a chat to use slash commands".into()
                }
                _ if picker.seek.is_some() => return None,
                Kinds::Undo | Kinds::History if self.search.read(cx).value().is_empty() => {
                    "No messages yet".into()
                }
                Kinds::Roam => self.machines.told(),
                Kinds::Connect => self.join_said()?,
                Kinds::Password => "Used once to add your SSH key there. It is not saved.".into(),
                Kinds::Machines if self.search.read(cx).value().is_empty() => {
                    "Type the machine as user@host".into()
                }
                Kinds::Stash if self.search.read(cx).value().is_empty() => {
                    "Nothing is stashed".into()
                }
                _ => "Nothing matches".into(),
            };
            return Some(
                div()
                    .px(px(16.))
                    .py(px(14.))
                    .text_color(ink.mute)
                    .child(said)
                    .into_any_element(),
            );
        }
        let filled = split || models || Self::place_kind(picker.kind) || self.search_inside();
        let mut body = v_flex()
            .id("choices")
            .when(!filled, |s| s.max_h(px((self.tall * 0.55).max(240.))))
            .when(filled, |s| s.flex_1().min_h_0())
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .p(px(8.))
            .when(agents, |s| s.mt(px(8.)).pt(px(0.)));
        let trouble = match picker.kind {
            Kinds::Models if retry => Some(
                self.machines
                    .unlisted
                    .clone()
                    .unwrap_or_else(|| "No models loaded".into()),
            ),
            Kinds::Connect => self.join_said(),
            kind => self.machines.trouble(kind),
        };
        body = body.children(trouble.map(|why| {
            div()
                .flex_none()
                .px(px(10.))
                .pt(ink.gap(6.))
                .pb(ink.gap(10.))
                .text_color(ink.mute)
                .child(why)
        }));
        let start = picker.first_row();
        let end = picker.shown.len().min(start + ROWS_SHOWN);
        let more = picker.shown.len() - (end - start);
        let mut group = "";
        for (i, choice) in picker.shown.iter().enumerate().take(end).skip(start) {
            let act = choice.act.clone();
            let state = match &choice.act {
                Act::RunOn(place) if picker.kind == Kinds::Runs && self.runs_here(place) => {
                    Some(Icon::new(GIcon::Check).size(px(14.)).into_any_element())
                }
                Act::Beside(id) | Act::Below(id) | Act::Open(id) => self.state(id, &ink),
                _ => None,
            };
            let logo = match &choice.act {
                Act::Model(from, id) if models => {
                    let brand = match laned && picker.lane.starts_with(MIXED) {
                        true => brands::provider(from, &choice.detail),
                        false => brands::model(id, &choice.title, from),
                    };
                    Some(brands::logo(brand, 15., &ink))
                }
                Act::Part(provider, _, id) => {
                    let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
                    let brand =
                        brands::model(raw, &choice.title, provider.as_deref().unwrap_or(""));
                    Some(brands::logo(brand, 15., &ink))
                }
                Act::RefreshModels(_) => {
                    Some(brands::mark(GIcon::Refresh.path(), 15., &ink).into_any_element())
                }
                Act::Connect(id) if models && id.is_empty() => {
                    Some(brands::mark(GIcon::Globe.path(), 15., &ink).into_any_element())
                }
                Act::Connect(id) if models => {
                    Some(brands::logo(brands::provider(id, &choice.title), 15., &ink))
                }
                _ => None,
            };
            let run = match &choice.act {
                Act::Subagent(run) if choice.group == "Working" => Some(run.clone()),
                _ => None,
            };
            let asked = run.as_ref().and_then(|run| self.stopping.get(run));
            let refused = asked.and_then(Clone::clone);
            let stop = run.map(|run| {
                let going = matches!(asked, Some(None));
                let keys = prefs::label("secondary-backspace");
                let button = Button::new(("stop-one", i))
                    .outline()
                    .small()
                    .rounded(ink.round)
                    .label(if going { "Stopping" } else { "Stop" })
                    .disabled(going)
                    .tooltip(format!("Stop only this one ({keys})"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.act(Act::StopSubagents(vec![run.clone()]), window, cx)
                    }));
                div()
                    .flex_none()
                    .w(ink.row(84.))
                    .flex()
                    .justify_end()
                    .when(i != picker.at && asked.is_none(), |s| {
                        s.invisible().group_hover("choice", |s| s.visible())
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(button)
            });
            let menu = picker.kind == Kinds::Slash;
            let quiet = menu
                && i != picker.at
                && picker
                    .shown
                    .iter()
                    .any(|c| matches!(c.act, Act::AllCommands));
            let title = match menu && picker.slash_cmd.is_none() {
                true => choice.title.trim_start_matches('/').to_string(),
                false => choice.title.clone(),
            };
            let slash = choice.title.starts_with('/') && !choice.detail.is_empty();
            let heading = (choice.group != group).then_some(choice.group);
            group = choice.group;
            body = body.child(
                v_flex()
                    .flex_none()
                    .when_some(heading, |s, heading| {
                        s.child(
                            div()
                                .px(px(10.))
                                .pt(ink.gap(14.))
                                .pb(ink.gap(6.))
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(heading),
                        )
                    })
                    .child(
                        h_flex()
                            .id(("choice", i))
                            .group("choice")
                            .when(!agents, |s| s.h(ink.row(34.)))
                            .when(agents, |s| s.min_h(ink.row(34.)).py(ink.gap(6.)))
                            .px(px(10.))
                            .gap(px(10.))
                            .rounded(ink.round)
                            .cursor_pointer()
                            .when(i == picker.at, |s| s.bg(ink.pick))
                            .when(i != picker.at, |s| s.hover(|s| s.bg(ink.hover)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                            .when(!fonts && !split && !models && !menu, |s| {
                                s.child(Icon::new(choice.icon).size(px(16.)).text_color(ink.mute))
                            })
                            .children(logo)
                            .child(
                                div()
                                    .min_w_0()
                                    .when(slash, |s| s.flex_none().max_w(relative(0.5)))
                                    .when(!slash, |s| s.flex_1())
                                    .child(div().truncate().child(title))
                                    .children(
                                        match &choice.act {
                                            Act::Subagent(run) => self.about_subagent(run),
                                            _ => None,
                                        }
                                        .map(|said| {
                                            div()
                                                .text_size(ink.size(12.))
                                                .text_color(ink.mute)
                                                .line_clamp(2)
                                                .text_ellipsis()
                                                .child(said)
                                        }),
                                    )
                                    .children(refused.map(|why| {
                                        div()
                                            .text_size(ink.size(12.))
                                            .text_color(ink.del)
                                            .child(why)
                                    })),
                            )
                            .children(match &choice.act {
                                Act::Subagent(run) => {
                                    Some(brands::logo(self.subagent_brand(run), 14., &ink))
                                }
                                _ => None,
                            })
                            .when(!laned || matches!(choice.act, Act::Connect(_)), |s| {
                                s.child(
                                    div()
                                        .when(slash, |s| s.flex_1().min_w_0().text_right())
                                        .when(!slash, |s| s.flex_none().max_w(relative(share)))
                                        .when(agents, |s| s.w(px(190.)))
                                        .truncate()
                                        .when(quiet, |s| {
                                            s.invisible().group_hover("choice", |s| s.visible())
                                        })
                                        .when(matches!(choice.act, Act::Folder(_)), |s| {
                                            s.text_ellipsis_start()
                                        })
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(choice.detail.clone()),
                                )
                            })
                            .when(matches!(choice.act, Act::AllCommands), |s| {
                                let more = Icon::new(choice.icon).size(px(14.));
                                s.child(more.text_color(ink.mute))
                            })
                            .when(models && choice.icon == GIcon::Check, |s| {
                                s.child(Icon::new(GIcon::Check).size(px(14.)))
                            })
                            .children(state)
                            .when(agents && stop.is_none(), |s| {
                                s.child(div().flex_none().w(ink.row(84.)))
                            })
                            .children(stop),
                    ),
            );
        }
        body = body.children((more > 0).then(|| {
            div()
                .flex_none()
                .px(px(10.))
                .py(ink.gap(6.))
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .child(format!("{more} more. Type to narrow the list."))
        }));
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .when(filled, |s| s.flex_1().min_h_0())
                .child(body)
                .vertical_scrollbar(&picker.scroll)
                .into_any_element(),
        )
    }

    pub fn search_row(&self, kind: Kinds, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let input = Input::new(&self.search)
            .appearance(false)
            .text_size(ink.size(14.));
        let running = match kind {
            Kinds::Subagents => self.stoppable().len(),
            _ => 0,
        };
        let asking = self
            .stop_asked
            .is_some_and(|at| at.elapsed() < crate::agents::subagents::ASKS);
        h_flex()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(input))
            .when(running > 1, |s| {
                let mark = if asking { "?" } else { "" };
                s.child(
                    Button::new("stop-all")
                        .ghost()
                        .small()
                        .flex_none()
                        .rounded(ink.round)
                        .when(asking, |b| b.text_color(ink.del))
                        .label(format!("Stop all {running}{mark}"))
                        .on_click(cx.listener(|this, _, _, cx| this.stop_all(cx))),
                )
            })
    }

    pub fn place_picker(
        &self,
        side: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.picking.picker.as_ref()?;
        if !self.near || self.at != side {
            return None;
        }
        let room = (self.span(side) - 56.).clamp(200., self.prefs.width().1);
        let folders = picker.kind == Kinds::Folders;
        let panel = h_flex()
            .items_start()
            .w(px(room.min(if folders { 620. } else { 460. })))
            .when(folders, |s| s.h(px(380.)))
            .border(ink.edge)
            .border_color(ink.line)
            .rounded(ink.round)
            .bg(ink.frame)
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(folders, |s| {
                s.child(self.place_column(picker.kind, ink, cx))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(folders, |s| s.h_full())
                    .child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .pt(px(8.))
                            .child(self.search_row(picker.kind, ink, cx)),
                    )
                    .children(self.choices_list(cx)),
            );
        let menu = anchored()
            .anchor(Anchor::BottomLeft)
            .snap_to_window_with_margin(px(8.))
            .child(risen(("place-in", side), panel, ink.moves));
        Some(
            div()
                .absolute()
                .top(px(-8.))
                .left_0()
                .child(deferred(menu).with_priority(1))
                .into_any_element(),
        )
    }
}

use super::*;

impl Gray {
    pub fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.arrange();
        let ink = ink(cx);
        let left = self.prefs.sidebar_left();
        let mut nav = v_flex()
            .flex_none()
            .px(px(8.))
            .pb(ink.gap(8.))
            .gap(ink.gap(1.));
        let items = self.prefs.items();
        for item in items.clone() {
            let from = pages::find(&item)
                .map(|p| p.plugin)
                .filter(|p| !p.is_empty());
            let less: Vec<String> = items.iter().filter(|i| **i != item).cloned().collect();
            let hide = Act::Set(vec!["sidebar", "items"], Some(json!(less)));
            let remove = hide.clone();
            let minus = SharedString::from(format!("remove-{item}"));
            let row = match views::find(&item, Place::Sidebar) {
                Some(view) => {
                    let on = self.settings.is_none();
                    let on = match view.id {
                        "inbox" => on && self.home && self.pages.open.is_none(),
                        "main" => on && !self.home && self.main_at(0),
                        "new" => on && !self.home && self.conv_at(0).blank() && !self.main_at(0),
                        "plugins" => self.settings == Some(app::Tab::Plugins),
                        "search" => self.searching(),
                        _ => false,
                    };
                    self.nav(view.title.into(), view.icon, on, view.open(), cx)
                }
                None if pages::find(&item).is_some() => {
                    let Some(page) = pages::find(&item) else {
                        continue;
                    };
                    let on = self.page_open(&item);
                    let badge = self.page_badge(&item);
                    self.nav(page.title, page.icon, on, Act::Page(item), cx)
                        .children(badge.map(|n| {
                            div()
                                .ml_auto()
                                .flex_none()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(n.to_string())
                        }))
                }
                None => {
                    let act = Act::Slash(item.trim_start_matches('/').into());
                    self.nav(item, GIcon::SquareTerminal, false, act, cx)
                }
            };
            let row = row.group("nav").child(
                div()
                    .ml_auto()
                    .flex_none()
                    .invisible()
                    .group_hover("nav", |s| s.visible())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new(minus)
                            .ghost()
                            .size(px(22.))
                            .p_0()
                            .child(Icon::new(GIcon::Minus).size(px(14.)).text_color(ink.mute))
                            .tooltip("Remove from sidebar")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.act(remove.clone(), window, cx)
                            })),
                    ),
            );
            let me = cx.weak_entity();
            let row = row.context_menu(move |menu, _, _| {
                let menu = match &from {
                    Some(plugin) => menu.label(format!("From the {plugin} plugin")),
                    None => menu,
                };
                menu.item(choice(&me, "Hide from sidebar", hide.clone()))
                    .item(choice(&me, "Arrange sidebar", Act::Tab(app::Tab::Layout)))
            });
            nav = nav.child(row);
        }
        let nav = nav.child(self.nav_add(items, cx));
        v_flex()
            .relative()
            .w(px(self.sidebar_view.sidebar_width))
            .h_full()
            .flex_none()
            .bg(ink.side)
            .when(left, |s| s.border_r(ink.edge))
            .when(!left, |s| s.border_l(ink.edge))
            .border_color(ink.line)
            .child(
                h_flex()
                    .h(ink.row(40.))
                    .flex_none()
                    .pl(px(18.))
                    .pr(px(12.))
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .id("home-mark")
                            .gap(px(9.))
                            .when(self.prefs.shows("inbox") && !self.inbox().is_empty(), |s| {
                                s.cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.act(Act::Home, window, cx)
                                    }))
                            })
                            .child(
                                svg()
                                    .path("icons/gray-logo.svg")
                                    .size(px(20.))
                                    .flex_none()
                                    .text_color(ink.text),
                            )
                            .child(
                                div()
                                    .text_size(ink.size(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Gray"),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        self.icon_button("back", GIcon::ChevronLeft, "Back", Act::Go(-1), cx)
                            .disabled(self.onward(-1).is_none()),
                    )
                    .child(
                        self.icon_button("forward", GIcon::ChevronRight, "Forward", Act::Go(1), cx)
                            .disabled(self.onward(1).is_none()),
                    )
                    .child(self.icon_button(
                        "hide",
                        GIcon::PanelLeft,
                        "Hide sidebar",
                        Act::Sidebar,
                        cx,
                    )),
            )
            .child(nav)
            .child(self.chats_head(cx))
            .child(
                div().flex_1().min_h_0().child(
                    list(
                        self.side_list.clone(),
                        cx.processor(|this, ix: usize, _, cx| {
                            if ix + 1 == this.side.len() {
                                this.load_older(cx);
                            }
                            this.side_row(ix, cx)
                        }),
                    )
                    .size_full(),
                ),
            )
            .child(self.page_beside(cx))
            .child(self.tree_view(cx))
            .child(
                div()
                    .flex_none()
                    .p(px(8.))
                    .border_t(ink.edge)
                    .border_color(ink.line)
                    .child(self.nav(
                        "Settings".into(),
                        GIcon::Settings,
                        self.settings.is_some_and(|tab| tab != app::Tab::Plugins),
                        Act::Settings,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("sidebar-edge")
                    .absolute()
                    .top_0()
                    .when(left, |s| s.right(px(-3.)))
                    .when(!left, |s| s.left(px(-3.)))
                    .w(px(6.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
                    .on_click(cx.listener(|this, click: &ClickEvent, _, cx| {
                        if click.click_count() == 2 {
                            this.sidebar_view.sidebar_width = SIDEBAR;
                            this.save_window(cx);
                            cx.notify();
                        }
                    })),
            )
    }

    pub fn state(&self, session: &str, ink: &Ink) -> Option<AnyElement> {
        let conv = self.of_session(session);
        let word = |word: &'static str, color| {
            div()
                .flex_none()
                .text_size(ink.size(12.))
                .text_color(color)
                .child(word)
                .into_any_element()
        };
        if conv.is_some_and(|c| c.ask.is_some()) {
            Some(word("Waiting", ink.warn))
        } else if conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true) {
            Some(word("Working", ink.mute))
        } else if self.unread.contains(session) {
            let mark = div().size(px(7.)).flex_none().bg(ink.text);
            Some(mark.into_any_element())
        } else {
            None
        }
    }

    pub fn nav_add(&self, items: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let me = cx.weak_entity();
        let views: Vec<(String, String)> = views::at(Place::Sidebar)
            .filter(|v| self.prefs.view_shown(v.id))
            .map(|v| (v.id.to_string(), v.title.to_string()))
            .collect();
        Button::new("nav-add")
            .ghost()
            .w_full()
            .h(ink.row(28.))
            .px(px(9.))
            .rounded(ink.round)
            .tooltip("Add to sidebar")
            .child(
                h_flex()
                    .w_full()
                    .gap(px(10.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(
                        div()
                            .w(px(17.))
                            .flex()
                            .justify_center()
                            .child(Icon::new(GIcon::Plus).size(px(14.)).text_color(ink.mute)),
                    )
                    .child("Add"),
            )
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                let pages = pages::all().into_iter().map(|p| (p.id, p.title));
                let mut menu = menu;
                for (id, title) in views
                    .iter()
                    .cloned()
                    .chain(pages)
                    .filter(|(id, _)| !items.contains(id))
                {
                    let mut more = items.clone();
                    more.push(id);
                    let act = Act::Set(vec!["sidebar", "items"], Some(json!(more)));
                    menu = menu.item(choice(&me, title, act));
                }
                menu.separator()
                    .item(choice(&me, "A command", Act::Placeable))
                    .item(choice(&me, "Arrange", Act::Tab(app::Tab::Layout)))
            })
    }

    pub fn nav(
        &self,
        name: String,
        icon: GIcon,
        on: bool,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (ink, ring) = (ink(cx), cx.theme().ring);
        h_flex()
            .id(SharedString::from(format!("nav-{name}")))
            .h(ink.row(34.))
            .px(px(9.))
            .gap(px(10.))
            .rounded(ink.round)
            .cursor_pointer()
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .when(on, |s| s.bg(ink.pick))
            .when(!on, |s| s.hover(|s| s.bg(ink.hover)))
            .when(self.prefs.flag(&["sidebar", "icons"], true), |s| {
                s.child(Icon::new(icon).size(px(17.)))
            })
            .child(div().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    pub fn side_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.side.get(ix) {
            Some(Side::Session(i)) => self.session_row(*i, cx).into_any_element(),
            Some(Side::Shelf(shelf)) => self.shelf_row(shelf, cx),
            Some(Side::Under(said)) => self.under_row(ix, said, cx),
            Some(Side::Label(label)) => {
                let ink = ink(cx);
                div()
                    .w_full()
                    .px(px(18.))
                    .pt(ink.gap(if ix == 0 { 10. } else { 18. }))
                    .pb(ink.gap(6.))
                    .truncate()
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(label.clone())
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    pub fn chats_head(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let me = cx.weak_entity();
        let group = self.prefs.group();
        let archived = self.sidebar_view.show_archived;
        let snoozed = self.sidebar_view.show_snoozed;
        let snooze_on = self.prefs.shows("snooze");
        h_flex()
            .flex_none()
            .h(ink.row(36.))
            .pl(px(18.))
            .pr(px(10.))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .map(|s| match (archived, self.roams()) {
                        _ if snoozed => s.child("Snoozed"),
                        (true, _) => s.child("Archived"),
                        (false, true) => s.ml(px(-6.)).child(self.place_menu(&ink, cx)),
                        (false, false) => s.child("Chats"),
                    }),
            )
            .when(archived || snoozed, |s| {
                let act = if snoozed { Act::Snoozed } else { Act::Archived };
                s.child(self.icon_button("chats-back", GIcon::Close, "Back to chats", act, cx))
            })
            .child(
                Button::new("chats-more")
                    .ghost()
                    .size(px(22.))
                    .p_0()
                    .child(Self::dots(&ink))
                    .tooltip("View options")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let by = |name: &'static str, to: &'static str| {
                            let act = Act::Set(vec!["sidebar", "group"], Some(to.into()));
                            choice(&me, name, act).checked(group == to)
                        };
                        menu.item(by("By status", "status"))
                            .item(by("By date", "date"))
                            .item(by("By folder", "project"))
                            .item(by("One list", "none"))
                            .separator()
                            .item(choice(&me, "Show archived", Act::Archived).checked(archived))
                            .when(snooze_on, |menu| {
                                menu.item(
                                    choice(&me, "Show snoozed", Act::Snoozed).checked(snoozed),
                                )
                            })
                    }),
            )
    }

    pub fn dots(ink: &Ink) -> Icon {
        Icon::new(GIcon::More).size(px(14.)).text_color(ink.mute)
    }

    pub fn working(&self, session: &str) -> bool {
        let conv = self.of_session(session);
        !conv.is_some_and(|c| c.ask.is_some())
            && (conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true))
    }

    fn cut(&self, session: &app::Session) -> bool {
        let conv = self.of_session(&session.id);
        session.cut && !self.working(&session.id) && conv.is_none_or(|c| c.ask.is_none())
    }

    pub fn mark(&self, session: &str, ink: &Ink) -> Option<AnyElement> {
        let conv = self.of_session(session);
        let dot = |color| {
            div()
                .flex_none()
                .child(Icon::new(GIcon::Hexagon).size(px(10.)).text_color(color))
        };
        if conv.is_some_and(|c| c.ask.is_some()) {
            Some(dot(ink.warn).into_any_element())
        } else if conv.is_some_and(|c| c.running) || self.open_elsewhere(session) == Some(true) {
            Some(spinner(ink.mute).into_any_element())
        } else if self.unread.contains(session) {
            let listed = self.sessions.iter().find(|s| s.id == session);
            let last = conv.and_then(|c| c.turns.last());
            let broke = listed.is_some_and(|s| s.cut) || last.is_some_and(|t| t.broke());
            Some(dot(if broke { ink.del } else { ink.add }).into_any_element())
        } else if self.open_elsewhere(session).is_some() {
            Some(dot(ink.mute).into_any_element())
        } else {
            None
        }
    }

    pub fn tab_menu(
        &self,
        key: usize,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + 'static + use<> {
        let me = cx.weak_entity();
        let has_others = self.tabs.len() > 1;
        let has_closed = !self.closed.is_empty();
        move |menu| {
            menu.item(choice(&me, "Close tab", Act::CloseTab(key)).icon(GIcon::Close))
                .when(has_others, |menu| {
                    menu.item(choice(&me, "Close other tabs", Act::CloseOtherTabs(key)))
                })
                .when(has_closed, |menu| {
                    menu.item(choice(&me, "Reopen closed tab", Act::Run("reopen")))
                })
        }
    }

    pub fn session_menu(
        &self,
        id: &str,
        in_tab: bool,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static + use<>
    {
        let me = cx.weak_entity();
        let id = id.to_string();
        let pinned = self.sidebar_view.pinned.contains(&id);
        let archived = self.archived.contains(&id);
        let asleep = self.snoozed.contains_key(&id);
        let snooze_on = self.prefs.shows("snooze");
        let here = |s: &&app::Session| s.id == id;
        let session = self.sessions.iter().find(here);
        let cut = session.is_some_and(|s| self.cut(s));
        let tree = session.and_then(|s| worktree::of(&s.cwd));
        let tree = tree.is_some_and(|w| w.root.is_dir());
        let shows = |key: &usize| {
            let conv = self.known(*key);
            conv.and_then(|c| c.session.as_ref()) == Some(&id)
        };
        let tab = self.tabs.iter().copied().find(shows);
        let tab = tab.map(|key| self.tab_menu(key, cx));
        let rename = if in_tab { Act::RenameTab } else { Act::Rename };
        move |menu, window, cx| {
            let item = |name, icon: GIcon, act: fn(String) -> Act| {
                choice(&me, name, act(id.clone())).icon(icon)
            };
            let menu = match &tab {
                Some(tab) => tab(menu),
                None => menu.item(item("Open in new tab", GIcon::Plus, Act::Tabbed)),
            };
            menu.item(item("Open beside", GIcon::Columns, Act::Beside))
                .separator()
                .item(item(
                    if pinned { "Unpin" } else { "Pin" },
                    GIcon::Pin,
                    Act::Pin,
                ))
                .item(item("Rename", GIcon::Compose, rename))
                .when(cut, |menu| {
                    menu.item(item("Mark as finished", GIcon::Check, Act::Finish))
                })
                .when(!archived && snooze_on, |menu| {
                    snooze::items(menu, &me, &id, asleep, window, cx)
                })
                .item(item(
                    if archived { "Unarchive" } else { "Archive" },
                    GIcon::Archive,
                    Act::Archive,
                ))
                .separator()
                .map(|menu| aside::items(menu, &me, &id))
                .when(tree, |menu| {
                    menu.separator().item(item(
                        "Remove worktree",
                        GIcon::Branch,
                        Act::RemoveWorktree,
                    ))
                })
        }
    }

    pub fn session_row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let (ink, ring) = (ink(cx), cx.theme().ring);
        let session = &self.sessions[i];
        let id = &session.id;
        let (open, held) = (id.clone(), id.clone());
        let shown = |side: usize| self.conv_at(side).session.as_ref() == Some(id);
        let front = self.settings.is_none() && !self.home;
        let active = front && shown(0);
        let second = front && self.grid.slots().any(shown);
        let menu_open = self.sidebar_view.menu.as_ref() == Some(id);
        let row = format!("row-{id}");
        let left = row.clone();
        let pressed = self.sidebar_view.menu.as_ref() == Some(&row);
        let rest = if active {
            ink.pick
        } else if second || menu_open {
            ink.hover
        } else {
            ink.side
        };
        let over = if active { ink.pick } else { ink.hover };
        let naming = self
            .sidebar_view
            .renaming
            .as_ref()
            .filter(|(of, _, _)| of == id && !self.sidebar_view.renaming_tab);
        let title = match naming {
            Some((_, input, _)) => div()
                .flex_1()
                .min_w_0()
                .px(px(4.))
                .bg(ink.page)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(input).appearance(false).small().p_0()),
            None => {
                let title = match self.working(id) {
                    true => div()
                        .text_color(ink.mute)
                        .child(session.title.clone())
                        .into_any_element(),
                    false => session.title.clone().into_any_element(),
                };
                faded(title, rest, over, "session")
            }
        };
        let menu = self.session_menu(id, false, cx);
        let me = cx.weak_entity();
        let (about, act) = match self.archived.contains(id) {
            true => ("Unarchive", Act::Archive(id.clone())),
            false => ("Archive", Act::Archive(id.clone())),
        };
        let archive = Button::new(SharedString::from(format!("archive-{id}")))
            .ghost()
            .size(px(22.))
            .p_0()
            .child(Icon::new(GIcon::Archive).size(px(14.)).text_color(ink.mute))
            .tooltip(about)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.act(act.clone(), window, cx)
            }));
        let dots = div()
            .absolute()
            .right(px(-8.))
            .top_0()
            .h_full()
            .flex()
            .items_center()
            .pl(px(6.))
            .bg(over)
            .when(!menu_open, |s| {
                s.invisible().group_hover("session", |s| s.visible())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.chat_buttons(id, cx))
            .child(archive)
            .child(
                Button::new(SharedString::from(format!("more-{id}")))
                    .ghost()
                    .size(px(22.))
                    .p_0()
                    .child(Self::dots(&ink))
                    .tooltip("More")
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .dropdown_menu_with_anchor(Anchor::TopRight, menu.clone())
                    .on_open_change(move |open, _, cx| {
                        let to = open.then(|| held.clone());
                        let _ = me.update(cx, |this, cx| {
                            this.sidebar_view.menu = to;
                            cx.notify();
                        });
                    }),
            );
        let conv = self.of_session(id);
        let running_here = conv.is_some_and(|c| c.running);
        let running_far = self.open_elsewhere(id) == Some(true);
        let live_act = if conv.is_some_and(|c| c.ask.is_some()) {
            None
        } else if running_here {
            conv.and_then(|c| c.turns.last())
                .map(|t| t.headline())
                .filter(|s| !s.is_empty())
        } else if running_far {
            self.previews
                .get(id)
                .and_then(|(_, p)| p.activity.clone())
                .or_else(|| Some("Working".into()))
        } else {
            None
        };
        let whole = self.prefs.flag(&["sidebar", "details"], false);
        let asked = conv.and_then(|c| c.ask.as_ref()).map(|ask| {
            let asked = ask
                .questions
                .get(ask.at)
                .map(|q| first_line(&text_of(q, "question")));
            asked
                .filter(|said| !said.is_empty())
                .unwrap_or_else(|| "Waiting for you".into())
        });
        let when = if conv.is_some_and(|c| c.ask.is_some()) {
            Some("Waiting for you".to_string())
        } else if running_here || running_far {
            None
        } else {
            Some(ago(session.at))
        };
        let cut = self.cut(session) && !self.under_unfinished(session);
        let busy = conv
            .is_none_or(|c| c.ask.is_none())
            .then(|| self.busy_subagents(id))
            .flatten()
            .filter(|_| self.chat_rows(id).is_empty());
        let live = busy.is_some() || live_act.is_some();
        let mark = self.mark(id, &ink);
        let aside = (!whole && naming.is_none() && mark.is_none()).then(|| {
            div()
                .flex_none()
                .text_size(ink.size(12.))
                .map(|s| match cut {
                    true => s.text_color(ink.warn).child("Unfinished"),
                    false => s.text_color(ink.mute).child(ago(session.at)),
                })
        });
        let shining = |said: String| {
            let line = div().min_w_0().truncate().child(swept(said, &ink));
            line.into_any_element()
        };
        let mut when = match (busy, live_act.clone()) {
            (Some(said), _) => Some(shining(said)),
            (None, Some(said)) => Some(shining(said)),
            (None, None) => when.map(|when| {
                h_flex()
                    .gap(px(6.))
                    .when(cut, |s| {
                        s.child(div().text_color(ink.warn).child("Unfinished"))
                    })
                    .child(when)
                    .into_any_element()
            }),
        };
        let brief = match (asked, live) {
            _ if whole => None,
            (Some(said), _) => Some(div().min_w_0().truncate().child(said).into_any_element()),
            (None, true) => when.take(),
            (None, false) => None,
        };
        let (model, from) = conv
            .filter(|c| !c.model.is_empty())
            .map_or((&*session.model, ""), |c| (&*c.model, &*c.provider));
        let folder = (model.is_empty() || session.cwd != home()).then(|| {
            let folder = folder_name(&session.cwd);
            match worktree::label(&session.cwd) {
                Some(branch) => format!("{folder}, {branch}"),
                None => folder,
            }
        });
        let place = match model.is_empty() {
            true if live => div(),
            true => div().min_w_0().truncate().children(folder),
            false if live => {
                let name = self.model_called(model, from);
                let logo = brands::logo(brands::serving(model, &name, from), 12., &ink);
                div().flex_none().opacity(0.7).child(logo)
            }
            false => {
                let name = self.model_called(model, from);
                let logo = brands::logo(brands::serving(model, &name, from), 12., &ink);
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(div().flex_none().opacity(0.7).child(logo))
                    .child(div().min_w_0().truncate().child(name))
                    .children(folder.map(|folder| {
                        whole_only(ink.size(18.))
                            .flex_1()
                            .child(div().flex_none().pl(px(5.)).child(folder))
                    }))
            }
        };
        let card = v_flex()
            .id(SharedString::from(format!("s-{id}")))
            .group("session")
            .when(naming.is_none(), |s| {
                s.on_drag(
                    Carried {
                        key: None,
                        session: Some(id.clone()),
                        title: session.title.clone(),
                    },
                    lift(cx.weak_entity()),
                )
                .tab_index(0)
                .focus_visible(|s| s.border_color(ring))
            })
            .w_full()
            .border_1()
            .border_color(transparent_black())
            .px(px(9.))
            .py(ink.gap(6.) - px(1.))
            .gap(ink.gap(1.))
            .rounded(ink.round)
            .cursor_pointer()
            .bg(rest)
            .when(!active, |s| s.hover(|s| s.bg(ink.hover)))
            .when(naming.is_none() && !menu_open && !pressed, |s| {
                let tip_id = id.clone();
                let tip_entity = cx.entity();
                let tip_title = session.title.clone();
                let tip_act = live_act.clone();
                let tip_sub = conv
                    .and_then(|c| c.turns.last())
                    .map(|t| {
                        let ans = t.answer();
                        if !ans.is_empty() {
                            first_line(&ans)
                        } else {
                            t.items
                                .iter()
                                .find_map(|item| match &item.kind {
                                    Kind::User { text, .. } => Some(first_line(text)),
                                    _ => None,
                                })
                                .unwrap_or_default()
                        }
                    })
                    .filter(|s| !s.is_empty());
                let tip_folder = folder_name(&session.cwd);
                let tip_model = if model.is_empty() {
                    String::new()
                } else {
                    self.model_called(model, from)
                };
                let edge = self
                    .prefs
                    .sidebar_left()
                    .then_some(self.sidebar_view.sidebar_width);
                s.tooltip(move |window, cx| {
                    let beside = edge.map_or(px(12.), |edge| {
                        px(edge) - window.mouse_position().x + px(4.)
                    });
                    let title = tip_title.clone();
                    let preview = tip_entity
                        .read(cx)
                        .previews
                        .get(&tip_id)
                        .map(|(_, p)| p.clone());
                    let act = tip_act.clone();
                    let sub = tip_sub.clone().or_else(|| {
                        preview
                            .as_ref()
                            .and_then(|p| p.replied.clone().or_else(|| p.asked.clone()))
                    });
                    let sub = sub.map(|said| cells(first_line(&said).trim_matches('|')).concat());
                    let meta = match tip_model.is_empty() {
                        true => tip_folder.clone(),
                        false => format!("{tip_model} · {tip_folder}"),
                    };
                    Tooltip::element(move |_, cx| {
                        let ink = crate::look::theme::ink(cx);
                        v_flex()
                            .max_w(px(340.))
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(title.clone()))
                            .when(!meta.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(ink.size(11.5))
                                        .text_color(ink.mute)
                                        .child(meta.clone()),
                                )
                            })
                            .when_some(act.clone(), |s, act| {
                                s.child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.add)
                                        .child(act),
                                )
                            })
                            .when_some(sub.clone(), |s, sub| {
                                s.child(
                                    div()
                                        .text_size(ink.size(12.))
                                        .text_color(ink.mute)
                                        .child(sub),
                                )
                            })
                    })
                    .px(px(14.))
                    .py(px(10.))
                    .ml(beside)
                    .build(window, cx)
                })
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.sidebar_view.menu = Some(row.clone());
                    cx.notify();
                }),
            )
            .on_hover({
                let hover_id = id.clone();
                cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.ensure_preview(hover_id.clone(), cx);
                    } else if this.sidebar_view.menu.as_ref() == Some(&left) {
                        this.sidebar_view.menu = None;
                        cx.notify();
                    }
                })
            })
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let mods = ev.modifiers();
                let act = if mods.alt {
                    Act::Below(open.clone())
                } else if mods.shift || mods.platform || mods.control {
                    Act::Beside(open.clone())
                } else {
                    Act::Open(open.clone())
                };
                this.act(act, window, cx)
            }))
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .h(ink.size(22.))
                    .gap(px(6.))
                    .child(title)
                    .children(aside)
                    .children(mark.map(|mark| {
                        h_flex()
                            .flex_none()
                            .justify_center()
                            .w(px(22.))
                            .mr(px(-8.))
                            .child(mark)
                    }))
                    .when(naming.is_none(), |s| s.child(dots)),
            )
            .children(brief.map(|said| {
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(said)
            }))
            .when(whole, |s| {
                s.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(place)
                        .children(when.map(|when| {
                            div()
                                .map(|s| match live {
                                    true => s.flex_1().min_w_0().overflow_hidden(),
                                    false => s.flex_none(),
                                })
                                .child(when)
                        })),
                )
            })
            .context_menu(menu);
        div().w_full().px(px(8.)).pb(ink.gap(1.)).child(card)
    }
}

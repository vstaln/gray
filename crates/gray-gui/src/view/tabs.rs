use super::*;

impl Gray {
    pub fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: GIcon,
        about: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .size(px(28.))
            .p_0()
            .child(Icon::new(icon).size(px(17.)))
            .tooltip(about)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    pub fn topbar(&self, title: Option<Div>, hidden: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .h(ink.row(52.))
            .flex_none()
            .pl(px(if hidden { 10. } else { 20. }))
            .pr(px(12.))
            .gap(px(4.))
            .when(hidden, |s| {
                s.child(self.icon_button(
                    "sidebar",
                    GIcon::PanelLeft,
                    "Show sidebar",
                    Act::Sidebar,
                    cx,
                ))
                .child(self.icon_button(
                    "search-top",
                    GIcon::Search,
                    "Search",
                    Act::Page(SEARCH.into()),
                    cx,
                ))
                .child(self.icon_button(
                    "new-top",
                    GIcon::Plus,
                    "New chat",
                    Act::New,
                    cx,
                ))
            })
            .child(
                title
                    .unwrap_or_else(div)
                    .flex_1()
                    .min_w_0()
                    .when(hidden, |s| s.pl(px(8.))),
            )
    }

    pub fn uncovered(&self) -> bool {
        if self.home {
            return self.settings.is_none() && self.boxed;
        }
        self.settings.is_none()
            && self.pane_view.pane.is_none()
            && !self.paired()
            && !self.conv_at(0).loading
            && self.talks[0].rows.is_empty()
    }

    pub fn strip(&self, hidden: bool, over_art: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let shade = self.dimming().unwrap_or(1.);
        let front = self.settings.is_none() && !self.home;
        let counted = self.files_view.stats != (0, 0) && self.prefs.shows("changed_lines");
        let blank = ink.side.opacity(if over_art { 0. } else { shade });
        let mut tabs = h_flex()
            .id("tabs")
            .flex_shrink_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .bg(blank);
        let ring = cx.theme().ring;
        let ahead = self.front();
        for key in self.tabs_shown() {
            let conv = self.known(key);
            let active = ahead == key;
            let shown = self.leaf().is_none() && self.side_of(key).is_some();
            let rest = match (active, shown) {
                (true, _) => ink.page,
                (false, true) => ink.hover,
                _ => ink.side,
            };
            let over = if active { ink.page } else { ink.hover };
            let session_id = conv.and_then(|c| c.session.clone());
            let mark = session_id.as_ref().and_then(|id| self.mark(id, &ink));
            let asks = conv.is_some_and(|c| c.ask.is_some());
            let page = self.leaf_of(key).and_then(|l| l.shown());
            let (title, icon) = match (conv, page) {
                (Some(conv), _) => (self.title_of(conv), None),
                (None, Some((title, icon))) => (title, Some(icon)),
                (None, None) => continue,
            };
            let room = title.chars().count() as f32 * 8.5
                + if mark.is_some() || icon.is_some() {
                    64.
                } else {
                    48.
                };
            let held = format!("tab-{key}");
            let naming = self.sidebar_view.renaming.as_ref();
            let naming = naming.filter(|(of, _, _)| {
                self.sidebar_view.renaming_tab && Some(of) == session_id.as_ref()
            });
            let tab = h_flex()
                .id(("tab", key))
                .group("tab")
                .h_full()
                .w(ink.size(room.clamp(96., 360.)))
                .relative()
                .flex_shrink_1()
                .min_w(px(110.))
                .pl(px(14.))
                .pr(px(6.))
                .gap(px(6.))
                .cursor_pointer()
                .tab_index(0)
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|s| s.border_color(ring))
                .bg(rest)
                .text_color(if active { ink.text } else { ink.mute })
                .hover(|s| s.bg(over).text_color(ink.text))
                .on_drag(
                    Carried {
                        key: Some(key),
                        session: None,
                        title: title.clone(),
                    },
                    lift(cx.weak_entity()),
                )
                .drag_over::<Carried>({
                    let mark = ink.pick;
                    move |s, _, _, _| s.bg(mark)
                })
                .on_drop(cx.listener(move |this, carried: &Carried, window, cx| {
                    this.slot_tab(carried, key, window, cx)
                }))
                .children(icon.map(|icon| Icon::new(icon).flex_none().size(px(14.))))
                .child(match naming {
                    Some((_, input, _)) => div()
                        .flex_1()
                        .min_w_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(Input::new(input).appearance(false).small().p_0()),
                    None => faded(title.clone().into_any_element(), rest, over, "tab"),
                })
                .when(self.sidebar_view.menu.as_ref() != Some(&held), |s| {
                    s.tooltip(whole(match asks {
                        true => format!("{title} · Waiting for you"),
                        false => title,
                    }))
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        this.sidebar_view.menu = Some(held.clone());
                        cx.notify();
                    }),
                )
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !over && this.sidebar_view.menu.take().is_some() {
                        cx.notify();
                    }
                }))
                .children(mark)
                .child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .pr(px(6.))
                        .bg(over)
                        .invisible()
                        .group_hover("tab", |s| s.visible())
                        .child(
                            Button::new(("close-tab", key))
                                .ghost()
                                .size(px(22.))
                                .p_0()
                                .child(Icon::new(GIcon::Close).size(px(13.)))
                                .tooltip("Close tab")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.act(Act::CloseTab(key), window, cx)
                                })),
                        ),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(Act::Show(key), window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.act(Act::CloseTab(key), window, cx)
                    }),
                );
            let chat = session_id
                .as_deref()
                .map(|id| self.session_menu(id, true, cx));
            let page = self.tab_menu(key, cx);
            tabs = tabs.child(tab.context_menu(move |menu, window, cx| match &chat {
                Some(chat) => chat(menu, window, cx),
                None => page(menu),
            }));
        }
        let seat = if over_art {
            ink.page.opacity(0.6)
        } else {
            blank
        };
        let square = |button: Button| button.flex_none().h_full().w(ink.row(40.)).bg(seat);
        h_flex()
            .relative()
            .flex_none()
            .h(ink.row(40.))
            .when(hidden, |s| {
                s.child(square(self.icon_button(
                    "sidebar",
                    GIcon::PanelLeft,
                    "Show sidebar",
                    Act::Sidebar,
                    cx,
                )))
                .child(square(self.icon_button(
                    "search-top",
                    GIcon::Search,
                    "Search",
                    Act::Page(SEARCH.into()),
                    cx,
                )))
            })
            .child(tabs)
            .when(self.prefs.shows("new_tab"), |s| {
                s.child(square(self.icon_button(
                    "new-tab",
                    GIcon::Plus,
                    "New chat",
                    Act::New,
                    cx,
                )))
            })
            .child(div().flex_1().h_full().bg(blank))
            .when(front && self.prefs.shows("zen"), |s| {
                s.child(square(self.icon_button(
                    "zen",
                    GIcon::Zen,
                    "Zen mode",
                    Act::Zen,
                    cx,
                )))
            })
            .when(front && (counted || self.prefs.shows("panel")), |s| {
                let (added, removed) = self.files_view.stats;
                let open = self.pane_view.pane.is_some();
                let show = self.first_tab();
                s.child(
                    Button::new("panel")
                        .ghost()
                        .flex_none()
                        .h_full()
                        .px(px(10.))
                        .bg(if open { ink.pick } else { seat })
                        .tooltip({
                            let act = if open { "Hide" } else { "Show" };
                            match self.counted_in().filter(|_| counted) {
                                Some(what) => format!("{what}. {act} side panel"),
                                None => format!("{act} side panel"),
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let act = if open { Act::Unpane } else { show.clone() };
                            this.act(act, window, cx)
                        }))
                        .child(
                            h_flex()
                                .gap(px(5.))
                                .text_size(ink.size(12.))
                                .when(counted, |s| {
                                    s.child(div().text_color(ink.add).child(format!("+{added}")))
                                        .child(
                                            div().text_color(ink.del).child(format!("−{removed}")),
                                        )
                                })
                                .when(self.prefs.shows("panel"), |s| {
                                    s.child(
                                        div().when(counted, |s| s.pl(px(3.))).child(
                                            Icon::new(GIcon::PanelRight)
                                                .size(px(17.))
                                                .text_color(ink.text),
                                        ),
                                    )
                                }),
                        ),
                )
            })
    }
}

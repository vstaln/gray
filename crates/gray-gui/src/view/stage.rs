use super::*;

impl Gray {
    pub fn dock(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let approval = conv.ask.as_ref().is_some_and(|ask| ask.approval());
        let asking = self.question(conv.key, cx).map(|question| {
            let card = v_flex()
                .border(ink.edge)
                .border_color(ink.line)
                .rounded(ink.round)
                .bg(ink.code)
                .children(self.tray(side, &ink, cx))
                .child(div().p(px(16.)).child(question))
                .when(conv.running && !approval, |s| {
                    s.child(
                        h_flex().justify_end().px(px(10.)).pb(px(10.)).child(
                            Button::new(("ask-stop", side))
                                .ghost()
                                .small()
                                .label("Stop")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.at = side;
                                    this.act(Act::Stop, window, cx)
                                })),
                        ),
                    )
                });
            motion::risen(("ask-in", side), card, ink.moves).into_any_element()
        });
        let blank = conv.blank();
        let line = |color, said: String| {
            div()
                .px(px(14.))
                .when(blank, |s| s.py(px(8.)).bg(ink.page.opacity(0.85)))
                .text_color(color)
                .child(said)
        };
        let mut asking = asking;
        let asked = asking.is_some();
        let mut dock = v_flex()
            .w_full()
            .max_w(px(self.prefs.width().1))
            .gap(ink.gap(6.))
            .when_some(conv.trouble.clone(), |s, trouble| {
                s.child(line(ink.del, trouble).children(self.way_back(side, cx)))
            })
            .when_some(conv.away.clone(), |s, away| {
                s.child(line(ink.warn, away).children(self.way_back(side, cx)))
            });
        let mut under = false;
        let plain = self.plain(side);
        let mut order = self.prefs.order("around", &AROUND);
        order.retain(|id| !plain || id == "message_box");
        let mut shared: Vec<_> = order
            .iter()
            .filter(|id| self.prefs.shows(id))
            .filter_map(|id| match id.as_str() {
                "worktree" => self.worktree_line(side),
                "jobs" => self.jobs_line(side, &ink, cx),
                _ => None,
            })
            .collect();
        let steady = !self.talks[side].rows.is_empty();
        let mut choices = self.answers_row(side, &ink, cx);
        for id in order {
            let shown = self.prefs.shows(&id);
            if id == "message_box" {
                dock = dock.children(choices.take());
                if self.suggest_first(side) {
                    dock = dock.child(self.suggestions(side, &ink, cx));
                }
            }
            let piece = match id.as_str() {
                "widget" if side == 0 && !blank && self.pane_view.pane != Some("widget") => {
                    self.widget.as_ref().map(|text| {
                        printed(text, &ink)
                            .id("widget")
                            .px(px(14.))
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .into_any_element()
                    })
                }
                "message_box" => Some(asking.take().unwrap_or_else(|| self.composer(side, cx))),
                "status" => {
                    let status = self.status_line(side, &ink).filter(|_| shown && !asked);
                    let shared = std::mem::take(&mut shared);
                    (steady || status.is_some() || !shared.is_empty()).then(|| {
                        h_flex()
                            .min_h(ink.row(26.))
                            .min_w_0()
                            .when(under, |s| s.mt(px(2.) - ink.gap(6.)))
                            .when(!shared.is_empty(), |s| {
                                s.child(
                                    h_flex()
                                        .px(px(14.))
                                        .gap(px(18.))
                                        .min_w_0()
                                        .text_size(ink.size(13.))
                                        .text_color(ink.mute)
                                        .children(shared),
                                )
                            })
                            .children(status.map(|status| div().flex_1().min_w_0().child(status)))
                            .into_any_element()
                    })
                }
                _ => None,
            };
            if piece.is_some() {
                under = id == "message_box";
            }
            dock = dock.children(piece);
        }
        dock
    }

    pub fn logo_width(&self) -> f32 {
        if self.tall < 600. { 112. } else { 160. }
    }

    pub fn scroll_end(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        talk.place = None;
        talk.seen = talk.rows.len();
        talk.list.set_follow_mode(FollowMode::Tail);
        talk.list.scroll_to_end();
        cx.notify();
    }

    pub fn first_gap(&self, ink: &Ink) -> Pixels {
        let barred = self.prefs.shows("prompt_bar");
        ink.gap(if barred { 10. } else { 20. })
    }

    pub fn conversation(&mut self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        if conv.loading {
            let mark = match self.prefs.flag(&["loading_logo"], true) {
                true => {
                    let logo = crate::art::intro::logo_color(&ink, cx);
                    crate::art::intro::loading_mark(self.logo_width(), logo)
                }
                false => spinner(ink.mute).into_any_element(),
            };
            let held = v_flex()
                .w_full()
                .max_w(px(self.prefs.width().1))
                .invisible()
                .when(self.prefs.shows("folder") && !self.plain(side), |s| {
                    s.child(self.whereabouts(side, cx))
                })
                .child(self.dock(side, cx));
            return v_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .items_center()
                .px(px(20.))
                .pb(px(20.))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mark),
                )
                .child(held)
                .into_any_element();
        }
        let talk = &self.talks[side];
        if talk.rows.is_empty() {
            if self.sign_in.starting && side == 0 {
                return self.start_page(side, cx);
            }
            return self.welcome(side, cx).into_any_element();
        }
        let list_state = talk.list.clone();
        list_state.set_glide(ink.moves && self.conv_at(side).running);
        self.close_gap(side);
        let talk = &self.talks[side];
        let area = talk.list.viewport_bounds();
        let end = talk.list.bounds_for_item(talk.rows.len() - 1);
        let below = match (talk.list.is_scrolled_to_end(), end) {
            _ if area.is_empty() => false,
            (Some(ended), _) => !ended,
            (None, Some(last)) => last.bottom() - talk.slack > area.bottom() + px(1.),
            (None, None) => talk.below,
        };
        let following = talk.list.is_following_tail();
        self.talks[side].below = below || following;
        let talk = &self.talks[side];
        let away = below && !following;
        let unseen = if away {
            talk.rows.len().saturating_sub(talk.seen)
        } else {
            0
        };
        let running = self.conv_at(side).running;
        let depart = self.departing(self.conv_at(side).key);
        let logo = depart
            .filter(|_| self.prefs.shows("logo") && !self.paired() && self.tall >= 480.)
            .map(|depart| {
                let width = self.logo_width();
                let color = crate::art::intro::logo_color(&ink, cx);
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(self.float.blank.get().size.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::art::intro::leaving_mark(width, color, depart.logo()))
            });
        let dock = match depart {
            Some(depart) => self.settling_dock(depart, side, cx),
            None => self.dock(side, cx),
        };
        let prompts = (!self.plain(side))
            .then(|| self.prompt_row(side, away, &ink, cx))
            .flatten();
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .when(prompts.is_some(), |s| s.pt(ink.row(30.)))
            .children(logo)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(
                            list_state.clone(),
                            cx.processor(move |this, ix: usize, window, cx| {
                                this.row(side, ix, window, cx)
                            }),
                        )
                        .size_full()
                        .when(self.finds(side), |s| s.pt(px(52.))),
                    )
                    .when(away, |s| s.child(self.fade_out(cx)))
                    .vertical_scrollbar(&list_state)
                    .children(self.find_bar(side, cx))
                    .when(away, |s| {
                        let turn = self.conv_at(side).turns.last();
                        let doing = turn.map_or("Working".into(), |t| t.doing().0);
                        let label = match (running, unseen) {
                            (true, 0) => doing,
                            (true, n) => format!("{doing} · {n} new"),
                            (false, 0) => "Latest".to_string(),
                            (false, n) => format!("{n} new"),
                        };
                        s.child(
                            h_flex()
                                .absolute()
                                .bottom(px(10.))
                                .left_0()
                                .right_0()
                                .justify_center()
                                .child(
                                    Button::new(("latest", side))
                                        .ghost()
                                        .small()
                                        .rounded(ink.round)
                                        .px(px(12.))
                                        .border(ink.edge)
                                        .border_color(if unseen > 0 { ink.add } else { ink.line })
                                        .bg(ink.frame)
                                        .shadow_sm()
                                        .child(
                                            h_flex()
                                                .gap(px(6.))
                                                .text_size(ink.size(12.5))
                                                .text_color(if unseen > 0 {
                                                    ink.text
                                                } else {
                                                    ink.mute
                                                })
                                                .when(running, |s| s.child(spinner(ink.mute)))
                                                .child(
                                                    Icon::new(GIcon::ArrowDown)
                                                        .size(px(13.))
                                                        .text_color(if unseen > 0 {
                                                            ink.add
                                                        } else {
                                                            ink.mute
                                                        }),
                                                )
                                                .child(label),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.scroll_end(side, cx)
                                        })),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_center()
                    .px(px(20.))
                    .pb(px(if self.plain(side) { 16. } else { 2. }))
                    .child(dock),
            )
            .children(prompts)
            .into_any_element()
    }

    pub fn whereabouts(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let far = remote::far(&conv.cwd);
        let branch = self.branch.clone().filter(|_| side == 0);
        let branch = branch.filter(|_| worktree::of(&conv.cwd).is_none());
        h_flex()
            .relative()
            .pb(px(8.))
            .gap(px(4.))
            .children(self.runs_on(side, &ink, cx))
            .child(crate::code::editor::menu(
                h_flex()
                    .id("folder")
                    .h(ink.row(30.))
                    .px(px(10.))
                    .gap(px(7.))
                    .bg(ink.page.opacity(0.6))
                    .rounded(ink.round)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .child(Icon::new(GIcon::Folder).size(px(15.)))
                    .child(self.folder_label(&conv.cwd))
                    .child(Icon::new(GIcon::ChevronDown).size(px(12.)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.open_picker(Kinds::Folders, window, cx);
                        this.near = true;
                    })),
                conv.cwd.clone(),
                cx,
            ))
            .children(self.place_picker(side, &ink, cx))
            .when_some(branch, |s, branch| {
                s.child(
                    h_flex()
                        .id("branch")
                        .h(ink.row(30.))
                        .px(px(10.))
                        .gap(px(7.))
                        .min_w_0()
                        .when(!far, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.bg(ink.hover))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.at = 0;
                                    this.open_picker(Kinds::Branches, window, cx);
                                    this.near = true;
                                }))
                        })
                        .bg(ink.page.opacity(0.6))
                        .rounded(ink.round)
                        .child(Icon::new(GIcon::Branch).size(px(15.)))
                        .child(div().min_w_0().truncate().child(branch))
                        .when(!far, |s| {
                            s.child(Icon::new(GIcon::ChevronDown).size(px(12.)))
                        }),
                )
            })
            .children(self.worktree_choice(side, cx))
    }

    pub fn welcome(&self, side: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let plain = self.plain(side);
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .items_center()
            .justify_end()
            .px(px(20.))
            .pb(px(20.))
            .when(
                side == 0 && !plain && !self.uncovered() && !self.paired(),
                |s| s.children(self.backdrop(side + 1, true, cx)),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child({
                        let blank = self.float.blank.clone();
                        canvas(move |area, _, _| blank.set(area), |_, _, _, _| {})
                            .absolute()
                            .size_full()
                    })
                    .when(
                        self.prefs.shows("logo") && !plain && !self.paired() && self.tall >= 480.,
                        |s| {
                            let width = self.logo_width();
                            let chat = self.intro.play_intro.then(|| self.conv_at(side).key);
                            let logo = crate::art::intro::logo_color(&ink, cx);
                            s.child(crate::art::intro::welcome_mark(width, logo, chat))
                        },
                    ),
            )
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .max_w(px(self.prefs.width().1))
                    .when(self.prefs.shows("folder") && !plain, |s| {
                        s.child(self.whereabouts(side, cx))
                    })
                    .child(self.dock(side, cx))
                    .when(!plain, |s| s.children(self.page_welcome(side, cx))),
            )
    }

    pub fn switching(&self, side: usize, ink: &Ink) -> Option<f32> {
        if self.intro_active() || self.departing(self.talks[side].key).is_some() {
            return None;
        }
        motion::eased(self.switched[side], motion::QUICK, ink.moves)
    }

    pub fn side_of_stage(&mut self, side: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let chat = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when_some(self.switching(side, &ink), |s, along| {
                s.top(px(4. * (1. - along))).opacity(along)
            })
            .child(self.conversation(side, cx));
        div()
            .id(("side", side))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                if this.at != side {
                    this.at = side;
                    cx.notify();
                }
            }))
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<TermEdge>, _, cx| {
                    if this.at != side {
                        return;
                    }
                    let height = f32::from(drag.bounds.bottom() - drag.event.position.y) / scale();
                    let most = f32::from(drag.bounds.size.height) / scale() * 0.7;
                    this.pane_view.drawer_height = height.clamp(80., most.max(80.));
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &TermEdge, _, cx| this.save_window(cx)))
            .child(chat)
            .when(!self.zen, |s| {
                s.children(self.terminal_of(self.conv_at(side), cx))
            })
    }

    pub fn chooser(&self, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let title = div()
            .font_weight(FontWeight::MEDIUM)
            .child("Open in this pane");
        v_flex()
            .size_full()
            .child(
                self.topbar(Some(title), hidden, cx).child(
                    self.icon_button("close-pane", GIcon::Close, "Close", Act::Unpane, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                ),
            )
            .child(
                h_flex()
                    .mx(px(8.))
                    .h(ink.row(40.))
                    .pl(px(10.))
                    .gap(px(4.))
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .child(Icon::new(GIcon::Search).size(px(16.)).text_color(ink.mute))
                    .child(
                        div().flex_1().child(
                            Input::new(&self.search)
                                .appearance(false)
                                .text_size(ink.size(14.)),
                        ),
                    ),
            )
            .children(self.choices_list(cx))
            .into_any_element()
    }

    pub fn chat_title(&self, side: usize, ink: &Ink) -> Div {
        let conv = self.conv_at(side);
        let ended = self.subagent(conv).and_then(Subagent::ended);
        h_flex()
            .min_w_0()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .when(ended.is_some(), |s| s.flex_none().max_w(relative(0.6)))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .when(self.at != side, |s| s.text_color(ink.mute))
                    .child(self.title_of(conv)),
            )
            .children(ended.map(|said| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(said)
            }))
    }

    pub fn dock_hidden(&self) -> bool {
        self.settings.is_some()
            || self.home
            || (self.sign_in.starting
                && self.at == 0
                && self.talks.first().is_some_and(|talk| talk.rows.is_empty()))
    }

    pub fn overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picking.picker.as_ref()?;
        if picker.kind.inline() || picker.kind == Kinds::Split || self.search_inside() {
            return None;
        }
        if picker.kind == Kinds::Themes {
            return self.gallery(cx);
        }
        if !self.near
            && self.dock_hidden()
            && matches!(picker.kind, Kinds::Efforts | Kinds::Models | Kinds::Part(_))
        {
            let kind = picker.kind;
            let panel = match kind {
                Kinds::Efforts => self
                    .dial_panel(self.at, &ink, cx)
                    .map(|panel| div().child(panel)),
                Kinds::Models | Kinds::Part(_) => self
                    .model_panel(self.at, kind, &ink, cx)
                    .map(|(panel, _)| panel),
                _ => None,
            };
            if let Some(panel) = panel {
                return Some(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(px(96.))
                        .px(px(24.))
                        .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                        )
                        .child(motion::risen("picker-in", panel, ink.moves))
                        .into_any_element(),
                );
            }
        }
        let anchored = match picker.kind {
            Kinds::Efforts | Kinds::Part(_) => true,
            Kinds::Models => !self.dock_hidden(),
            _ => false,
        };
        if self.near || anchored {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                    )
                    .into_any_element(),
            );
        }
        let placed = Self::place_kind(picker.kind);
        let connecting = picker.kind == Kinds::Connect;
        let provider = self.join_provider().filter(|_| connecting);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(96.))
                .px(px(24.))
                .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(motion::risen(
                    "overlay-in",
                    h_flex()
                        .items_start()
                        .w_full()
                        .max_w(px(if connecting {
                            420.
                        } else if placed {
                            660.
                        } else {
                            560.
                        }))
                        .when(placed, |s| s.h(px(420.)))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when(placed, |s| {
                            s.child(self.place_column(picker.kind, &ink, cx))
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .when(placed, |s| s.h_full())
                                .children(
                                    provider
                                        .map(|(id, name)| self.connection_form(id, name, &ink, cx)),
                                )
                                .when(!connecting, |s| {
                                    s.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.))
                                            .pt(px(8.))
                                            .border_b(ink.edge)
                                            .border_color(ink.line)
                                            .child(self.search_row(picker.kind, &ink, cx)),
                                    )
                                })
                                .children(self.choices_list(cx)),
                        ),
                    ink.moves,
                ))
                .into_any_element(),
        )
    }

    pub fn stage(
        &mut self,
        hidden: bool,
        room: f32,
        tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let moves = ink.moves && !self.intro_active();
        if self.settings.is_some() {
            let page = v_flex().size_full().child(self.settings(hidden, cx));
            return motion::slid("settings-in", page, 10., moves).into_any_element();
        }
        if self.home {
            let what = match self.pages.open.clone() {
                _ if self.searching() => "search-in".to_string(),
                Some(id) => format!("page-in-{id}"),
                None if self.boxed => return self.home_view(hidden, room, cx),
                None => "home-in".to_string(),
            };
            let filled = self
                .pages
                .open
                .as_ref()
                .is_some_and(|id| self.live_fills(id));
            let moves = moves && !filled;
            let page = v_flex().size_full().child(self.home_view(hidden, room, cx));
            return motion::slid(SharedString::from(what), page, 10., moves).into_any_element();
        }
        if let Some(both) = self.page_hosting(cx) {
            return both;
        }
        let Some(open) = self.pane_view.pane else {
            return div()
                .size_full()
                .flex()
                .child(self.grid_view(room, cx))
                .into_any_element();
        };
        if tight && !self.choosing() {
            let waiting = self
                .convs
                .iter()
                .enumerate()
                .filter(|(_, conv)| conv.ask.is_some())
                .map(|(side, conv)| (side, conv.key))
                .max_by_key(|(side, _)| *side == self.at);
            return div()
                .size_full()
                .relative()
                .bg(ink.code.blend(ink.page.opacity(0.5)))
                .child(motion::slid(
                    "pane-in",
                    v_flex()
                        .size_full()
                        .child(self.pane(open, hidden, window, cx)),
                    if self.prefs.pane_right() { 10. } else { -10. },
                    moves,
                ))
                .when_some(waiting, |s, (side, key)| {
                    let title = self
                        .known(key)
                        .map(|conv| self.title_of(conv))
                        .unwrap_or_default();
                    s.child(
                        div()
                            .id("waiting-banner")
                            .absolute()
                            .top(px(10.))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                Button::new("waiting-answer")
                                    .primary()
                                    .small()
                                    .label(format!("Waiting for your answer \u{b7} {title}"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.at = side;
                                        this.pane_view.pane = None;
                                        this.refocus(window, cx);
                                        this.sync(cx);
                                    })),
                            ),
                    )
                })
                .into_any_element();
        }
        let right = self.prefs.pane_right();
        let width = pane_width(self.pane_view.pane_width, room);
        let main = self.grid_view(room - width, cx);
        let inner = self.pane(open, hidden && !right, window, cx);
        let pane = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .child(motion::popped(
                "pane-in",
                h_flex()
                    .absolute()
                    .top_0()
                    .when(right, |s| s.left_0().border_l(ink.edge))
                    .when(!right, |s| s.right_0().justify_end().border_r(ink.edge))
                    .w(px(width + SPARE))
                    .h_full()
                    .bg(ink.code.blend(ink.page.opacity(0.5)))
                    .border_color(ink.line)
                    .child(v_flex().flex_none().w(px(width)).h_full().child(inner)),
                width * 0.6,
                right,
                moves,
            ))
            .child(
                div()
                    .id("pane-edge")
                    .absolute()
                    .top_0()
                    .when(right, |s| s.left(px(-3.)))
                    .when(!right, |s| s.right(px(-3.)))
                    .w(px(6.))
                    .h_full()
                    .cursor_col_resize()
                    .on_drag(PaneEdge, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
                    .on_click(cx.listener(|this, click: &ClickEvent, _, cx| {
                        if click.click_count() == 2 {
                            this.pane_view.pane_width = PANE;
                            this.save_window(cx);
                            cx.notify();
                        }
                    })),
            );
        let both = div().size_full().flex();
        if right {
            both.child(main).child(pane).into_any_element()
        } else {
            both.child(pane).child(main).into_any_element()
        }
    }
}

impl Render for Gray {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let full = f32::from(window.viewport_size().width) / scale();
        let wide = full >= NARROW;
        let beside = full >= TIGHT;
        let studio = self.studio_panel(beside, &ink);
        let full = full - if beside && studio.is_some() { WIDE } else { 0. };
        self.tall = f32::from(window.viewport_size().height) / scale();
        if self.files_view.tree_of != self.conv_at(0).cwd {
            self.load_tree(cx);
        }
        if self.pane_view.pane == Some("changes") {
            self.watch_busy(cx);
        }
        let zen = self.zen && !self.home && self.settings.is_none();
        let docked = !zen && self.sidebar_view.sidebar && wide;
        let left = self.prefs.sidebar_left();
        let room = full
            - if docked {
                self.sidebar_view.sidebar_width
            } else {
                0.
            };
        let hidden = !docked;
        let chat = !self.home && self.settings.is_none();
        let aside = match self.pane_view.pane.is_some() && chat && full >= TIGHT {
            true => self.pane_view.pane_width,
            false => 0.,
        };
        self.pages.beside = docked || !zen && self.pane_view.drawer && !wide;
        let covered = self.pane_view.pane.is_some() && !self.home && full < TIGHT;
        let veiled = (self.home && !self.boxed, covered, self.conv().loading);
        if self.veiled != veiled {
            self.veiled = veiled;
            if self.picking.picker.is_none() && self.settings.is_none() {
                cx.on_next_frame(window, |this, window, cx| this.refocus(window, cx));
            }
        }
        if let Some(browser) = &self.pane_view.browser {
            let shown = self.pane_view.pane == Some("browser")
                && !self.home
                && self.settings.is_none()
                && plugins::owned(Owner::Browser);
            let full = browser.update(cx, |browser, cx| {
                browser.show(shown, window, cx);
                browser.full()
            });
            if full {
                return div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(black())
                    .text_color(ink.text)
                    .text_size(ink.size(14.))
                    .font_family(cx.theme().font_family.clone())
                    .on_action(
                        cx.listener(|this, run: &app::Run, window, cx| {
                            this.run(&run.0, window, cx)
                        }),
                    )
                    .child(browser.clone());
            }
        }
        let shape = (
            room,
            self.pane_view.pane_width,
            self.pane_view.pane.is_some(),
        );
        if self.painted != shape {
            self.painted = shape;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        self.settle_theme(window, cx);
        self.keep_departing(window);
        if (0..self.switched.len()).any(|side| self.switching(side, &ink).is_some()) {
            window.request_animation_frame();
        }
        self.settle_tabs(window, cx);
        self.settle_ghosts(window, cx);
        let bare = self.uncovered();
        let first =
            self.sign_in.starting && self.talks.first().is_some_and(|talk| talk.rows.is_empty());
        let page =
            self.plain(0) || self.home && self.settings.is_none() && self.pages.open.is_some();
        let art = (!first && (bare || !page && self.prefs.art_in_chats()))
            .then(|| self.backdrop(0, bare, cx))
            .flatten();
        let art = match self.dimming() {
            Some(gone) => {
                let bright = self.backdrop(0, true, cx);
                bright.map(|bright| {
                    let bright = bright.opacity(1. - gone);
                    div().absolute().inset_0().children(art).child(bright)
                })
            }
            None => art,
        };
        let covered_by_art = art.is_some();
        let strip = self.strip(hidden, covered_by_art && bare, cx);
        let stage = if zen {
            div()
                .size_full()
                .flex()
                .child(self.grid_view(room, cx))
                .into_any_element()
        } else {
            self.stage(false, room, full < TIGHT, window, cx)
        };
        let drawer = (!zen && self.pane_view.drawer && !wide).then(|| {
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .when(!left, |s| s.justify_end())
                .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.pane_view.drawer = false;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(self.sidebar(cx)),
                )
        });
        let filler = self.find.is_some().then(|| find::filler(cx));
        div()
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .flex()
            .bg(ink.side)
            .text_color(ink.text)
            .text_size(ink.size(14.))
            .font_family(cx.theme().font_family.clone())
            .on_action(cx.listener(|this, run: &app::Run, window, cx| this.run(&run.0, window, cx)))
            .on_action(cx.listener(|this, _: &app::Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &app::Complete, window, cx| {
                if this.command_picker_tab(window, cx) || this.step_lane(1, window, cx) {
                    cx.stop_propagation();
                } else if this.picking.picker.is_some() {
                    this.complete(window, cx);
                } else if !this.take_ghost(window, cx) {
                    window.focus_next(cx);
                }
            }))
            .capture_key_down(cx.listener(|this, _, _, cx| this.skip_intro(cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.skip_intro(cx)))
            .capture_action(cx.listener(Self::copying))
            .on_action(cx.listener(Self::paste_inline))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.move_pick(-1, cx)
                    || this.find_arrow(-1, window, cx)
                    || this.step_recall(-1, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                if this.step_lane(-1, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.step_lane(1, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.move_pick(1, cx)
                    || this.find_arrow(1, window, cx)
                    || this.step_recall(1, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .drag_over::<ExternalPaths>({
                let mark = ink.pick;
                move |s, _, _, _| s.border_2().border_color(mark)
            })
            .on_drop(cx.listener(
                |this, paths: &ExternalPaths, window, cx| match this.settings {
                    Some(app::Tab::Appearance) => this.hang(paths.paths(), window, cx),
                    _ => this.attach(paths.paths(), window, cx),
                },
            ))
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<SidebarEdge>, _, cx| {
                    let x = f32::from(drag.event.position.x) / scale();
                    this.sidebar_view.sidebar_width =
                        sidebar_width(if left { x } else { full - x });
                    cx.notify();
                }),
            )
            .on_drag_move(
                cx.listener(move |this, drag: &DragMoveEvent<PaneEdge>, _, cx| {
                    let x = f32::from(drag.event.position.x) / scale();
                    let (from, to) = if left {
                        (full - room, full)
                    } else {
                        (0., room)
                    };
                    let width = if this.prefs.pane_right() {
                        to - x
                    } else {
                        x - from
                    };
                    this.pane_view.pane_width = pane_width(width, room);
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &SidebarEdge, _, cx| this.save_window(cx)))
            .on_drop(cx.listener(|this, _: &PaneEdge, _, cx| this.save_window(cx)))
            .when(docked && left, |s| s.child(self.sidebar(cx)))
            .child(
                v_flex().flex_1().min_w_0().h_full().child(
                    v_flex()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .when(art.is_some(), |s| s.bg(ink.page))
                        .children(art)
                        .when(covered_by_art && bare && self.intro_active(), |s| {
                            s.child(crate::art::intro::welcome_wash(ink.page))
                        })
                        .when(!zen, |s| s.child(strip))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .when(!covered_by_art, |s| s.bg(ink.page))
                                .child(stage)
                                .when(zen, |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .top(px(10.))
                                            .right(px(if self.grid.many() { 48. } else { 12. }))
                                            .opacity(0.75)
                                            .hover(|s| s.opacity(1.))
                                            .child(
                                                Button::new("exit-zen")
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded(ink.round)
                                                    .px(px(10.))
                                                    .border(ink.edge)
                                                    .border_color(ink.line)
                                                    .bg(ink.frame)
                                                    .child(
                                                        h_flex()
                                                            .gap(px(5.))
                                                            .text_size(ink.size(12.))
                                                            .text_color(ink.mute)
                                                            .child(
                                                                Icon::new(GIcon::Zen).size(px(12.)),
                                                            )
                                                            .child("Exit Zen mode"),
                                                    )
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.act(Act::Zen, window, cx)
                                                        },
                                                    )),
                                            ),
                                    )
                                })
                                .children(
                                    (self.home || self.settings.is_some())
                                        .then(|| self.landing(0, cx))
                                        .flatten(),
                                ),
                        ),
                ),
            )
            .when(docked && !left, |s| s.child(self.sidebar(cx)))
            .children(drawer)
            .children(studio)
            .children(filler)
            .children(self.float_view(window, cx))
            .children(self.overlay(cx))
            .children(self.asked.as_ref().map(|asked| asked.draw(ink.moves)))
            .children(self.command_picker_view(cx))
            .children(self.command_panel_view(cx))
            .children(self.undo_view(cx))
            .children(self.lens_view(window, cx))
            .children(self.spreading(window))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(if docked && left {
                        self.sidebar_view.sidebar_width
                    } else {
                        0.
                    }))
                    .right(px(aside
                        + if docked && !left {
                            self.sidebar_view.sidebar_width
                        } else {
                            0.
                        }))
                    .child(flash::view(cx)),
            )
    }
}

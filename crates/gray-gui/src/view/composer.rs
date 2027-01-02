use super::*;

impl Gray {
    pub fn chill(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let strip = h_flex()
            .min_h(ink.row(40.))
            .flex_none()
            .flex_wrap()
            .pl(px(14.))
            .pr(px(8.))
            .py(px(4.))
            .gap(px(8.))
            .border_b_1()
            .border_color(ink.line)
            .text_size(ink.size(14.));
        if let Some(since) = conv.compacting {
            let spent = model::now().saturating_sub(since);
            return Some(
                strip
                    .text_color(ink.mute)
                    .child(spinner(ink.mute))
                    .child("Compacting context")
                    .child(div().text_color(ink.mute.opacity(0.7)).child(took(spent)))
                    .into_any_element(),
            );
        }
        let resend = conv.warned?;
        let said = self.cold(side)?;
        let carries = resend == Resend::Message && self.route("continue").is_some();
        Some(
            strip
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .text_color(ink.warn)
                        .child(said),
                )
                .when(carries, |s| {
                    s.child(
                        Button::new(("carry", side))
                            .ghost()
                            .small()
                            .label("Continue fresh")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.carry_on(side, window, cx)
                            })),
                    )
                })
                .child(
                    Button::new(("anyway", side))
                        .ghost()
                        .small()
                        .label("Send anyway")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.send_anyway(side, window, cx)
                        })),
                )
                .into_any_element(),
        )
    }

    pub fn tray(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        if conv.queued.is_empty() {
            return None;
        }
        let total_queued = conv.queued.len();
        let rows = conv.queued.iter().enumerate().map(|(q, prompt)| {
            let can_move = !prompt.passing() && !prompt.sent && prompt.relay.is_none();
            let said = first_line(&prompt.text);
            let files = match prompt.files.len() {
                0 => None,
                1 => Some("1 file".to_string()),
                n => Some(format!("{n} files")),
            };
            let ours = prompt.relay.is_none();
            let turns = ours && prompt.steers() && conv.running;
            let when = match &prompt.relay {
                Some(Relay::Sending(_)) => "Sending",
                Some(Relay::Sent(_)) => "Delivered",
                Some(_) => "Queued",
                None if !conv.running => "Queued",
                None if conv.jumping && (prompt.sent || prompt.command) => "Sending",
                None if prompt.sent => "Next step",
                None => "After this turn",
            };
            let tool = |name: &'static str, icon: GIcon, tip: &'static str| {
                Button::new((name, q))
                    .ghost()
                    .small()
                    .icon(Icon::new(icon).text_color(ink.mute))
                    .tooltip(tip)
            };
            let send_now = || {
                let tip = if conv.running {
                    "Send now, stopping the reply"
                } else {
                    "Send now"
                };
                Button::new(("now", q))
                    .ghost()
                    .small()
                    .icon(Icon::new(GIcon::ArrowUp).text_color(ink.text))
                    .accessibility_label("Send now")
                    .tooltip(tip)
            };
            h_flex()
                .id(("queued", q))
                .group("queued")
                .h(ink.row(32.))
                .flex_none()
                .pl(px(16.))
                .pr(px(8.))
                .gap(px(8.))
                .text_size(ink.size(14.))
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .gap(px(8.))
                        .when(!said.is_empty(), |s| {
                            s.child(div().min_w_0().truncate().child(said))
                        })
                        .children(
                            files.map(|files| div().flex_none().text_color(ink.mute).child(files)),
                        ),
                )
                .when(!prompt.passing(), |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .when(total_queued > 1 && can_move && q > 0, |s| {
                                s.child(tool("up", GIcon::ChevronUp, "Move up").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_queued(side, q, -1, cx)
                                    }),
                                ))
                            })
                            .when(total_queued > 1 && can_move && q + 1 < total_queued, |s| {
                                s.child(tool("down", GIcon::ChevronDown, "Move down").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.move_queued(side, q, 1, cx)
                                    }),
                                ))
                            })
                            .child(tool("edit", GIcon::Compose, "Edit").on_click(cx.listener(
                                move |this, _, window, cx| this.edit_queued(side, q, window, cx),
                            )))
                            .child(tool("remove", GIcon::Close, "Remove").on_click(
                                cx.listener(move |this, _, _, cx| this.drop_queued(side, q, cx)),
                            ))
                            .when(!ours && self.stoppable_elsewhere(side), |s| {
                                s.child(send_now().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.stop_elsewhere(side, window, cx)
                                    },
                                )))
                            })
                            .when(ours && (conv.running || conv.ready), |s| {
                                s.child(send_now().on_click(cx.listener(
                                    move |this, _, window, cx| this.send_now(side, q, window, cx),
                                )))
                            }),
                    )
                })
                .child(
                    Button::new(("when", q))
                        .map(|b| if turns { b.outline() } else { b.ghost() })
                        .xsmall()
                        .rounded(ink.round)
                        .disabled(!turns)
                        .child(
                            div()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(when),
                        )
                        .when(turns, |s| {
                            s.tooltip(match prompt.sent {
                                true => "Hold until this turn is done",
                                false => "Send with the next step",
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.defer(side, q, cx))),
                )
        });
        let fit = (self.tall * 0.4 / 32.).floor().max(3.);
        let shown = match total_queued as f32 > fit {
            true => fit - 0.5,
            false => total_queued as f32,
        };
        let held = div()
            .relative()
            .border_b_1()
            .border_color(ink.line)
            .child(
                v_flex()
                    .id("tray")
                    .h(ink.row(32.) * shown)
                    .overflow_y_scroll()
                    .track_scroll(&conv.tray)
                    .children(rows),
            )
            .vertical_scrollbar(&conv.tray);
        Some(motion::risen(("tray-in", side), held, ink.moves).into_any_element())
    }

    pub fn chip(
        &self,
        id: (&'static str, usize),
        logo: Option<AnyElement>,
        label: String,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ring = cx.theme().ring;
        let entering = kind == Kinds::Models && self.conv_at(id.1).pending_pick.is_some();
        let text: AnyElement = if entering && ink.moves {
            div()
                .min_w_0()
                .truncate()
                .child(label)
                .with_animation(
                    SharedString::from(format!("chip-next-{}-{}", id.0, id.1)),
                    Animation::new(motion::QUICK),
                    |s, along| s.opacity(along).left(px(5. * (1. - along))),
                )
                .into_any_element()
        } else {
            div().min_w_0().truncate().child(label).into_any_element()
        };
        div()
            .id(id)
            .h(ink.row(28.))
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(300.))
            .px(px(8.))
            .gap(px(7.))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .flex()
            .items_center()
            .rounded(ink.round)
            .text_color(ink.mute)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover).text_color(ink.text))
            .children(logo)
            .child(text)
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
    }

    pub(crate) fn slot_name(slot: &Value) -> (String, String) {
        let id = slot["value"].as_str().unwrap_or_default();
        let mut options = slot["options"].as_array().into_iter().flatten();
        let name = options
            .find(|o| o["id"] == id)
            .and_then(|o| o["name"].as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id);
        (id.to_string(), name.to_string())
    }

    pub fn slot_chips(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let slots = self.slots(conv);
        if slots.is_empty() {
            return None;
        }
        let active_key = conv
            .turns
            .last()
            .and_then(|turn| turn.active_sidekick())
            .map(|sidekick| if sidekick { "sidekick" } else { "lead" });
        let mut names = h_flex().min_w_0().gap(px(5.));
        let mut told = Vec::new();
        for (i, slot) in slots.iter().enumerate() {
            let (id, name) = Self::slot_name(slot);
            let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
            let short = name.strip_prefix("Claude ").unwrap_or(&name).to_string();
            let label = slot["label"].as_str().unwrap_or_default();
            let from = self.slot_provider(conv, i, &id);
            told.push(match from.is_empty() {
                true => format!("{label}: {name}"),
                false => format!("{label}: {name} ({from})"),
            });
            if i > 0 {
                names = names.child(div().flex_none().text_color(ink.mute).child("·"));
            }
            let role = slot["key"].as_str().unwrap_or_default();
            let emphasized = active_key.is_some_and(|active| slot["key"].as_str() == Some(active));
            let known = matches!(role, "lead" | "sidekick");
            let dimmed = active_key.is_some() && known && !emphasized;
            let mut group = h_flex()
                .min_w_0()
                .gap(px(4.))
                .child(brands::logo(brands::model(raw, &name, ""), 14., ink))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(if emphasized { ink.text } else { ink.mute })
                        .child(short),
                );
            if dimmed {
                group = group.opacity(0.6);
            }
            let group: AnyElement = if emphasized && ink.moves {
                group
                    .with_animation(
                        SharedString::from(format!("slot-active-{side}-{role}")),
                        Animation::new(motion::QUICK),
                        |s, along| s.opacity(0.6 + 0.4 * along),
                    )
                    .into_any_element()
            } else {
                group.into_any_element()
            };
            let group = div()
                .id(SharedString::from(format!("slot-role-{side}-{i}")))
                .flex_shrink_1()
                .min_w_0()
                .child(group)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.at = side;
                    this.open_picker(Kinds::Part(i), window, cx)
                }));
            names = names.child(group);
        }
        let open = match self.picking.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Part(at)) => Kinds::Part(at),
            _ => Kinds::Part(0),
        };
        let ring = cx.theme().ring;
        let chip = div()
            .id(("part", side))
            .h(ink.row(28.))
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(300.))
            .overflow_hidden()
            .px(px(8.))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .flex()
            .items_center()
            .rounded(ink.round)
            .text_color(ink.mute)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover))
            .child(names)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.open_picker(Kinds::Part(0), window, cx)
            }));
        Some(
            div()
                .relative()
                .min_w_0()
                .child(
                    div()
                        .id(("part-tip", side))
                        .min_w_0()
                        .tooltip(whole(told.join(", ")))
                        .child(chip),
                )
                .children(self.model_menu(side, open, ink, cx))
                .into_any_element(),
        )
    }

    pub fn slot_cards(&self, side: usize, on: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let ring = cx.theme().ring;
        let conv = self.conv_at(side);
        let slots = self.slots(conv).iter().enumerate();
        let cards = slots.map(|(i, slot)| {
            let (id, name) = Self::slot_name(slot);
            let raw = id.split_once(':').map_or(id.as_str(), |(_, m)| m);
            let label = slot["label"].as_str().unwrap_or_default();
            let from = self.slot_provider(conv, i, &id);
            let heading = match from.is_empty() {
                true => label.to_string(),
                false => format!("{label} · {from}"),
            };
            let short = name.strip_prefix("Claude ").unwrap_or(&name).to_string();
            v_flex()
                .id(("part-card", i))
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(9.))
                .gap(px(4.))
                .tab_index(0)
                .rounded(ink.round)
                .border_1()
                .border_color(if i == on { ink.mute } else { ink.line })
                .when(i == on, |s| s.bg(ink.pick))
                .when(i != on, |s| s.cursor_pointer().hover(|s| s.bg(ink.hover)))
                .focus_visible(|s| s.border_color(ring))
                .child(
                    div()
                        .truncate()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(heading),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(7.))
                        .child(brands::logo(brands::model(raw, &name, ""), 15., ink))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(short),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if i != on {
                        this.at = side;
                        this.open_picker(Kinds::Part(i), window, cx)
                    }
                }))
        });
        h_flex()
            .flex_none()
            .px(px(8.))
            .pt(px(8.))
            .gap(px(8.))
            .children(cards)
    }

    pub fn model_panel(
        &self,
        side: usize,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<(Div, f32)> {
        let picker = self.picking.picker.as_ref()?;
        if picker.kind != kind || self.at != side {
            return None;
        }
        let laned = self.search.read(cx).value().trim().is_empty();
        let lanes = match kind {
            Kinds::Models => self.lanes(),
            Kinds::Part(at) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let many = lanes.len() > 1;
        let inset = 40.;
        let room = (self.span(side) - 56.).clamp(200., self.prefs.width().1);
        let part = match kind {
            Kinds::Part(at) => Some(at),
            _ => None,
        };
        let width = room.min(if many { 580. } else { 370. });
        let shift = (width + inset - room).clamp(0., inset);
        let snug = many && width < 400.;
        let add = lanes.last().is_some_and(|(id, _)| id == OFFERS);
        let mut column = lanes.into_iter().enumerate().map(|(i, (id, name))| {
            let here = laned && id == picker.lane;
            let logo = match id.as_str() {
                RECENT => brands::mark(GIcon::Clock.path(), 15., ink).into_any_element(),
                OFFERS => brands::mark(GIcon::Plus.path(), 15., ink).into_any_element(),
                _ if id.starts_with(MIXED) => brands::logo(brands::model("", &name, ""), 15., ink),
                _ => brands::logo(brands::provider(&id, &name), 15., ink),
            };
            let mates = self.lane_mates(&id);
            let gone: Vec<(String, String)> = mates
                .iter()
                .map(|p| (text_of(p, "id"), text_of(p, "name")))
                .filter(|(id, _)| kind == Kinds::Models && self.removable(id))
                .map(|(id, name)| match mates.len() {
                    1 => (id, "Disconnect".to_string()),
                    _ => (id, format!("Disconnect {name}")),
                })
                .collect();
            let gone = (!gone.is_empty()).then(|| (cx.weak_entity(), gone));
            let row = lane_row(("lane", i), here, logo, name.clone(), ink)
                .when(snug, |s| s.tooltip(whole(name)))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.show_lane(id.clone(), window, cx)),
                );
            match gone {
                Some((me, gone)) => row
                    .context_menu(move |menu, _, _| {
                        gone.iter().fold(menu, |menu, (id, said)| {
                            menu.item(choice(&me, said.clone(), Act::Disconnect(id.clone())))
                        })
                    })
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });
        let add = if add { column.next_back() } else { None };
        let column = v_flex()
            .flex_none()
            .h_full()
            .w(px(if snug { 52. } else { 184. }))
            .bg(ink.code)
            .child(
                lanes_column(ink)
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .children(column),
            )
            .children(add.map(|row| {
                div()
                    .flex_none()
                    .p(px(8.))
                    .border_t_1()
                    .border_color(ink.line)
                    .child(row)
            }));
        let panel = h_flex()
            .items_start()
            .occlude()
            .w(px(width))
            .h(px(if part.is_some() { 470. } else { 380. }))
            .border(ink.edge)
            .border_color(ink.line)
            .rounded(ink.round)
            .bg(ink.frame)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(many, |s| s.child(column))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(part.map(|at| self.slot_cards(side, at, ink, cx)))
                    .child(
                        h_flex()
                            .flex_none()
                            .pl(px(18.))
                            .pr(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(ink.line)
                            .child(Icon::new(GIcon::Search).size(px(15.)).text_color(ink.mute))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.search)
                                        .appearance(false)
                                        .text_size(ink.size(14.)),
                                ),
                            ),
                    )
                    .children(self.choices_list(cx))
                    .children(part.and_then(|_| {
                        let rows = self.effort_rows(side, picker.level, ink, cx)?;
                        Some(
                            rows.flex_none()
                                .px(px(14.))
                                .py(px(12.))
                                .border_t_1()
                                .border_color(ink.line)
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
                                )
                                .on_mouse_up_out(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
                                ),
                        )
                    })),
            );
        Some((panel, shift))
    }

    pub fn model_menu(
        &self,
        side: usize,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (panel, shift) = self.model_panel(side, kind, ink, cx)?;
        let menu = anchored()
            .anchor(Anchor::BottomLeft)
            .snap_to_window_with_margin(px(8.))
            .child(risen(("models-in", side), panel, ink.moves));
        Some(
            div()
                .absolute()
                .top(px(-8.))
                .left(px(-shift))
                .child(deferred(menu).with_priority(1))
                .into_any_element(),
        )
    }

    pub fn ends(&self, ink: &Ink, cx: &App) -> (Hsla, Hsla) {
        match self.tints(cx) {
            Some((body, spark)) if cx.theme().mode.is_dark() => {
                (hex(body).blend(ink.text.opacity(0.25)), hex(spark))
            }
            Some((body, spark)) => (hex(body), hex(spark)),
            _ => (cx.theme().primary, cx.theme().primary),
        }
    }

    pub fn tuning(&self, conv: &Conv) -> String {
        let effort = match self.efforts_of(conv).is_empty() {
            true => String::new(),
            false => effort_name(&conv.effort),
        };
        match (effort.is_empty(), conv.fast) {
            (false, true) => format!("{effort} · Fast"),
            (false, false) => effort,
            (true, true) => "Fast".into(),
            (true, false) => "Standard".into(),
        }
    }

    pub fn effort_rows(
        &self,
        side: usize,
        at: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let conv = self.conv_at(side);
        let efforts = self.efforts_of(conv);
        let count = efforts.len();
        if count == 0 {
            return None;
        }
        let steps = count.saturating_sub(1).max(1) as f32;
        let level = efforts.get(at);
        let full = level.map(|_| if count > 1 { at as f32 / steps } else { 1. });
        let moves = ink.moves;
        let name = match level {
            Some(level) => effort_name(level),
            None if conv.effort.is_empty() => "Standard".into(),
            None => effort_name(&conv.effort),
        };
        let name = div()
            .relative()
            .font_weight(FontWeight::MEDIUM)
            .child(name)
            .with_animation(
                ("effort-name", at),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                move |s, along| match moves {
                    true => s.opacity(along).top(px(5. * (1. - along))),
                    false => s,
                },
            );
        let track = dial(
            ("dial", side),
            Dial {
                at: full,
                paint: Paint {
                    ends: self.ends(ink, cx),
                    unlit: ink.mute.opacity(0.35),
                    solid: !self.prefs.dithered(),
                },
                thumb: ink.text,
                moves,
            },
        );
        let stops = (0..count).map(|i| {
            div()
                .id(("stop", i))
                .h_full()
                .w(relative(match i == 0 || i + 1 == count {
                    true if count > 1 => 0.5 / steps,
                    _ => 1. / steps,
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.turn_dial(i, cx)),
                )
                .on_mouse_move(cx.listener(move |this, moved: &MouseMoveEvent, _, cx| {
                    if moved.pressed_button == Some(MouseButton::Left) {
                        this.turn_dial(i, cx)
                    }
                }))
        });
        Some(
            v_flex()
                .gap(px(12.))
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_color(ink.mute).child("Effort"))
                        .child(name),
                )
                .child(
                    div()
                        .relative()
                        .h(px(30.))
                        .cursor_pointer()
                        .child(track)
                        .child(h_flex().relative().size_full().children(stops)),
                )
                .when(count > 1, |s| {
                    s.child(
                        h_flex()
                            .justify_between()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child("Faster")
                            .child("Smarter"),
                    )
                }),
        )
    }

    pub fn dial_panel(
        &self,
        side: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let picker = self.picking.picker.as_ref()?;
        if picker.kind != Kinds::Efforts || self.at != side {
            return None;
        }
        let conv = self.conv_at(side);
        let efforts = self.efforts_of(conv);
        let (at, count) = (picker.at, efforts.len());
        let panel = v_flex()
            .id("dial")
            .track_focus(&self.dial_focus)
            .occlude()
            .w(px(280.))
            .p(px(14.))
            .gap(px(12.))
            .rounded(ink.round)
            .bg(ink.pick)
            .on_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                match key.keystroke.key.as_str() {
                    "left" | "down" | "right" | "up" if at >= count => this.turn_dial(0, cx),
                    "left" | "down" => this.turn_dial(at.saturating_sub(1), cx),
                    "right" | "up" => this.turn_dial(at + 1, cx),
                    "home" => this.turn_dial(0, cx),
                    "end" => this.turn_dial(count, cx),
                    "enter" | "space" => return this.dismiss(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
                this.set_dial(window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.set_dial(window, cx)),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.effort_rows(side, at, ink, cx))
            .when(self.has_fast(conv), |s| {
                s.child(
                    h_flex()
                        .justify_between()
                        .child(
                            v_flex().child("Fast").child(
                                div()
                                    .text_size(ink.size(12.))
                                    .text_color(ink.mute)
                                    .child("Quicker replies, higher usage"),
                            ),
                        )
                        .child(
                            Switch::new("fast")
                                .checked(conv.fast)
                                .accessibility_label("Fast")
                                .on_change(cx.listener(|this, on: &bool, window, cx| {
                                    this.act(Act::Fast(*on), window, cx)
                                })),
                        ),
                )
            });
        Some(panel)
    }

    pub fn dial(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.dial_panel(side, ink, cx)?;
        Some(
            deferred(div().absolute().bottom(ink.row(36.)).left_0().child(risen(
                ("dial-in", side),
                panel,
                ink.moves,
            )))
            .with_priority(1)
            .into_any_element(),
        )
    }

    pub fn action_button(
        &self,
        action: actions::Action,
        side: usize,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let shown = action.place.is_empty() && self.prefs.shows(&action.id);
        let title = action.title.clone().filter(|_| shown)?;
        Some(
            Button::new(SharedString::from(action.id.clone()))
                .ghost()
                .size(px(28.))
                .p_0()
                .child(action.icon().size(px(17.)))
                .tooltip(title)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.start_job(&action.id, side, None, window, cx)
                })),
        )
    }

    pub fn send_face(&self, side: usize, stop: bool, idle: bool, ink: &Ink) -> AnyElement {
        let (was, mut at) = self.flipped[side].get();
        if was != stop {
            at = Some(Instant::now());
            self.flipped[side].set((stop, at));
        }
        let (icon, other) = match stop {
            true => (GIcon::Square, GIcon::ArrowUp),
            false => (GIcon::ArrowUp, GIcon::Square),
        };
        let face = pressable(icon, !idle, ink);
        if motion::eased(at, motion::QUICK, ink.moves).is_none() {
            return face.into_any_element();
        }
        let gone = pressable(other, true, ink).absolute().top_0().left_0();
        div()
            .relative()
            .size(px(32.))
            .child(gone.with_animation(
                ("send-gone", usize::from(stop)),
                Animation::new(motion::QUICK),
                |s, along| s.opacity(1. - along),
            ))
            .child(face.with_animation(
                ("send-face", usize::from(stop)),
                Animation::new(motion::QUICK),
                |s, along| s.opacity(along),
            ))
            .into_any_element()
    }

    pub fn composer(&self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv_at(side);
        let empty = self.typed_in(side, cx).trim().is_empty() && conv.bare();
        let sub = self.subagent(conv);
        if sub.is_some_and(|s| !s.managed) {
            return div()
                .py(px(12.))
                .text_size(ink.size(14.))
                .text_color(ink.mute)
                .child("You can only watch this one. It was started outside this Gray.")
                .into_any_element();
        }
        let busy = conv.running || sub.is_some_and(|s| s.running) || self.stoppable_elsewhere(side);
        let stop = busy && empty;
        let entity = cx.entity();
        let mentions = mentioned_files(&self.typed_in(side, cx));
        let has_context = !conv.files.is_empty() || !mentions.is_empty();
        let mut files = h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .pt(px(12.));
        for (i, path) in conv.files.iter().enumerate() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files = files.child(
                div()
                    .id(SharedString::from(format!("file-{side}-{i}")))
                    .group("file")
                    .relative()
                    .tooltip(whole(name))
                    .child(
                        div()
                            .id(SharedString::from(format!("held-{side}-{i}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let all = lens::sized(&this.conv_at(side).files);
                                if i < all.len() {
                                    this.magnify(all, i, window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .size(px(54.))
                                    .rounded(ink.round)
                                    .border(ink.edge)
                                    .border_color(ink.line)
                                    .overflow_hidden()
                                    .child(
                                        img(remote::picture(path).unwrap_or_default())
                                            .size_full()
                                            .aspect_square()
                                            .object_fit(ObjectFit::Cover),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .invisible()
                            .group_hover("file", |s| s.visible())
                            .child(
                                Button::new(SharedString::from(format!("drop-{side}-{i}")))
                                    .xsmall()
                                    .icon(GIcon::Close)
                                    .tooltip("Remove")
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.detach(side, i, cx)),
                                    ),
                            ),
                    ),
            );
        }
        for (i, ref_path) in mentions.iter().enumerate() {
            let base = std::path::Path::new(ref_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| ref_path.clone());
            let open_path = {
                let p = PathBuf::from(ref_path);
                if p.is_absolute() { p } else { conv.cwd.join(p) }
            };
            let drop_token = format!("@{ref_path}");
            let kind = open_path.extension().unwrap_or_default();
            let kind = kind.to_string_lossy().to_lowercase();
            let picture = app::IMAGES
                .contains(&&*kind)
                .then(|| remote::picture(&open_path))
                .flatten();
            let icon = match picture {
                Some(path) => img(path)
                    .size(px(18.))
                    .flex_none()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => file_badge(ref_path, &ink).unwrap_or_else(|| {
                    Icon::new(GIcon::File)
                        .size(px(13.))
                        .text_color(ink.mute)
                        .into_any_element()
                }),
            };
            files = files.child(
                h_flex()
                    .id(SharedString::from(format!("ctx-ref-{side}-{i}")))
                    .group("ctx-ref")
                    .h(ink.row(26.))
                    .max_w(px(220.))
                    .pl(px(6.))
                    .pr(px(4.))
                    .gap(px(6.))
                    .rounded(ink.round)
                    .border(ink.edge)
                    .border_color(ink.line)
                    .bg(ink.frame)
                    .cursor_pointer()
                    .tooltip(whole(ref_path.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::File(open_path.clone()), window, cx)
                    }))
                    .child(icon)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(ink.size(12.5))
                            .text_color(ink.text)
                            .child(base),
                    )
                    .child(
                        Button::new(SharedString::from(format!("drop-ref-{side}-{i}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Close).size(px(11.)).text_color(ink.mute))
                            .tooltip("Remove reference")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let cur = this.typed_in(side, cx);
                                let next = cur
                                    .replace(&format!("{drop_token} "), "")
                                    .replace(&format!(" {drop_token}"), "")
                                    .replace(&drop_token, "");
                                this.talks[side].composer.update(cx, |ta, cx| {
                                    ta.set_value(next, window, cx);
                                });
                                this.remember(side, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        let tuned = sub.is_none_or(|sub| sub.tunable());
        let order = self.prefs.order("message_box", &MESSAGE_BOX);
        let mut bar = h_flex().overflow_hidden().p(px(8.)).gap(px(4.));
        for id in &order {
            let shown = self.prefs.shows(id);
            bar = match id.as_str() {
                GAP => bar.child(div().flex_1()),
                "attach" if shown => bar.child(self.icon_button(
                    ("attach", side),
                    GIcon::Clip,
                    "Attach",
                    Act::Attach,
                    cx,
                )),
                "model" => bar
                    .child(
                        div()
                            .relative()
                            .min_w_0()
                            .when(
                                tuned && !conv.model.is_empty() && self.prefs.shows("model"),
                                |s| {
                                    let current = self.model_name(conv);
                                    let brand =
                                        brands::serving(&conv.model, &current, &conv.provider);
                                    let name = match conv.pending_pick.as_ref() {
                                        Some(next) => format!("{next} · from the next step"),
                                        None => current,
                                    };
                                    let logo = brands::logo(brand, 14., &ink);
                                    s.child(self.chip(
                                        ("model", side),
                                        Some(logo),
                                        name,
                                        Kinds::Models,
                                        &ink,
                                        cx,
                                    ))
                                },
                            )
                            .when(sub.is_none() && conv.model.is_empty(), |s| {
                                let listed = self.machines.catalog_of == remote::machine(&conv.cwd)
                                    && self.catalog.is_object();
                                if conv.greeted() && listed {
                                    let ready = self.providers().any(|p| p["connected"] == true);
                                    return s.child(
                                        Button::new(("model", side))
                                            .primary()
                                            .small()
                                            .label(match ready {
                                                true => "Choose a model",
                                                false => "Connect a model",
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.at = side;
                                                this.open_picker(Kinds::Models, window, cx)
                                            })),
                                    );
                                }
                                s.when(conv.greeted() || remote::far(&conv.cwd), |s| {
                                    s.child(self.chip(
                                        ("model", side),
                                        None,
                                        "Choose a model".into(),
                                        Kinds::Models,
                                        &ink,
                                        cx,
                                    ))
                                })
                            })
                            .children(self.model_menu(side, Kinds::Models, &ink, cx)),
                    )
                    .when(tuned && self.prefs.shows("model"), |s| {
                        s.children(self.slot_chips(side, &ink, cx))
                    }),
                "effort" if shown && tuned && self.tunes(conv) => bar.child(
                    div()
                        .relative()
                        .min_w_0()
                        .child(self.chip(
                            ("effort", side),
                            None,
                            self.tuning(conv),
                            Kinds::Efforts,
                            &ink,
                            cx,
                        ))
                        .children(self.dial(side, &ink, cx)),
                ),
                "limits" => bar.children(self.limits_piece(side, &ink, cx)),
                "context" if shown => bar.children(self.usage(side, &ink, cx)),
                "plugin_buttons" if shown => {
                    let rest = actions::all()
                        .into_iter()
                        .filter(|action| !order.contains(&action.id));
                    bar.children(rest.filter_map(|action| self.action_button(action, side, cx)))
                }
                "send" => bar.child(div().w(px(4.))).child({
                    let idle = empty && !stop;
                    let tip = if stop { "Stop" } else { "Send" };
                    let go = Button::new(("send", side))
                        .flex_none()
                        .size(px(32.))
                        .p_0()
                        .border_0()
                        .rounded(ink.round)
                        .child(self.send_face(side, stop, idle, &ink))
                        .accessibility_label(tip)
                        .disabled(idle)
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            this.at = side;
                            if stop && ev.click_count() > 1 {
                                return;
                            }
                            if stop {
                                this.act(Act::Stop, window, cx)
                            } else {
                                this.submit(window, cx)
                            }
                        }));
                    div()
                        .id(("send-tip", side))
                        .flex_none()
                        .tooltip(whole(tip.into()))
                        .child(go)
                }),
                id => {
                    let action = actions::all().into_iter().find(|action| action.id == id);
                    bar.children(action.and_then(|action| self.action_button(action, side, cx)))
                }
            };
        }
        let bar = self
            .job_bar(side, &ink, cx)
            .unwrap_or_else(|| bar.into_any_element());
        let inline = self.at == side
            && self
                .picking
                .picker
                .as_ref()
                .is_some_and(|p| p.kind.inline() && !p.shown.is_empty());
        div()
            .relative()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.code)
                    .children(self.page_strips(side, &ink, cx))
                    .children(self.chill(side, &ink, cx))
                    .when_some(conv.btw.as_deref(), |s, text| {
                        let key = conv.key;
                        s.child(
                            h_flex()
                                .items_start()
                                .gap(px(10.))
                                .px(px(12.))
                                .py(px(8.))
                                .border_b_1()
                                .border_color(ink.line)
                                .child(div().text_color(ink.mute).child("/btw"))
                                .child(
                                    div()
                                        .id(("btw-scroll", side))
                                        .flex_1()
                                        .min_w_0()
                                        .max_h(ink.row(160.))
                                        .overflow_y_scroll()
                                        .child(markdown(("btw-answer", side), text, cx)),
                                )
                                .child(
                                    Button::new(("btw-close", side))
                                        .ghost()
                                        .small()
                                        .icon(Icon::new(GIcon::Close).text_color(ink.mute))
                                        .tooltip("Dismiss side question")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(conv) = this.by_key(key) {
                                                conv.btw = None;
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .children(self.tray(side, &ink, cx))
                    .when(has_context, |s| s.child(files))
                    .children(self.notes(side, cx))
                    .child(
                        div().px(px(6.)).pt(px(10.)).pb(px(6.)).child(
                            Textarea::new(&self.talks[side].composer)
                                .appearance(false)
                                .text_size(ink.size(15.))
                                .line_height(ink.size(22.))
                                .aria_label("Message")
                                .on_paste(move |item, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.at = side;
                                        this.paste(item, window, cx)
                                    })
                                }),
                        ),
                    )
                    .child(bar),
            )
            .when(inline, |s| {
                let list = div()
                    .occlude()
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .children(self.choices_list(cx));
                s.child(
                    div()
                        .absolute()
                        .bottom_full()
                        .left_0()
                        .right_0()
                        .mb(px(8.))
                        .child(motion::risen(("inline-in", side), list, ink.moves)),
                )
            })
            .into_any_element()
    }

    pub fn prompt_row(
        &self,
        side: usize,
        below: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let this = cx.entity();
        self.prefs.shows("prompt_bar").then(|| {
            canvas(
                move |area, window, cx| {
                    let mut bar = this.update(cx, |this, cx| this.prompt_bar(side, below, cx))?;
                    bar.prepaint_as_root(area.origin, area.size.into(), window, cx);
                    Some(bar)
                },
                |_, bar, window, cx| {
                    if let Some(mut bar) = bar {
                        bar.paint(window, cx);
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(ink.row(30.))
        })
    }

    pub fn prompt_bar(
        &self,
        side: usize,
        below: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ink = ink(cx);
        let talk = &self.talks[side];
        let top = talk.list.logical_scroll_top();
        let at = match *talk.rows.get(top.item_ix).or(talk.rows.last())? {
            Row::Head(t) | Row::Group(t, _) | Row::Item(t, _) | Row::Foot(t) => t,
        };
        let turns = &self.conv_at(side).turns;
        let asked = turns.iter().enumerate();
        let mut asked = asked.filter_map(|(t, turn)| Some((t, turn.prompt()?)));
        let first = asked.next()?;
        let many = asked.next();
        let gone = match top.item_ix {
            0 => (top.offset_in_item / self.first_gap(&ink)).min(1.),
            _ => 1.,
        };
        let past = gone > 0.;
        if many.is_none() && !past {
            return None;
        }
        let back = turns[..=at.min(turns.len() - 1)].iter().enumerate().rev();
        let mut back = back.filter_map(|(t, turn)| Some((t, turn.prompt()?)));
        let (turn, text) = back.next().unwrap_or(first);
        let step = |next: bool| {
            let (id, icon, tip) = match next {
                true => ("next-prompt", GIcon::ArrowDown, "Next message"),
                false => ("previous-prompt", GIcon::ArrowUp, "Previous message"),
            };
            Button::new((id, side))
                .ghost()
                .small()
                .w(px(28.))
                .h(ink.row(24.))
                .child(Icon::new(icon).size(px(15.)))
                .tooltip(tip)
                .disabled(if next { !below } else { !past })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    match this.turn_beside(next, true) {
                        Some(turn) => this.act(Act::Jump(turn), window, cx),
                        None if next => this.scroll_end(side, cx),
                        None => this.scroll_row(0),
                    }
                    cx.notify();
                }))
        };
        Some(
            h_flex()
                .size_full()
                .justify_center()
                .px(px(24.))
                .when(many.is_none(), |s| s.opacity(gone))
                .border_b(px(1.))
                .border_color(ink.line)
                .text_size(ink.size(12.5))
                .text_color(ink.mute)
                .child(
                    h_flex()
                        .w_full()
                        .max_w(px(self.prefs.width().1))
                        .gap(px(4.))
                        .child(
                            div()
                                .id(("prompt-bar", side))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .cursor_pointer()
                                .hover(|s| s.text_color(ink.text))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.at = side;
                                    this.act(Act::Jump(turn), window, cx);
                                    cx.notify();
                                }))
                                .child(text),
                        )
                        .child(step(false))
                        .child(step(true)),
                )
                .into_any_element(),
        )
    }
}

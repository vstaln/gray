use super::*;

pub(crate) fn line_glyph(verb: Option<Verb>, title: &str, about: &str, ink: &Ink) -> AnyElement {
    let plain = |icon: GIcon| Icon::new(icon).size(px(14.)).into_any_element();
    let Some(verb) = verb else {
        return plain(GIcon::Plug);
    };
    if matches!(verb, Verb::View | Verb::Edit | Verb::Write | Verb::Delete) {
        return file_badge(about, ink).unwrap_or_else(|| plain(verb_icon(verb)));
    }
    if !matches!(verb, Verb::Named(_)) {
        return plain(verb_icon(verb));
    }
    let named = title.split(' ').next().unwrap_or_default().to_lowercase();
    let logo = |brand| {
        brands::mark(brands::path(brand), 14., ink)
            .text_color(ink.mute)
            .into_any_element()
    };
    if let Some(brand) = brands::server(&named) {
        return logo(brand);
    }
    let known = title.split(' ').find_map(|word| {
        Some(match word.to_lowercase().as_str() {
            "browser" | "web" => GIcon::Globe,
            "chat" | "chats" | "comms" | "session" | "sessions" => GIcon::Message,
            "db" => GIcon::Database,
            "desktop" | "device" => GIcon::Eye,
            "goal" => GIcon::Target,
            "life" => GIcon::Tasks,
            "loop" => GIcon::Refresh,
            "memory" | "skill" | "skills" => GIcon::Book,
            "monitor" | "schedule" => GIcon::Clock,
            "sidekick" | "subagent" | "subagents" => GIcon::Subagents,
            "plugin" | "plugins" | "tool" | "tools" => GIcon::Plug,
            "output" => GIcon::Search,
            "voice" => GIcon::Voice,
            _ => return None,
        })
    });
    if let Some(icon) = known {
        return plain(icon);
    }
    plain(match named.as_str() {
        "mcp" => return logo("mcp"),
        "gray" => return logo("gray"),
        name => match brands::connected(name) {
            Some(brand) => return logo(brand),
            None => verb_icon(verb),
        },
    })
}

impl Gray {
    pub fn row(
        &mut self,
        side: usize,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.talks[side].drawn |= ix + 1 == self.talks[side].rows.len();
        let rows = &self.talks[side].rows;
        let Some(&row) = rows.get(ix) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let previous = ix.checked_sub(1).and_then(|i| rows.get(i)).copied();
        let conv = self.conv_at(side);
        let step = |row: Row| match row {
            Row::Item(t, i) => conv.turns[t].items.get(i).is_some_and(|i| {
                matches!(i.kind, Kind::Thinking(_) | Kind::Tool(_) | Kind::Report(_))
            }),
            Row::Group(..) => true,
            _ => false,
        };
        let user = |row: Row| match row {
            Row::Item(t, i) => conv.turns[t].items[i].asks(),
            _ => false,
        };
        let listed = match row {
            Row::Item(t, i) if conv.turns[t].reported(i) => match previous {
                Some(Row::Group(..)) => true,
                Some(Row::Item(u, j)) => u == t && j + 1 == i && conv.turns[t].reported(j),
                _ => false,
            },
            _ => false,
        };
        let depart = self.departing(conv.key).map(|d| d.row(ix));
        let rise = if ix == 0 { self.tall * 0.6 } else { 8. };
        let gap = match row {
            Row::Foot(_) => 8.,
            _ if listed => 8.,
            _ if user(row) => 40.,
            _ if step(row) && previous.is_some_and(step) => 4.,
            _ if step(row) && matches!(previous, Some(Row::Head(_))) => 6.,
            _ => 16.,
        };
        let grouped = !matches!(row, Row::Group(..))
            && step(row)
            && rows[..=ix]
                .iter()
                .rev()
                .take_while(|r| step(**r))
                .skip(1)
                .any(|r| matches!(r, Row::Group(..)));
        let body = match row {
            Row::Head(t) => self.head(side, t, &ink, cx),
            Row::Group(t, i) => self.group(side, t, i, &ink, cx),
            Row::Item(t, i) => self.item(side, t, i, &ink, cx),
            Row::Foot(t) => self.foot(side, t, &ink, cx),
        };
        let moved = match row {
            Row::Item(t, 0) => conv.turns[t].moved.as_ref(),
            _ => None,
        };
        let body = match moved {
            Some(moved) => {
                let room = (self.span(side) - 40.).min(self.prefs.width().1) - 48.;
                v_flex()
                    .child(switched(moved, room, &ink, cx))
                    .child(body)
                    .into_any_element()
            }
            None => body,
        };
        let shrinking = match row {
            Row::Item(t, i) | Row::Group(t, i) => self.shrinking(side, t, i, &ink),
            _ => false,
        };
        let entering = self.entering(side, row, &ink);
        let toggled = self.toggled.as_ref();
        let unfolding = toggled
            .filter(|t| t.key == self.talks[side].key && t.row == row && t.open)
            .map(|t| t.at);
        let relabeled = match row {
            Row::Head(t) => self.conv_at(side).turns[t].relabeled(),
            _ => None,
        };
        if entering.is_some()
            || shrinking
            || self.turning(side, row, &ink).is_some()
            || motion::eased(unfolding, motion::SOFT, ink.moves).is_some()
            || motion::eased(relabeled, motion::SOFT, ink.moves).is_some()
        {
            window.request_animation_frame();
        }
        div()
            .id(("row", ix))
            .w_full()
            .flex()
            .justify_center()
            .px(px(20.))
            .pt(if ix == 0 {
                self.first_gap(&ink)
            } else {
                ink.gap(gap)
            })
            .when(ix + 1 == rows.len(), |s| {
                let foot = match row {
                    Row::Foot(_) => px(0.),
                    _ if !conv.running => px(0.),
                    _ => ink.gap(8.) + ink.size(24.),
                };
                s.pb(ink.gap(8.) + foot + self.talks[side].slack)
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let here = Some((side, ix));
                if *over || this.pointed == here {
                    this.pointed = here.filter(|_| *over);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(self.prefs.width().1))
                    .min_w_0()
                    .when(grouped, |s| s.pl(px(24.)))
                    .when_some(depart, |s, along| {
                        let shown = if ix == 0 { (along * 2.).min(1.) } else { along };
                        s.relative().top(px(rise * (1. - along))).opacity(shown)
                    })
                    .when_some(entering, |s, (along, from)| {
                        s.relative().top(px(from * (1. - along))).opacity(along)
                    })
                    .children(self.dated(side, ix).map(|day| {
                        div()
                            .pb(ink.gap(16.))
                            .text_center()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child(day)
                    }))
                    .child(body),
            )
            .into_any_element()
    }

    pub fn head(&self, side: usize, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let conv = self.conv_at(side);
        let turn = &conv.turns[t];
        let waiting = turn.running && conv.ask.is_some();
        let steps = self.prefs.steps();
        let open = turn.opened(steps);
        let listed = turn.items.iter().enumerate().any(|(i, item)| {
            let live = match &item.kind {
                Kind::Tool(tool) => !tool.done,
                Kind::Thinking(_) => i + 1 == turn.items.len(),
                _ => false,
            };
            live && self.talks[side].rows.contains(&Row::Item(t, i))
        });
        let silent = turn.silent().filter(|_| !waiting);
        let (said, subject) = match turn.running {
            true if silent.is_some() => {
                let model = self.model_name(conv);
                (format!("Waiting for {model}"), String::new())
            }
            true if listed && !waiting => ("Working".into(), String::new()),
            _ if waiting => ("Waiting for your answer".into(), String::new()),
            true => turn.doing(),
            false => (turn.headline(), String::new()),
        };
        let busy = turn.busy().next().filter(|_| turn.running && !waiting);
        let busy = busy.map(|tool| (tool, model::now().saturating_sub(tool.began)));
        let pause = busy.and_then(|(tool, own)| {
            let set = tool.verb() == Some(Verb::Wait)
                && !listed
                && !subject.is_empty()
                && subject == turn.current().1;
            set.then(|| took(own))
        });
        let carded = turn
            .items
            .iter()
            .position(|item| matches!(&item.kind, Kind::Tool(tool) if !tool.done))
            .is_some_and(|i| {
                self.talks[side].rows.contains(&Row::Item(t, i))
                    && (self.prefs.shows("previews") || self.unfolded(side, t, i))
                    && busy.is_some_and(|(tool, _)| tool.handoff().is_none())
            });
        let printed = match busy {
            Some((tool, own)) if tool.shell() && tool.tail.is_empty() && own >= 10_000 => {
                vec!["No output yet".to_string()]
            }
            Some((tool, _)) if !carded => tool.tail.clone(),
            _ => Vec::new(),
        };
        let shown = motion::eased(turn.relabeled(), motion::SOFT, ink.moves);
        let line = h_flex()
            .id(("head", t))
            .group("head")
            .h(ink.size(24.))
            .min_w_0()
            .gap(px(8.))
            .text_color(match turn.failed {
                true => ink.del,
                false if waiting => ink.warn,
                false => ink.mute,
            })
            .when(turn.running && !waiting, |s| s.child(spinner(ink.mute)))
            .child(
                div()
                    .flex_none()
                    .when_some(shown, |s, along| s.opacity(along))
                    .child(match turn.running && !waiting && ink.moves {
                        true => swept(said, ink),
                        false => said.into_any_element(),
                    }),
            )
            .when(!subject.is_empty() && pause.is_none(), |s| {
                s.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(ink.mono.clone())
                        .text_size(ink.mono_size)
                        .when_some(shown, |s, along| s.opacity(along))
                        .child(subject),
                )
            })
            .when(turn.running && turn.started > 0, |s| {
                let spent = model::now().saturating_sub(turn.started);
                s.child(
                    div()
                        .flex_none()
                        .text_color(ink.mute.opacity(0.7))
                        .child(match busy {
                            _ if pause.is_some() => pause.unwrap_or_default(),
                            Some((_, own)) if !listed && own >= 5000 && spent >= own + 5000 => {
                                format!("{} of {}", took(own), took(spent))
                            }
                            _ => match silent.filter(|quiet| spent >= quiet + 5000) {
                                Some(quiet) => format!("{} of {}", took(quiet), took(spent)),
                                None => took(spent),
                            },
                        }),
                )
            })
            .when(
                !listed && conv.waits() && busy.is_some_and(|(tool, _)| tool.shell()),
                |s| s.child(self.to_background(side, cx)),
            )
            .when(turn.running && !listed && busy.is_some(), |s| {
                s.child(
                    Button::new(("head-live", t))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(GIcon::Columns).text_color(ink.mute))
                        .tooltip("Watch on the side")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.watch(None, window, cx)
                        })),
                )
            })
            .when(!turn.running && turn.foldable(steps), |s| {
                let groups = turn.groups(steps);
                let tally = turn.tally(&groups.concat());
                let tools = turn.items.iter().filter_map(|i| match &i.kind {
                    Kind::Tool(tool) => Some(tool),
                    _ => None,
                });
                let bad = tools.filter(|tool| tool.fault().is_some()).count();
                let said = match turn.only_thought() {
                    true => String::new(),
                    false => tally.said(),
                };
                let (added, removed) = turn
                    .edited
                    .files
                    .iter()
                    .fold((0usize, 0usize), |(a, d), (_, add, del)| (a + add, d + del));
                s.when(!said.is_empty(), |s| {
                    s.child(counted(("tally", t).into(), &tally, ink).pl(px(6.)))
                })
                .when(bad > 0, |s| s.child(faulted(format!("{bad} failed"), ink)))
                .when(!turn.edited.files.is_empty(), |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .pl(px(4.))
                            .gap(px(5.))
                            .text_size(ink.size(12.))
                            .child(div().text_color(ink.add).child(format!("+{added}")))
                            .child(div().text_color(ink.del).child(format!("−{removed}"))),
                    )
                })
                .cursor_pointer()
                .hover(|s| s.text_color(ink.text))
                .child(Self::chevron(
                    open,
                    self.turning(side, Row::Head(t), ink),
                    "head",
                    ink,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle(side, Row::Head(t), cx);
                    this.refocus(window, cx)
                }))
                .when(!open, |s| {
                    let (images, _) = turn.pictured(&turn.groups(steps).concat(), ink.moves);
                    s.flex_1()
                        .children(self.miniatures((side, t, 0), &images, false, ink, cx))
                })
            });
        v_flex()
            .w_full()
            .min_w_0()
            .child(h_flex().w_full().min_w_0().child(line))
            .when(!printed.is_empty(), |s| {
                s.child(
                    v_flex()
                        .pl(px(24.))
                        .pt(px(4.))
                        .min_w_0()
                        .font_family(ink.mono.clone())
                        .text_size(ink.mono_size)
                        .line_height(ink.size(19.))
                        .text_color(ink.mute)
                        .children(printed.into_iter().map(|line| div().truncate().child(line))),
                )
            })
            .into_any_element()
    }

    pub fn group(
        &self,
        side: usize,
        t: usize,
        i: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let turn = &self.conv_at(side).turns[t];
        let steps = self.prefs.steps();
        let group = turn.group(i, steps);
        if group.is_empty() {
            return div().into_any_element();
        }
        let open = turn.spread(&group, steps);
        let tally = turn.tally(&group);
        let spent = turn
            .spent(&group)
            .filter(|_| !turn.running || self.conv_at(side).ask.is_none());
        let reports = !turn.reports(i).is_empty();
        let said = match tally.parts().is_empty() {
            _ if reports => Some(turn.reports_said(&group)),
            true => Some("Working".to_string()),
            false => None,
        };
        let (images, looking) = turn.pictured(&group, ink.moves);
        let small = (!open)
            .then(|| self.miniatures((side, t, i), &images, looking.is_some(), ink, cx))
            .flatten();
        let line = h_flex()
            .id(SharedString::from(format!("group-{t}-{i}")))
            .h(ink.row(26.))
            .min_w_0()
            .gap(px(8.))
            .cursor_pointer()
            .text_color(if open { ink.text } else { ink.mute })
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle(side, Row::Group(t, i), cx);
                this.refocus(window, cx)
            }))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::folding(
                        open,
                        self.turning(side, Row::Group(t, i), ink),
                    )),
            )
            .child(match said {
                Some(said) => div().min_w_0().truncate().child(said).into_any_element(),
                None => {
                    let id = SharedString::from(format!("counts-{t}-{i}"));
                    counted(id.into(), &tally, ink).into_any_element()
                }
            })
            .when(tally.failed > 0, |s| {
                s.child(
                    div()
                        .flex_none()
                        .text_color(ink.del)
                        .child(format!("{} failed", tally.failed)),
                )
            })
            .children(spent.map(|s| timed(s, ink)))
            .children(small);
        v_flex()
            .child(line)
            .when_some(looking.filter(|_| !open), |s, (latest, large)| {
                s.child(self.pictures((side, t, i), latest, large, ink, cx))
            })
            .into_any_element()
    }

    pub fn foot(&self, side: usize, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let turn = &self.conv_at(side).turns[t];
        let answer = turn.answer();
        let changed = turn.changed();
        let rows = &self.talks[side].rows;
        let pointed = self
            .pointed
            .filter(|p| p.0 == side)
            .and_then(|p| rows.get(p.1))
            .is_some_and(|row| match *row {
                Row::Head(on) | Row::Foot(on) | Row::Group(on, _) => on == t,
                Row::Item(on, i) => {
                    let item = &self.conv_at(side).turns[on].items[i];
                    on == t && !item.asks()
                }
            });
        let conv = self.conv_at(side);
        let last = t + 1 == conv.turns.len();
        let again = last && !conv.running && self.subagent(conv).is_none();
        let card = self.edited_card(side, t, ink, cx);
        let starred = conv.bookmarks.contains(&turn.started);
        let more = self
            .message_menu(side, format!("more-{side}-{t}"), &answer, ink, cx)
            .map(|menu| div().when(!last && !pointed, |s| s.invisible()).child(menu));
        let line = h_flex()
            .h(ink.size(24.))
            .ml(px(-6.))
            .gap(px(4.))
            .text_color(ink.mute)
            .when(changed > 0 && turn.edited.files.is_empty(), |s| {
                let files = if changed == 1 { "file" } else { "files" };
                s.child(
                    Button::new(("changed", t))
                        .ghost()
                        .xsmall()
                        .disabled(side != 0)
                        .child(
                            div()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(format!("{changed} {files} changed")),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.pane_view.pane != Some("changes") {
                                this.act(Act::Pane("changes"), window, cx)
                            }
                        })),
                )
            })
            .when(!answer.is_empty(), |s| {
                s.child(
                    div().when(!last && !pointed, |s| s.invisible()).child(
                        Button::new(("copy", t))
                            .ghost()
                            .xsmall()
                            .child(Icon::new(GIcon::Copy).size(px(14.)).text_color(ink.mute))
                            .tooltip("Copy")
                            .on_click(move |_, _, cx| flash::copy(answer.clone(), cx)),
                    ),
                )
            })
            .when(self.prefs.shows("bookmark"), |s| {
                s.child({
                    div()
                        .when(!starred && !last && !pointed, |s| s.invisible())
                        .child(
                            Button::new(("bookmark", t))
                                .ghost()
                                .xsmall()
                                .child(
                                    Icon::new(if starred {
                                        GIcon::StarFill
                                    } else {
                                        GIcon::Star
                                    })
                                    .size(px(14.))
                                    .text_color(ink.mute),
                                )
                                .tooltip(if starred {
                                    "Remove bookmark"
                                } else {
                                    "Bookmark turn"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_bookmark(side, t, window, cx)
                                })),
                        )
                })
            })
            .when(again && turn.broke(), |s| {
                let target = (conv.key, turn.started);
                s.child(
                    Button::new(("retry-model", t))
                        .ghost()
                        .xsmall()
                        .label("Retry with another model")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.act(Act::Pick(Kinds::Models), window, cx);
                            if let Some(picker) = &mut this.picking.picker {
                                picker.retry_turn = Some(target);
                            }
                        })),
                )
            })
            .when(again, |s| {
                s.child(
                    Button::new(("retry", t))
                        .ghost()
                        .xsmall()
                        .child(Icon::new(GIcon::Refresh).size(px(14.)).text_color(ink.mute))
                        .tooltip("Try again")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.at = side;
                            this.act(Act::Slash("retry".into()), window, cx)
                        })),
                )
            })
            .children(more)
            .child(self.page_reply(side, t, ink, cx));
        v_flex()
            .gap(px(8.))
            .children(card)
            .child(line)
            .into_any_element()
    }

    pub fn item(
        &self,
        side: usize,
        t: usize,
        i: usize,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conv = self.conv_at(side);
        let item: &Item = &conv.turns[t].items[i];
        let id = |what: &str| {
            let session = conv.session.as_deref().unwrap_or("new");
            SharedString::from(format!("{what}-{session}-{t}-{i}"))
        };
        match &item.kind {
            Kind::User { text, files } => {
                let prompt = Prompt::new(text.clone(), files.clone());
                let tools = self.reuses(side, (t, i), prompt, ink, cx);
                let lit = self.find_lit(side, (t, i), text, ink);
                let shown = (!files.is_empty())
                    .then(|| self.sent(format!("sent-{side}-{t}-{i}"), files, ink, cx));
                self.asked(side, id("asked"), text, shown, Some(tools), lit, ink, cx)
                    .into_any_element()
            }
            Kind::Text(text) => {
                let offer = match conv.turns.get(t + 1) {
                    _ if self.find.is_some() || !self.prefs.shows("answer_buttons") => None,
                    None => self.offer(side),
                    Some(next) => conv.turns[t].offer().filter(|offer| next.took(offer)),
                };
                let offer = offer.filter(|offer| offer.item == i);
                let text = offer.as_ref().map_or(text, |offer| &offer.asked);
                let time = self.timed(side, t, i).map(|time| {
                    div()
                        .flex_none()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(time)
                });
                div()
                    .flex()
                    .gap(px(16.))
                    .text_size(ink.size(16.))
                    .line_height(ink.size(27.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(reply(id("text"), text, &conv.cwd, cx)),
                    )
                    .children(time)
                    .into_any_element()
            }
            Kind::Compacted(shrunk) => {
                let open = self.unfolded(side, t, i);
                let opens = !shrunk.summary.is_empty();
                let line = || div().flex_1().h(px(1.)).bg(ink.line);
                v_flex()
                    .py(px(8.))
                    .child(
                        h_flex()
                            .id(id("compacted"))
                            .group("compacted")
                            .h(ink.row(26.))
                            .gap(px(12.))
                            .text_size(ink.size(13.))
                            .text_color(ink.mute)
                            .child(line())
                            .child(
                                h_flex()
                                    .flex_none()
                                    .gap(px(8.))
                                    .child(div().text_color(ink.text).child(
                                        match shrunk.after > 0. {
                                            true => "Context compacted",
                                            false => "Continued from a short note",
                                        },
                                    ))
                                    .when(shrunk.before > 0. && shrunk.after > 0., |s| {
                                        s.child(format!(
                                            "{} to {}",
                                            tokens(shrunk.before),
                                            tokens(shrunk.after)
                                        ))
                                    })
                                    .when(opens, |s| {
                                        s.child(Self::chevron(
                                            open,
                                            self.turning(side, Row::Item(t, i), ink),
                                            "compacted",
                                            ink,
                                        ))
                                    }),
                            )
                            .child(line())
                            .when(opens, |s| {
                                s.cursor_pointer().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.toggle(side, Row::Item(t, i), cx);
                                        this.refocus(window, cx)
                                    },
                                ))
                            }),
                    )
                    .when(open && opens, |s| {
                        let summary = div()
                            .pt(px(8.))
                            .text_size(ink.size(14.))
                            .line_height(ink.size(23.))
                            .text_color(ink.mute)
                            .child(markdown(id("summary"), &shrunk.summary, cx));
                        s.child(self.dropped(side, Row::Item(t, i), summary, ink))
                    })
                    .into_any_element()
            }
            Kind::Card(spec) => crate::chat::command_ui::card_view(spec, ink).into_any_element(),
            Kind::Fresh => ruled("New conversation", ink),
            Kind::Goal(note) => {
                let line = || div().flex_1().min_w(px(12.)).h(px(1.)).bg(ink.line);
                let (title, goal) = (note.title.clone(), note.id.clone());
                h_flex()
                    .id(id("goal"))
                    .w_full()
                    .min_w_0()
                    .py(px(8.))
                    .gap(px(12.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.open_goal(&title, &goal, window, cx)
                    }))
                    .child(line())
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap(px(8.))
                            .child(Icon::new(GIcon::Chart).size(px(14.)).flex_none())
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(ink.text)
                                    .child("Continuing goal"),
                            )
                            .when(!note.title.is_empty(), |s| {
                                s.child(div().min_w_0().truncate().child(note.title.clone()))
                            })
                            .when_some(note.count, |s, (done, total)| {
                                s.child(div().flex_none().child(format!("{done} of {total}")))
                            }),
                    )
                    .child(line())
                    .into_any_element()
            }
            Kind::Relay {
                from,
                name,
                text,
                files,
            } => {
                let chat = self.sessions.iter().find(|s| s.id == *from);
                let title = chat.map(|s| &s.title).or(name.as_ref()).unwrap_or(from);
                let title = match title.char_indices().nth(40) {
                    Some((cut, _)) if !self.unfolded(side, t, i) => {
                        format!("{}…", title[..cut].trim_end())
                    }
                    _ => title.to_string(),
                };
                let source = name.as_ref().map(|_| from.clone());
                let soft = ink.text.blend(ink.mute.opacity(0.5));
                let detail = v_flex()
                    .px(px(14.))
                    .pt(px(10.))
                    .pb(px(14.))
                    .gap(px(12.))
                    .text_size(ink.size(14.))
                    .line_height(ink.size(22.))
                    .child(prose(id("relay"), text, soft, None, cx))
                    .when(!files.is_empty(), |s| {
                        let name = format!("told-{side}-{t}-{i}");
                        s.child(self.sent(name, files, ink, cx))
                    })
                    .when_some(source, |s, source| {
                        s.child(
                            h_flex().child(
                                Button::new(id("source"))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(GIcon::ArrowUp).text_color(ink.mute))
                                    .label("Open chat")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.at = side;
                                        this.act(Act::Open(source.clone()), window, cx)
                                    })),
                            ),
                        )
                    })
                    .into_any_element();
                let glyph = Icon::new(GIcon::Message).size(px(14.)).into_any_element();
                let said = first_line(text);
                self.step(
                    (side, t, i),
                    glyph,
                    format!("Message from {title}").into_any_element(),
                    said,
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Report(report) => {
                let color = if report.failed && !report.stopped() {
                    ink.del
                } else {
                    ink.mute
                };
                let (icon, name) = match report.event {
                    true => (GIcon::SquareTerminal, report.name.clone()),
                    false => (GIcon::Bot, format!("Subagent {}", report.name)),
                };
                let glyph = Icon::new(icon).size(px(14.)).text_color(color);
                let turn = &conv.turns[t];
                let mut note = String::new();
                if report.stopped() {
                    if !turn.all_like(i, Report::stopped) {
                        note.push_str(", stopped");
                    }
                } else if report.failed
                    && !report.event
                    && !turn.all_like(i, |r| r.failed && !r.stopped())
                {
                    note.push_str(", failed");
                }
                if report.took > 0 {
                    note = format!("{note}, {}", took(report.took));
                }
                let title = h_flex()
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().child(note));
                let soft = ink.text.blend(ink.mute.opacity(0.5));
                let detail = v_flex()
                    .map(|s| match report.event {
                        true => s
                            .pl(px(24.))
                            .pt(px(8.))
                            .text_size(ink.size(15.))
                            .line_height(ink.size(24.))
                            .child(verbatim(id("report"), "", &report.text, cx)),
                        false => s
                            .px(px(14.))
                            .pt(px(10.))
                            .pb(px(14.))
                            .text_size(ink.size(14.))
                            .line_height(ink.size(22.))
                            .child(prose(id("report"), &report.text, soft, None, cx)),
                    })
                    .gap(px(12.))
                    .when(!report.files.is_empty(), |s| {
                        s.child(self.sent(format!("report-{side}-{t}-{i}"), &report.files, ink, cx))
                    })
                    .into_any_element();
                let glyph = glyph.into_any_element();
                let summary = report.summary.clone();
                self.step(
                    (side, t, i),
                    glyph,
                    title.into_any_element(),
                    summary,
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Notice { text, .. } if crate::models::limits::parse(text).is_some() => {
                if !self.prefs.limits_shown() {
                    div().into_any_element()
                } else {
                    match crate::models::limits::parse(text) {
                        Some(limit) => self.limit_card(side, t, i, &limit, ink, cx),
                        None => div().into_any_element(),
                    }
                }
            }
            Kind::Notice { level, text } if text.starts_with(HEADS_UP) => {
                let color = match level {
                    Level::Info => ink.warn,
                    Level::Warn | Level::Error => ink.del,
                };
                let said = text.trim_start_matches(HEADS_UP);
                let mut said = said.trim_start_matches([',', ' ']).to_string();
                if let Some(first) = said.get(..1).map(str::to_uppercase) {
                    said.replace_range(..1, &first);
                }
                h_flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(ink.size(13.))
                    .line_height(ink.size(20.))
                    .text_color(ink.mute)
                    .child(
                        div()
                            .size(px(16.))
                            .mt(px(3.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(GIcon::Clock).size(px(14.)).text_color(color)),
                    )
                    .child(div().min_w_0().flex_1().child(said))
                    .child(
                        Button::new(id("limits"))
                            .ghost()
                            .xsmall()
                            .label("See limits")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_limits(side, cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            Kind::Notice {
                level: Level::Info,
                text,
            } if text.starts_with(CARD) => {
                card(id("card").into(), text, ink, cx).into_any_element()
            }
            Kind::Notice { text, .. } if text.contains("\n  Run /models to switch") => {
                let mut lines = text.lines().map(str::trim);
                let title = lines.next().unwrap_or_default();
                let about = lines.next().unwrap_or_default().to_string();
                v_flex()
                    .gap(px(4.))
                    .items_start()
                    .child(
                        div()
                            .text_color(ink.del)
                            .child(title.trim_start_matches(['\u{2717}', ' ']).to_string()),
                    )
                    .child(div().text_color(ink.mute).child(about))
                    .child(
                        Button::new(("switch-model", t))
                            .small()
                            .label("Change model")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.at = side;
                                this.act(Act::Pick(Kinds::Models), window, cx)
                            })),
                    )
                    .into_any_element()
            }
            Kind::Notice { text, .. } if model::is_resume(text) => ruled(text.clone(), ink),
            Kind::Notice { text, .. } if text.starts_with(CACHE_MISS) => {
                let lit = self.find_lit(side, (t, i), text, ink);
                let line = || div().flex_1().min_w(px(12.)).h(px(1.)).bg(ink.line);
                h_flex()
                    .w_full()
                    .py(px(8.))
                    .gap(px(12.))
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(line())
                    .child(
                        div().min_w_0().child(
                            SelectableText::new(id("notice"), text.clone())
                                .highlights(lit)
                                .selection_color(cx.theme().selection),
                        ),
                    )
                    .child(line())
                    .into_any_element()
            }
            Kind::Notice { level, text } => div()
                .text_size(ink.size(14.))
                .line_height(ink.size(22.))
                .text_color(match level {
                    Level::Error => ink.del,
                    Level::Warn => ink.warn,
                    Level::Info => ink.text,
                })
                .child(if *level == Level::Info && text.contains('\n') {
                    crate::chat::command_ui::notice_card(id("notice"), text, ink).into_any_element()
                } else {
                    let lit = self.find_lit(side, (t, i), text, ink);
                    div()
                        .child(
                            SelectableText::new(id("notice"), text.clone())
                                .highlights(lit)
                                .selection_color(cx.theme().selection),
                        )
                        .into_any_element()
                })
                .into_any_element(),
            Kind::Thinking(text) => {
                let live = conv.turns[t].running && i + 1 == conv.turns[t].items.len();
                let glyph = Icon::new(GIcon::Effort).size(px(14.)).into_any_element();
                let title = if live { "Thinking" } else { "Thought" }.into_any_element();
                let thought = div()
                    .text_size(ink.size(14.))
                    .line_height(ink.size(22.))
                    .child(prose(id("think"), text, ink.mute, None, cx));
                if conv.turns[t].only_thought() && !conv.turns[t].running {
                    return thought.into_any_element();
                }
                let detail = thought.pl(px(24.)).pt(px(4.)).into_any_element();
                self.step(
                    (side, t, i),
                    glyph,
                    title,
                    String::new(),
                    Vec::new(),
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Tool(tool) => {
                let asking = !tool.done && conv.ask.is_some();
                let glyph = if tool.failed {
                    Icon::new(GIcon::CircleX)
                        .size(px(14.))
                        .text_color(ink.del)
                        .into_any_element()
                } else if tool.done || asking || conv.turns[t].running {
                    match tool_brand(tool) {
                        Some(brand) => brands::mark(brands::path(brand), 14., ink)
                            .text_color(ink.mute)
                            .into_any_element(),
                        None => Icon::new(tool_icon(tool)).size(px(14.)).into_any_element(),
                    }
                } else {
                    spinner(ink.mute).into_any_element()
                };
                if let Some(handoff) = tool.handoff() {
                    return self.handed((side, t, i), tool, handoff, ink, cx);
                }
                let subject = tool.subject();
                let shell = tool.shell();
                let inline_diff = (!tool.failed)
                    .then(|| crate::agents::watch::inline_patch(tool))
                    .flatten();
                let live_tail = (!tool.done && !tool.tail.is_empty()).then(|| tool.tail.join("\n"));
                let input = if inline_diff.is_some() && !shell {
                    String::new()
                } else {
                    tool.told()
                };
                let output = match (&inline_diff, &live_tail) {
                    (Some(patch), _) => patch.as_str(),
                    (None, Some(tail)) if tool.said().is_empty() => tail.as_str(),
                    _ => tool.said(),
                };
                let whole = conv.turns[t].items[i].whole;
                let (asked, said) = (
                    opening(&input),
                    if inline_diff.is_some() {
                        starting(output, OUTPUT_ROWS)
                    } else if live_tail.is_some() && tool.said().is_empty() {
                        ending(output)
                    } else {
                        shown(tool)
                    },
                );
                let clipped = asked.len() < input.len() || said.len() < output.len();
                let (asked, said) = match whole {
                    true => (input.as_str(), output),
                    false => (asked, said),
                };
                let titled = tool.verb().is_none()
                    && !input.contains('\n')
                    && input.chars().count() <= TITLED;
                let asks = !(asked.trim().is_empty() || titled && !output.is_empty());
                let language = if shell { "bash" } else { "" };
                let lines = if asks { input.lines().count() } else { 0 } + output.lines().count();
                let copied = self
                    .unfolded(side, t, i)
                    .then(|| match output.is_empty() {
                        true if shell => subject.clone(),
                        true => input.clone(),
                        false => output.to_string(),
                    })
                    .filter(|text| !text.is_empty());
                let detail = div()
                    .id(id("detail"))
                    .group("card")
                    .relative()
                    .my(px(4.))
                    .border(ink.edge)
                    .border_color(ink.line)
                    .rounded(ink.round)
                    .bg(ink.code)
                    .text_color(ink.text)
                    .when(asks, |s| {
                        s.child(div().px(px(14.)).py(px(10.)).child(verbatim(
                            id("command"),
                            language,
                            asked,
                            cx,
                        )))
                    })
                    .when(!said.is_empty(), |s| {
                        s.child(
                            div()
                                .when(asks, |s| s.border_t_1().border_color(ink.line))
                                .child(if inline_diff.is_some() {
                                    diff_view(said, ink).into_any_element()
                                } else {
                                    div()
                                        .px(px(14.))
                                        .py(px(10.))
                                        .child(verbatim(id("output"), tool.language(), said, cx))
                                        .into_any_element()
                                }),
                        )
                    })
                    .when_some(tool.exit.clone(), |s, exit| {
                        s.child(
                            div()
                                .px(px(14.))
                                .pb(px(10.))
                                .font_family(ink.mono.clone())
                                .text_size(ink.mono_size)
                                .text_color(ink.del)
                                .child(exit),
                        )
                    })
                    .when(clipped, |s| {
                        s.child(
                            div()
                                .id(id("whole"))
                                .px(px(14.))
                                .py(px(7.))
                                .border_t_1()
                                .border_color(ink.line)
                                .cursor_pointer()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .hover(|s| s.text_color(ink.text))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_whole(side, t, i, cx);
                                    this.refocus(window, cx)
                                }))
                                .child(match (whole, lines) {
                                    (true, _) => "Show less".to_string(),
                                    (false, 0..=2) => "Show all".to_string(),
                                    (false, lines) => format!("Show all {lines} lines"),
                                }),
                        )
                    })
                    .when_some(copied, |s, text| {
                        s.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .rounded(ink.round)
                                .bg(ink.code)
                                .invisible()
                                .group_hover("card", |s| s.visible())
                                .child(
                                    Button::new(id("copy-card"))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(GIcon::Copy).text_color(ink.mute))
                                        .tooltip("Copy")
                                        .on_click(move |_, _, cx| flash::copy(text.clone(), cx)),
                                ),
                        )
                    });
                let detail = crate::chat::quote::selectable(detail, side, cx).into_any_element();
                let mut lines = tool.lines(self.prefs.steps().hidden).into_iter();
                let (first_verb, title, about) = lines.next().unwrap_or_default();
                let glyph = match first_verb {
                    Some(_) if !tool.failed && (tool.done || asking) => {
                        line_glyph(first_verb, &title, &about, ink)
                    }
                    _ => glyph,
                };
                let last = lines.len();
                let more = lines.enumerate().map(|(n, (verb, title, about))| {
                    let fault = tool.fault().filter(|_| n + 1 == last);
                    let sub_glyph = line_glyph(verb, &title, &about, ink);
                    h_flex()
                        .h(ink.row(26.))
                        .min_w_0()
                        .gap(px(8.))
                        .child(
                            div()
                                .size(px(16.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(sub_glyph),
                        )
                        .child(div().flex_none().child(title))
                        .when(!about.is_empty(), |s| {
                            s.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(ink.mono.clone())
                                    .text_size(ink.mono_size)
                                    .child(about),
                            )
                        })
                        .children(fault.map(|f| faulted(f, ink)))
                        .into_any_element()
                });
                let mut under: Vec<AnyElement> = Vec::new();
                if self.prefs.shows("previews") && !self.unfolded(side, t, i) {
                    let seen: Vec<String> = if !tool.done && !tool.tail.is_empty() {
                        tool.tail.iter().rev().take(3).rev().cloned().collect()
                    } else {
                        tool.glimpse()
                    };
                    if !seen.is_empty() {
                        let seen = seen.into_iter().map(|line| div().truncate().child(line));
                        under.push(
                            v_flex()
                                .ml(px(24.))
                                .mb(px(6.))
                                .min_w_0()
                                .font_family(ink.mono.clone())
                                .text_size(ink.mono_size)
                                .line_height(ink.size(19.))
                                .text_color(ink.mute)
                                .children(seen)
                                .into_any_element(),
                        );
                    }
                }
                under.extend(more);
                let title = title.into_any_element();
                let step = self.step((side, t, i), glyph, title, about, under, detail, ink, cx);
                let large = match self.unfolded(side, t, i) {
                    true => Some(1.),
                    false => conv.turns[t].looking(i, ink.moves),
                };
                match large.filter(|_| !tool.images.is_empty()) {
                    Some(large) => v_flex()
                        .child(step)
                        .child(self.pictures((side, t, i), &tool.images, large, ink, cx))
                        .into_any_element(),
                    None => step,
                }
            }
        }
    }

    pub fn handed(
        &self,
        (side, t, i): (usize, usize, usize),
        tool: &Tool,
        handoff: crate::chat::shell::Handoff,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = |what: &str| SharedString::from(format!("{what}-{side}-{t}-{i}"));
        let glyph = match (tool.done, tool.failed) {
            (_, true) => Icon::new(GIcon::CircleX)
                .size(px(14.))
                .text_color(ink.del)
                .into_any_element(),
            (true, _) => Icon::new(GIcon::Subagents).size(px(14.)).into_any_element(),
            _ => spinner(ink.mute).into_any_element(),
        };
        let title = match handoff.name.as_str() {
            "" | "sidekick" => "Sidekick".to_string(),
            name => format!("Sidekick {name}"),
        };
        let part = |label: &'static str, text: AnyElement| {
            v_flex()
                .min_w_0()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(label),
                )
                .child(text)
        };
        let soft = ink.text.blend(ink.mute.opacity(0.5));
        let report = tool.said().trim();
        let answer = match tool.failed {
            true => ("Failed", ink.del),
            false => ("Report", ink.text),
        };
        let detail = v_flex()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(14.))
            .gap(px(14.))
            .text_size(ink.size(14.))
            .line_height(ink.size(22.))
            .child(part(
                "Brief",
                prose(id("brief"), &handoff.brief, soft, None, cx).into_any_element(),
            ))
            .when(!report.is_empty(), |s| {
                let said = prose(id("answer"), report, answer.1, None, cx);
                s.child(part(answer.0, said.into_any_element()))
            })
            .into_any_element();
        let summary = first_line(&handoff.brief);
        self.step(
            (side, t, i),
            glyph,
            title.into_any_element(),
            summary,
            Vec::new(),
            detail,
            ink,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &self,
        (side, t, i): (usize, usize, usize),
        glyph: AnyElement,
        title: AnyElement,
        summary: String,
        under: Vec<AnyElement>,
        detail: AnyElement,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.unfolded(side, t, i);
        let conv = self.conv_at(side);
        let turn = &conv.turns[t];
        let kind = &turn.items[i].kind;
        let active_step = matches!(kind, Kind::Tool(tool) if !tool.done);
        let waiting = active_step && conv.ask.is_some();
        let timed_below = turn.running
            && matches!(kind, Kind::Tool(tool)
                if !tool.done && tool.began < turn.started + 5000);
        let spent = turn
            .spent(&[i])
            .filter(|s| !waiting && !timed_below && *s != summary);
        let spoken = matches!(kind, Kind::Relay { .. });
        let boxed = spoken
            || matches!(kind, Kind::Report(report) if !report.event)
            || matches!(kind, Kind::Tool(tool) if tool.handoff().is_some());
        let summary = if open && spoken {
            String::new()
        } else {
            summary
        };
        let lit = self.find_title(side, (t, i), &summary, ink);
        let fault = match kind {
            Kind::Tool(tool) if tool.lines(self.prefs.steps().hidden).len() == 1 => tool.fault(),
            _ => None,
        };
        let beside = match kind {
            Kind::Tool(tool) if crate::agents::watch::opens(tool) => {
                let (key, id) = (conv.key, tool.id.clone());
                Some(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover("step", |s| s.visible())
                        .child(
                            Button::new(SharedString::from(format!("beside-{side}-{t}-{i}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(GIcon::Columns).text_color(ink.mute))
                                .tooltip("Open on the side")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.at = side;
                                    this.open_step(key, id.clone(), window, cx)
                                })),
                        ),
                )
            }
            _ => None,
        };
        let small = match kind {
            Kind::Tool(tool) if !open => {
                let looking = turn.looking(i, ink.moves).is_some();
                self.miniatures((side, t, i), &tool.images, looking, ink, cx)
            }
            _ => None,
        };
        v_flex()
            .when(boxed, |s| {
                s.rounded(ink.round)
                    .border(ink.edge)
                    .border_color(ink.line)
                    .bg(ink.frame)
            })
            .child(
                h_flex()
                    .id(SharedString::from(format!("step-{t}-{i}")))
                    .group("step")
                    .h(ink.row(if boxed { 32. } else { 26. }))
                    .when(boxed, |s| {
                        s.px(px(12.))
                            .text_size(ink.size(13.))
                            .when(open, |s| s.border_b_1().border_color(ink.line))
                    })
                    .min_w_0()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text_color(if open { ink.text } else { ink.mute })
                    .hover(|s| s.text_color(ink.text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(side, Row::Item(t, i), cx);
                        this.refocus(window, cx)
                    }))
                    .child(
                        div()
                            .size(px(16.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(glyph),
                    )
                    .child(
                        div()
                            .map(|s| match boxed && !spoken {
                                true => s.min_w_0(),
                                false => s.flex_none(),
                            })
                            .when(active_step, |s| s.text_color(ink.text))
                            .child(title),
                    )
                    .when(!summary.is_empty(), |s| {
                        s.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .map(|s| match spoken {
                                    true => s.text_color(ink.mute),
                                    false => {
                                        s.font_family(ink.mono.clone()).text_size(ink.mono_size)
                                    }
                                })
                                .child(match active_step && !waiting && lit.is_empty() {
                                    true => swept(summary.to_string(), ink),
                                    false => StyledText::new(summary)
                                        .with_highlights(lit)
                                        .into_any_element(),
                                }),
                        )
                    })
                    .children(fault.map(|f| faulted(f, ink)))
                    .children(spent.map(|s| timed(s, ink)))
                    .when(
                        conv.waits()
                            && !waiting
                            && matches!(kind, Kind::Tool(tool) if !tool.done && tool.shell()),
                        |s| s.child(self.to_background(side, cx)),
                    )
                    .child(Self::chevron(
                        open,
                        self.turning(side, Row::Item(t, i), ink),
                        "step",
                        ink,
                    ))
                    .children(beside)
                    .children(small),
            )
            .when(!under.is_empty(), |s| {
                s.child(
                    v_flex()
                        .id(SharedString::from(format!("under-{t}-{i}")))
                        .min_w_0()
                        .cursor_pointer()
                        .text_color(if open { ink.text } else { ink.mute })
                        .hover(|s| s.text_color(ink.text))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle(side, Row::Item(t, i), cx);
                            this.refocus(window, cx)
                        }))
                        .children(under),
                )
            })
            .when(open, |s| {
                s.child(self.dropped(side, Row::Item(t, i), detail, ink))
            })
            .into_any_element()
    }
}

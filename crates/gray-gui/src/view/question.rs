use super::*;

impl Gray {
    pub fn question(&self, key: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let ask = self.known(key)?.ask.as_ref()?;
        let question = ask.question();
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let multi = question["multi"] == true;
        let typing = ask.open() || question["no_other"] != true;
        let mut asked = text_of(question, "question");
        let mut detail = text_of(question, "detail");
        if ask.approval()
            && let Some((title, target)) = asked.clone().split_once('\n')
        {
            let here = self.known(key)?.cwd.display().to_string();
            detail = match detail.ends_with(&format!(": {here}")) {
                true => target.to_string(),
                false => format!("{target}\n\n{detail}"),
            };
            asked = match question["editable"] == true {
                true => "Run this command?".to_string(),
                false => title.to_string(),
            };
        }
        let plain = options
            .iter()
            .all(|o| text_of(o, "description").is_empty() && text_of(o, "label").len() < 60);
        let warning = text_of(question, "warning");
        let count = ask.questions.len();
        let mut body = v_flex()
            .id(("ask", key))
            .track_focus(&ask.focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                this.ask_key(key, ev, window, cx)
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .w_full()
            .gap(px(12.))
            .when(count > 1, |s| {
                s.child(
                    h_flex()
                        .h(ink.size(22.))
                        .justify_between()
                        .text_size(ink.size(13.))
                        .text_color(ink.mute)
                        .child(format!("Question {} of {count}", ask.at + 1))
                        .when(ask.at > 0, |s| {
                            s.child(
                                Button::new(("ask-back", key))
                                    .ghost()
                                    .xsmall()
                                    .label("Back")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.ask_back(key, window, cx)
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .text_size(ink.size(18.))
                    .line_height(ink.size(27.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(asked),
            );
        if !detail.is_empty() {
            body = body.child(
                div()
                    .id(("ask-detail", key))
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .rounded(ink.round)
                    .bg(ink.frame)
                    .p(px(12.))
                    .child(verbatim(
                        SharedString::from(format!("ask-{key}-{}", ask.id)),
                        "",
                        &detail,
                        cx,
                    )),
            );
        }
        if !warning.is_empty() {
            body = body.child(
                div()
                    .id(("ask-warning", key))
                    .rounded(ink.round)
                    .px(px(12.))
                    .py(px(6.))
                    .text_color(ink.warn)
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("\u{26a0} {warning}")),
            );
        }
        let mut list = if plain {
            h_flex().flex_wrap().gap(px(8.))
        } else {
            v_flex().gap(px(4.))
        };
        let scoped = !multi
            && options
                .get(ask.cursor)
                .and_then(|o| o["scopes"].as_array())
                .is_some_and(|s| !s.is_empty());
        for (i, option) in options.iter().enumerate() {
            let label = text_of(option, "label");
            let about = text_of(option, "description");
            let on = ask.picked.contains(&label);
            let choice = label.clone();
            let scopes: Vec<String> = option["scopes"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            list = list.child(
                h_flex()
                    .id(("option", i))
                    .min_h(ink.row(34.))
                    .px(px(12.))
                    .py(px(5.))
                    .gap(px(10.))
                    .when(!scopes.is_empty(), |s| s.justify_between())
                    .rounded(ink.round)
                    .cursor_pointer()
                    .bg(if i == ask.cursor {
                        ink.pick.blend(ink.text.opacity(0.07))
                    } else {
                        ink.frame
                    })
                    .hover(|s| s.bg(ink.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_answer(key, &choice, window, cx)
                    }))
                    .when(multi, |s| {
                        s.child(
                            div()
                                .size(px(14.))
                                .flex_none()
                                .border_1()
                                .border_color(if on { ink.text } else { ink.mute })
                                .bg(if on { ink.text } else { ink.page })
                                .when(on, |s| {
                                    s.child(
                                        Icon::new(GIcon::Check).size(px(12.)).text_color(ink.page),
                                    )
                                }),
                        )
                    })
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(label)
                            .when(!about.is_empty(), |s| {
                                s.child(div().text_color(ink.mute).child(about))
                            }),
                    )
                    .when(!scopes.is_empty(), |s| {
                        let at = ask
                            .scope
                            .get(ask.at)
                            .and_then(|row| row.get(i))
                            .copied()
                            .unwrap_or(0)
                            .min(scopes.len() - 1);
                        let bar: String = (0..scopes.len())
                            .map(|k| if k == at { '\u{25a0}' } else { '\u{25a1}' })
                            .collect();
                        s.child(
                            h_flex()
                                .flex_none()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    Button::new(("scope-prev", i))
                                        .ghost()
                                        .xsmall()
                                        .label("\u{2190}")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.shift_scope(key, -1, window, cx)
                                        })),
                                )
                                .child(div().text_color(ink.mute).child(bar))
                                .child(
                                    Button::new(("scope-next", i))
                                        .ghost()
                                        .xsmall()
                                        .label("\u{2192}")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.shift_scope(key, 1, window, cx)
                                        })),
                                )
                                .child(div().text_color(ink.text).child(scopes[at].clone())),
                        )
                    }),
            );
        }
        let hint = match (scoped, ask.approval()) {
            (true, _) => "\u{2190} \u{2192} change scope \u{b7} Esc declines and stops the turn",
            (false, true) => "Esc declines and stops the turn",
            _ => "",
        };
        let ready = !ask.reply.read(cx).value().trim().is_empty() || !ask.picked.is_empty();
        let send = Button::new(("answer", key))
            .flex_none()
            .size(px(32.))
            .p_0()
            .border_0()
            .rounded(ink.round)
            .child(pressable(GIcon::ArrowUp, ready, &ink))
            .accessibility_label("Answer")
            .disabled(!ready)
            .on_click(cx.listener(move |this, _, window, cx| this.answer(key, None, window, cx)));
        Some(
            body.when(!options.is_empty(), |s| s.child(list))
                .when(!hint.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child(hint),
                    )
                })
                .when(typing, |s| {
                    s.child(
                        h_flex()
                            .h(ink.row(40.))
                            .pr(px(6.))
                            .rounded(ink.round)
                            .bg(ink.frame)
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&ask.reply)
                                        .appearance(false)
                                        .text_size(ink.size(14.))
                                        .aria_label("Your answer"),
                                ),
                            )
                            .child(send),
                    )
                })
                .when(!typing && multi, |s| {
                    s.child(
                        h_flex().justify_end().child(
                            Button::new(("answer-all", key))
                                .primary()
                                .label("Answer")
                                .disabled(!ready)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.answer(key, None, window, cx)
                                })),
                        ),
                    )
                })
                .into_any_element(),
        )
    }

    pub fn offer(&self, side: usize) -> Option<Offer> {
        if !self.prefs.shows("answer_buttons") {
            return None;
        }
        let conv = self.conv_at(side);
        if conv.running || conv.loading || conv.ask.is_some() || !conv.queued.is_empty() {
            return None;
        }
        if conv.answered() {
            return None;
        }
        conv.turns.last()?.offer()
    }

    pub fn suggest_first(&self, side: usize) -> bool {
        side == 0
            && !self.sign_in.starting
            && self.sessions.is_empty()
            && self.talks[side].rows.is_empty()
            && self.conv_at(side).blank()
    }

    pub fn suggestions(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let ideas = [
            "Explain what is in this folder",
            "Find and fix a bug in this project",
            "Make a small web page and open it",
        ];
        h_flex()
            .flex_wrap()
            .gap(px(8.))
            .children(ideas.into_iter().enumerate().map(|(i, idea)| {
                h_flex()
                    .id(("idea", side * 10 + i))
                    .min_h(ink.row(30.))
                    .px(px(12.))
                    .py(px(5.))
                    .rounded(ink.round)
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.frame)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .text_size(ink.size(13.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.at = side;
                        this.fill(idea, window, cx);
                    }))
                    .child(idea)
            }))
    }

    pub fn answers_card(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let offer = self.offer(side)?;
        let count = offer.questions.len();
        let (at, picked) = self.conv_at(side).answering();
        let at = at.min(count - 1);
        let current = &offer.questions[at];
        let told = match count {
            1 => "Pick an answer".to_string(),
            _ => format!("Question {} of {count}", at + 1),
        };
        let quiet = |id: &'static str, label: &'static str| {
            Button::new((id, side))
                .ghost()
                .xsmall()
                .label(label)
                .text_color(ink.mute)
        };
        let rows = current.choices.iter().enumerate().map(|(i, raw)| {
            let (label, recommended) = crate::chat::model::option_parts(raw);
            let label = label.to_string();
            let choice = label.clone();
            let on = picked == Some(label.as_str());
            h_flex()
                .id(SharedString::from(format!("choice-{side}-{at}-{i}")))
                .w_full()
                .items_start()
                .min_h(ink.row(34.))
                .px(px(10.))
                .py(px(7.))
                .gap(px(8.))
                .rounded(ink.round)
                .cursor_pointer()
                .bg(if on { ink.pick } else { ink.frame })
                .when(!on, |s| s.hover(|s| s.bg(ink.hover)))
                .text_size(ink.size(14.))
                .line_height(ink.size(20.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_answer(side, &choice, window, cx)
                }))
                .child(
                    div()
                        .flex_none()
                        .w(ink.size(16.))
                        .text_color(ink.mute)
                        .child((i + 1).to_string()),
                )
                .child(div().flex_1().min_w_0().text_color(ink.text).child(label))
                .when(recommended, |s| {
                    s.child(
                        div()
                            .flex_none()
                            .text_size(ink.size(12.5))
                            .text_color(ink.mute)
                            .child("Recommended"),
                    )
                })
                .when(on, |s| {
                    s.child(
                        h_flex()
                            .flex_none()
                            .h(ink.size(20.))
                            .child(Icon::new(GIcon::Check).size(px(14.)).text_color(ink.text)),
                    )
                })
        });
        let rows = v_flex()
            .id(SharedString::from(format!("choices-{side}-{at}")))
            .w_full()
            .gap(px(3.))
            .max_h(px((self.tall * 0.4).max(160.)))
            .overflow_y_scroll()
            .children(rows);
        Some(
            v_flex()
                .w_full()
                .px(px(16.))
                .pt(px(10.))
                .pb(px(14.))
                .gap(px(8.))
                .border_b_1()
                .border_color(ink.line)
                .child(
                    h_flex()
                        .min_h(ink.row(24.))
                        .gap(px(2.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(ink.size(12.5))
                                .text_color(ink.mute)
                                .child(told),
                        )
                        .when(at > 0, |s| {
                            s.child(quiet("answer-back", "Back").on_click(cx.listener(
                                move |this, _, window, cx| this.answer_back(side, window, cx),
                            )))
                        })
                        .when(count > 1, |s| {
                            s.child(quiet("answer-skip", "Skip").on_click(cx.listener(
                                move |this, _, window, cx| this.skip_answer(side, window, cx),
                            )))
                        })
                        .child(
                            Button::new(("answer-close", side))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(GIcon::Close).text_color(ink.mute))
                                .tooltip("Close and write a normal message")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.close_answers(side, window, cx)
                                })),
                        ),
                )
                .when(count > 1, |s| {
                    s.child(
                        div()
                            .text_size(ink.size(15.))
                            .line_height(ink.size(22.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink.text)
                            .child(current.prompt.clone()),
                    )
                })
                .child(rows),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn asked(
        &self,
        side: usize,
        id: SharedString,
        text: &str,
        shown: Option<Div>,
        tools: Option<Div>,
        lit: Vec<(Range<usize>, HighlightStyle)>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let words = SelectableText::new(id.clone(), text.to_string())
            .highlights(lit)
            .selection_color(cx.theme().selection);
        let headline = self.prefs.headline();
        let body = match headline {
            true => headlined(text, words, ink),
            false => bubble(words, ink),
        };
        let body = crate::chat::quote::selectable(body.id(id), side, cx);
        v_flex()
            .group("asked")
            .w_full()
            .gap(px(8.))
            .when_some(shown, |s, shown| {
                s.child(shown.when(!headline, |s| s.justify_end()))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .gap(px(8.))
                    .when(!headline, |s| s.flex_row_reverse())
                    .when(!text.is_empty(), |s| s.child(body))
                    .children(tools),
            )
    }

    pub fn reuses(
        &self,
        side: usize,
        (t, i): (usize, usize),
        prompt: Prompt,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |name: &'static str, icon| {
            Button::new(SharedString::from(format!("{name}-{t}-{i}")))
                .ghost()
                .xsmall()
                .child(Icon::new(icon).size(px(14.)).text_color(ink.mute))
                .tooltip(name)
        };
        let undoable = self.undoable(&prompt.text);
        let text = prompt.text.clone();
        let more = self.message_menu(side, format!("more-{side}-{t}-{i}"), &text, ink, cx);
        h_flex()
            .flex_none()
            .invisible()
            .group_hover("asked", |s| s.visible())
            .when(!text.is_empty(), |s| {
                s.child(
                    button("Copy", GIcon::Copy)
                        .on_click(move |_, _, cx| flash::copy(text.clone(), cx)),
                )
            })
            .child(button("Edit", GIcon::Compose).on_click(cx.listener(
                move |this, _, window, cx| {
                    let prompt = Prompt::new(prompt.text.clone(), prompt.files.clone());
                    this.reuse(side, prompt, window, cx)
                },
            )))
            .when(undoable, |s| {
                s.child(button("Undo to here", GIcon::Undo).on_click(
                    cx.listener(move |this, _, window, cx| this.undo_to(side, (t, i), window, cx)),
                ))
            })
            .children(more)
    }

    pub fn fold(open: bool) -> Icon {
        Icon::new(if open {
            GIcon::ChevronDown
        } else {
            GIcon::ChevronRight
        })
        .size(px(13.))
    }

    pub fn folding(open: bool, turning: Option<f32>) -> Icon {
        let icon = Self::fold(open);
        let Some(along) = turning else {
            return icon;
        };
        let side = if open { -1. } else { 1. };
        let left = side * std::f32::consts::FRAC_PI_2 * (1. - along);
        icon.transform(Transformation::rotate(radians(left)))
    }

    pub fn turning(&self, side: usize, row: Row, ink: &Ink) -> Option<f32> {
        let key = self.talks[side].key;
        let toggled = self.toggled.as_ref();
        let at = toggled.filter(|t| t.key == key && t.row == row)?.at;
        motion::eased(Some(at), motion::QUICK, ink.moves)
    }

    pub fn dropped(&self, side: usize, row: Row, detail: impl IntoElement, ink: &Ink) -> Div {
        let key = self.talks[side].key;
        let toggled = self.toggled.as_ref();
        let at = toggled
            .filter(|t| t.key == key && t.row == row && t.open)
            .map(|t| t.at);
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .when_some(motion::eased(at, motion::SOFT, ink.moves), |s, along| {
                s.top(px(-6. * (1. - along))).opacity(along)
            })
            .child(detail)
    }

    pub fn entering(&self, side: usize, row: Row, ink: &Ink) -> Option<(f32, f32)> {
        if self.intro_active() {
            return None;
        }
        let conv = self.conv_at(side);
        if self.departing(conv.key).is_some() {
            return None;
        }
        let toggled = self.toggled.as_ref().filter(|t| t.key == conv.key);
        let revealed = toggled.filter(|t| t.shown.contains(&row)).map(|t| t.at);
        if let Some(along) = motion::eased(revealed, motion::SOFT, ink.moves) {
            return Some((along, -6.));
        }
        let Row::Item(t, i) = row else {
            return None;
        };
        let item = conv.turns.get(t)?.items.get(i)?;
        let arrives = matches!(
            item.kind,
            Kind::User { .. }
                | Kind::Relay { .. }
                | Kind::Report(_)
                | Kind::Text(_)
                | Kind::Thinking(_)
                | Kind::Tool(_)
        );
        let born = item.born.filter(|_| arrives);
        motion::eased(born, motion::SOFT, ink.moves).map(|along| (along, 8.))
    }

    pub fn chevron(open: bool, turning: Option<f32>, group: &'static str, ink: &Ink) -> Div {
        let bright = ink.text;
        div()
            .flex_none()
            .text_color(ink.mute)
            .group_hover(group, move |s| s.text_color(bright))
            .child(Self::folding(open, turning))
    }

    pub fn pictures(
        &self,
        (side, t, i): (usize, usize, usize),
        images: &[Picture],
        large: f32,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let full = 12. + lens::height(images, ink);
        self.thumbnails(format!("seen-{side}-{t}-{i}"), images.to_vec(), ink, cx)
            .pl(px(24.))
            .pt(px(4.))
            .pb(px(8.))
            .when(large < 1., |s| {
                s.max_h(px(full * large)).overflow_hidden().opacity(large)
            })
    }

    /// Whether the large pictures of this row still have to go.
    pub fn shrinking(&self, side: usize, t: usize, i: usize, ink: &Ink) -> bool {
        let turn = &self.conv_at(side).turns[t];
        let waits = |i: usize| {
            turn.looking(i, ink.moves).is_some() && !(turn.running && i + 1 == turn.items.len())
        };
        waits(i) || turn.group(i, self.prefs.steps()).into_iter().any(waits)
    }

    pub fn sent(&self, name: String, files: &[PathBuf], ink: &Ink, cx: &mut Context<Self>) -> Div {
        self.thumbnails(name, lens::sized(files), ink, cx)
    }

    pub fn to_background(&self, side: usize, cx: &mut Context<Self>) -> Button {
        Button::new(("background", side))
            .ghost()
            .xsmall()
            .label("Run in background")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.at = side;
                this.act(Act::Background, window, cx)
            }))
    }
}

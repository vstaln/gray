use super::*;

impl GrayApp {
    pub(super) fn timeline_empty(&self) -> bool {
        match self
            .active_thread
            .as_ref()
            .and_then(|id| self.store.state.thread(id))
        {
            Some(th) => th.items.is_empty() && !self.turns.contains_key(&th.id),
            None => true,
        }
    }

    fn render_workbench(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let state = &self.store.state;
        let thread = self.active_thread.as_ref().and_then(|id| state.thread(id));
        let project = thread
            .and_then(|th| state.project(&th.project_id))
            .or_else(|| {
                self.active_project
                    .as_ref()
                    .and_then(|id| state.project(id))
            });
        let width = f32::from(window.viewport_size().width);
        let compact = (self.panes.len() > 1 && !self.zoomed)
            || width < 920.
            || (self.panel.is_some() && width < 1280.);
        let intro = self
            .home_intro_at
            .is_some_and(|at| at.elapsed() < Duration::from_millis(motion::HOME_INTRO_MS));
        let size = if compact { 32. } else { 68. };
        let mark = svg()
            .path("icons/gray-logo.svg")
            .size(px(size))
            .flex_none()
            .text_color(t.primary);
        let title = div()
            .min_w_0()
            .truncate()
            .text_color(t.foreground)
            .font_family("Ancizar Serif")
            .text_size(px(if compact { 29. } else { 54. }))
            .line_height(px(if compact { 36. } else { 64. }))
            .child(project.map_or_else(|| "Gray".to_string(), |p| p.name.clone()));
        let mark = if intro {
            motion::grow_in(mark, "home-intro-mark", size * 0.72, size, 400).into_any_element()
        } else {
            mark.into_any_element()
        };
        let title = if intro {
            motion::fade_in_after(title, "home-intro-greeting", 80, 310).into_any_element()
        } else {
            title.into_any_element()
        };
        let masthead = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_3()
            .pb(px(if compact { 12. } else { 22. }))
            .border_b_1()
            .border_color(t.border)
            .child(div().flex_1().min_w_0().overflow_hidden().child(title))
            .child(
                div()
                    .size(px(size))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark),
            );
        let action = |id: &'static str,
                      icon: GIcon,
                      label: &'static str,
                      key: Option<String>,
                      primary: bool| {
            h_flex()
                .id(id)
                .h(px(if compact { 32. } else { 38. }))
                .px(px(if compact { 8. } else { 13. }))
                .gap_2()
                .min_w_0()
                .items_center()
                .text_size(px(13.))
                .cursor_pointer()
                .when(primary, |s| {
                    s.bg(t.primary)
                        .text_color(t.primary_foreground)
                        .hover(|s| s.bg(t.primary_hover))
                        .active(|s| s.bg(t.primary_active))
                })
                .when(!primary, |s| {
                    s.border_1()
                        .border_color(t.border)
                        .text_color(t.foreground)
                        .hover(|s| s.bg(t.list_hover).border_color(t.muted_foreground))
                        .active(|s| s.bg(t.foreground.opacity(0.1)))
                })
                .child(Icon::new(icon).size(px(15.)))
                .child(div().min_w_0().truncate().child(label))
                .when_some(key.filter(|_| !compact), |s, hint| {
                    s.child(
                        div()
                            .ml_1()
                            .font_family(t.mono_font_family.clone())
                            .text_size(px(11.))
                            .text_color(if primary {
                                t.primary_foreground
                            } else {
                                t.muted_foreground
                            })
                            .child(hint),
                    )
                })
        };
        let mut actions = h_flex().w_full().min_w_0().flex_wrap().gap_2().mt(px(14.));
        if project.is_some() {
            actions = actions
                .child(
                    action(
                        "bench-files",
                        GIcon::File,
                        "Find file",
                        key_hint(&FilePicker, cx),
                        false,
                    )
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.open_palette(PaletteMode::Files, "", w, cx)
                    })),
                )
                .child(
                    action(
                        "bench-search",
                        GIcon::Search,
                        "Find thread",
                        key_hint(&SearchThreads, cx),
                        false,
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::SearchThreads, w, cx))),
                );
        }
        let shortcut = if project.is_none() {
            key_hint(&NewThread, cx)
        } else {
            None
        };
        actions = actions.child(
            action(
                "bench-open",
                GIcon::FolderOpen,
                "Open folder",
                shortcut,
                project.is_none(),
            )
            .on_click(cx.listener(|this, _, w, cx| this.pick_project_folder(w, cx))),
        );
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .max_w(px(896.))
            .mx_auto()
            .px(px(if compact { 12. } else { 16. }))
            .pt(px(if compact { 16. } else { 42. }))
            .pb_4()
            .child(masthead)
            .child(actions);
        let section = |label: &'static str| {
            div()
                .mt(px(if compact { 20. } else { 34. }))
                .pb_2()
                .border_b_1()
                .border_color(t.border)
                .text_size(px(11.))
                .font_family(t.mono_font_family.clone())
                .text_color(t.muted_foreground)
                .child(label)
        };
        let row = |id: String, icon: GIcon, name: String, tip: String| {
            h_flex()
                .id(SharedString::from(id))
                .w_full()
                .min_w_0()
                .flex_none()
                .h(px(if compact { 36. } else { 44. }))
                .gap(px(10.))
                .px_2()
                .items_center()
                .border_b_1()
                .border_color(t.border)
                .text_size(px(13.5))
                .text_color(t.foreground)
                .cursor_pointer()
                .hover(|s| s.bg(t.list_hover))
                .active(|s| s.bg(t.foreground.opacity(0.1)))
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .child(Icon::new(icon).size(px(15.)).text_color(t.muted_foreground))
                .child(div().flex_1().min_w_0().truncate().child(name))
        };
        let limit = if compact { 3 } else { 5 };
        let mut recent: Vec<&crate::store::Thread> = Vec::with_capacity(limit + 1);
        if let Some(p) = project {
            let timestamp = now();
            for th in state.threads.iter().filter(|th| {
                th.project_id == p.id
                    && !th.archived
                    && !th.items.is_empty()
                    && th.snoozed_until <= timestamp
                    && Some(&th.id) != self.active_thread.as_ref()
            }) {
                let index = recent.partition_point(|r| r.updated_at >= th.updated_at);
                if index < limit {
                    recent.insert(index, th);
                    recent.truncate(limit);
                }
            }
        }
        if !recent.is_empty() {
            content = content.child(section("RECENT THREADS"));
            for th in recent {
                let id = th.id.clone();
                let waiting = self.input_needed(&id);
                let status = waiting.map(str::to_string).unwrap_or_else(|| {
                    if self.turns.contains_key(&id) {
                        "Running".to_string()
                    } else {
                        relative(th.updated_at)
                    }
                });
                let icon = if waiting.is_some() {
                    GIcon::TriangleAlert
                } else if th.pinned {
                    GIcon::Star
                } else {
                    GIcon::SquareTerminal
                };
                content = content.child(
                    row(
                        format!("bench-thread-{id}"),
                        icon,
                        th.title.clone(),
                        th.title.clone(),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(t.mono_font_family.clone())
                            .text_size(px(11.))
                            .text_color(if waiting.is_some() && t.mode.is_dark() {
                                t.warning
                            } else {
                                t.muted_foreground
                            })
                            .child(status),
                    )
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.run(Cmd::Thread(id.clone()), w, cx)),
                    ),
                );
            }
        } else {
            let mut folders = state
                .projects
                .iter()
                .rev()
                .filter(|p| project.is_none_or(|current| p.id != current.id))
                .take(limit)
                .peekable();
            if folders.peek().is_some() {
                content = content.child(section(if project.is_some() {
                    "OTHER PROJECTS"
                } else {
                    "PROJECTS"
                }));
            }
            for p in folders {
                let id = p.id.clone();
                content =
                    content.child(
                        row(
                            format!("bench-folder-{id}"),
                            GIcon::Folder,
                            p.name.clone(),
                            p.path.clone(),
                        )
                        .child(
                            Icon::new(GIcon::ChevronRight)
                                .size(px(14.))
                                .text_color(t.muted_foreground),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.run(Cmd::Project(id.clone()), w, cx)
                        })),
                    );
            }
        }
        div()
            .id("workbench")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_y_scroll()
            .when(
                self.active_project.is_none() && self.active_thread.is_none(),
                |s| s.track_focus(&self.composer.read(cx).focus_handle(cx)),
            )
            .child(content)
            .into_any_element()
    }

    fn render_progress(
        &self,
        thread: &crate::store::Thread,
        turn: &ActiveTurn,
        t: &Theme,
    ) -> AnyElement {
        let row = h_flex()
            .min_w_0()
            .w_full()
            .gap_2()
            .items_center()
            .text_size(px(12.5))
            .text_color(t.muted_foreground);
        if let Some(reason) = self.input_needed(&thread.id) {
            return row
                .text_color(if t.mode.is_dark() {
                    t.warning
                } else {
                    t.foreground
                })
                .child(Icon::new(GIcon::TriangleAlert).size(px(14.)))
                .child(reason)
                .into_any_element();
        }
        if self.pending_ask(&thread.id).is_some() {
            return row
                .child(motion::typing_dots(t))
                .child("Sending answer")
                .into_any_element();
        }
        let elapsed = turn.started.elapsed().as_secs() as i64;
        let row = if let Some(Item::Activity { kind, label, .. }) = thread.items.last()
            && kind == "tool"
            && !label.is_empty()
            && turn.text.is_empty()
        {
            row.child(motion::churner(t)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.foreground)
                    .font_family(t.mono_font_family.clone())
                    .child(label.clone()),
            )
        } else if !turn.text.is_empty() {
            row.child(motion::typing_dots(t)).child("Responding")
        } else if !turn.thinking.is_empty() {
            row.child(motion::typing_dots(t))
                .child(motion::breathe(div().child("Thinking"), "think-pulse"))
        } else {
            row.child(motion::churner(t))
                .child(motion::shimmer_label("churn-label", "Working", t))
        };
        row.child(motion::flap("churn-elapsed", &fmt_elapsed(elapsed), t))
            .into_any_element()
    }

    pub(super) fn render_timeline(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let thread = self
            .active_thread
            .as_ref()
            .and_then(|id| self.store.state.thread(id));
        let base = {
            let mut b = self.rise_base.borrow_mut();
            match (thread, b.as_ref()) {
                (Some(th), Some((id, n))) if *id == th.id => *n,
                (Some(th), _) => {
                    *b = Some((th.id.clone(), th.items.len()));
                    th.items.len()
                }
                (None, _) => {
                    *b = None;
                    usize::MAX
                }
            }
        };
        if self.timeline_empty() {
            return self.render_workbench(window, cx);
        }
        let thread = thread.unwrap();
        let mut col = v_flex()
            .id("timeline-items")
            .track_scroll(&self.items_scroll)
            .w_full()
            .max_w(px(896.))
            .mx_auto()
            .px_4()
            .pt(px(20.))
            .pb(px(28.))
            .gap(px(14.));
        let running = self.turns.contains_key(&thread.id);
        for row in timeline_rows(&thread.items) {
            col = col.child(match row {
                Row::Item(ix) => {
                    let item = &thread.items[ix];
                    let assistant =
                        matches!(item, Item::Message { role, .. } if *role != Role::User);
                    let new = ix >= base && !assistant;
                    let fresh = new && now() - item_at(item) <= motion::FRESH_MS;
                    rise(render_item(item, &t, fresh), item, new)
                }
                Row::Group(r) => self.render_group(&thread.items, r, running, base, &t, cx),
            });
        }
        if let Some(turn) = self.turns.get(&thread.id) {
            col = col.child(
                v_flex()
                    .gap_2()
                    .child(self.render_progress(thread, turn, &t))
                    .when(!turn.text.is_empty(), |s| {
                        s.child(
                            TextView::markdown("streaming", turn.text.clone())
                                .font_family("Plus Jakarta Sans")
                                .motion(motion::word_fade())
                                .selectable(true),
                        )
                    }),
            );
        }
        let bg = t.background;
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("timeline")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(col),
            )
            .when(!self.follow, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(48.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(bg.opacity(0.), 0.),
                            linear_color_stop(bg, 1.),
                        )),
                )
                .child(
                    h_flex()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(14.))
                        .justify_center()
                        .child(motion::enter(
                            h_flex()
                                .id("jump-latest")
                                .h(px(28.))
                                .px(px(11.))
                                .gap(px(6.))
                                .cursor_pointer()
                                .bg(t.popover)
                                .border_1()
                                .border_color(float_border(&t))
                                .text_size(px(12.))
                                .text_color(t.foreground.opacity(0.75))
                                .hover(|s| s.bg(t.secondary_hover))
                                .active(|s| s.bg(t.foreground.opacity(0.10)))
                                .child(Icon::new(GIcon::ArrowDown).size(px(13.)))
                                .child("Jump to latest")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.follow = true;
                                    this.scroll.scroll_to_bottom();
                                    cx.notify();
                                })),
                            "jump-latest-in",
                            motion::CARD_MS,
                            -6.,
                            motion::ease_out(),
                        )),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_group(
        &self,
        items: &[Item],
        r: std::ops::Range<usize>,
        running: bool,
        base: usize,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let g = group_info(items, &r, running);
        let toggled = self.group_open.get(&g.id).copied();
        let open = toggled.unwrap_or(g.live);
        let ink = t.foreground;
        let color = if g.err {
            t.danger.opacity(0.85)
        } else {
            ink.opacity(0.55)
        };
        let label = if g.live {
            div()
                .text_color(t.foreground)
                .child("Activity")
                .into_any_element()
        } else {
            motion::decode(
                SharedString::from(format!("grp-done-{}", g.id)),
                &g.label(),
                motion::RISE_MS,
            )
            .into_any_element()
        };
        let gid = g.id.clone();
        let header = h_flex()
            .id(SharedString::from(format!("{}-head", g.id)))
            .gap(px(6.))
            .py(px(2.))
            .cursor_pointer()
            .text_size(px(12.5))
            .text_color(color)
            .hover(|s| s.text_color(if g.err { t.danger } else { ink.opacity(0.8) }))
            .active(|s| s.bg(t.foreground.opacity(0.10)))
            .child(
                Icon::new(if open {
                    GIcon::ChevronDown
                } else {
                    GIcon::ChevronRight
                })
                .size(px(14.)),
            )
            .when(g.err, |h| h.child(Icon::new(GIcon::CircleX).size(px(13.))))
            .child(label)
            .child(div().text_color(ink.opacity(faint(t, 0.32))).child(format!(
                "· {} {}",
                g.steps,
                if g.steps == 1 { "step" } else { "steps" }
            )))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.group_open.insert(gid.clone(), !open);
                cx.notify();
            }));
        let header = rise(header.into_any_element(), &items[r.start], r.start >= base);
        let group = Collapsible::new()
            .open(open)
            .motion_id(SharedString::from(g.id))
            .child(header);
        let untouched_history = !open && toggled.is_none() && r.end < base;
        if untouched_history && !cx.reduce_motion() {
            return group.into_any_element();
        }
        let mut body = v_flex().gap(px(4.)).ml(px(6.)).mt(px(4.)).pl(px(13.));
        for ix in r {
            body = body.child(rise(
                render_item(&items[ix], t, false),
                &items[ix],
                ix >= base,
            ));
        }
        group.content(body).into_any_element()
    }
}

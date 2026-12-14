use super::*;

impl GrayApp {
    pub(super) fn render_plugins(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let label = |s: &str| {
            div()
                .text_xs()
                .font_family(t.mono_font_family.clone())
                .text_color(t.muted_foreground)
                .child(s.to_uppercase())
        };
        let badge = |s: &str| {
            div()
                .px_1p5()
                .py_0p5()
                .bg(t.primary.opacity(0.1))
                .text_color(t.primary)
                .text_xs()
                .font_family(t.mono_font_family.clone())
                .child(s.to_uppercase())
        };
        let mut col = v_flex()
            .id("plugins-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .gap_3();
        col = col.child(label(&format!("Marketplace · {}", self.hub.len())));
        if let Some(e) = &self.hub_error {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(t.danger)
                    .child(format!("Could not load {}: {e}", plugins::hub_url())),
            );
        } else if self.hub.is_empty() {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .child("Loading catalog"),
            );
        }
        for h in &self.hub {
            let installed = self.installed.iter().any(|p| p.name == h.name);
            let busy = self.plugin_busy.as_deref() == Some(h.name.as_str());
            let name = h.name.clone();
            col = col.child(
                v_flex()
                    .gap_2()
                    .p_4()
                    .bg(hsla(0., 0., 0., 1.))
                    .hover(|s| s.bg(t.foreground.opacity(0.08)))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .font_family(t.mono_font_family.clone())
                                    .font_semibold()
                                    .child(h.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.muted_foreground)
                                    .child(format!("v{}", h.version)),
                            )
                            .when(h.official, |s| s.child(badge("official")))
                            .when(h.verified, |s| s.child(badge("verified")))
                            .when(h.kind != "plugin", |s| s.child(badge(&h.kind)))
                            .child(div().flex_1())
                            .child(if installed {
                                Button::new(SharedString::from(format!("hub-installed-{}", h.name)))
                                    .xsmall()
                                    .ghost()
                                    .label("Installed")
                                    .icon(GIcon::Check)
                            } else {
                                Button::new(SharedString::from(format!("hub-install-{}", h.name)))
                                    .xsmall()
                                    .primary()
                                    .label(if busy { "Installing" } else { "Install" })
                                    .loading(busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.run(Cmd::PluginInstall(name.clone()), w, cx)
                                    }))
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .child(h.description.clone()),
                    )
                    .when(!h.author.is_empty(), |s| {
                        s.child(label(&format!("by {}", h.author)))
                    }),
            );
        }
        col = col.child(
            div()
                .mt_2()
                .child(label(&format!("Installed · {}", self.installed.len()))),
        );
        if self.installed.is_empty() {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .child("No plugins installed"),
            );
        }
        for p in &self.installed {
            let (n1, n2, on) = (p.name.clone(), p.name.clone(), p.enabled);
            col = col.child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(t.popover)
                    .child(
                        div()
                            .font_family(t.mono_font_family.clone())
                            .text_sm()
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.muted_foreground)
                            .child(p.version.clone()),
                    )
                    .when(!on, |s| s.child(badge("disabled")))
                    .child(div().flex_1())
                    .child(
                        Button::new(SharedString::from(format!("plugin-toggle-{}", p.name)))
                            .xsmall()
                            .ghost()
                            .label(if on { "Disable" } else { "Enable" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.run(Cmd::PluginEnable(n1.clone(), !on), w, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("plugin-remove-{}", p.name)))
                            .xsmall()
                            .ghost()
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.run(Cmd::PluginRemove(n2.clone()), w, cx)
                            })),
                    ),
            );
        }
        col
    }

    pub(super) fn input_needed(&self, tid: &str) -> Option<&'static str> {
        if let Some(ask) = self.pending_ask(tid) {
            return ask.request.is_none().then_some("Needs answer");
        }
        self.turns
            .get(tid)?
            .approval
            .as_ref()
            .map(|_| "Needs approval")
    }

    pub(super) fn render_attention(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let timestamp = now();
        let mut pending: Vec<_> = self
            .turns
            .keys()
            .chain(
                self.engines
                    .keys()
                    .filter(|id| !self.turns.contains_key(*id)),
            )
            .filter_map(|id| {
                let reason = self.input_needed(id)?;
                let th = self.store.state.thread(id)?;
                if th.archived
                    || th.snoozed_until > timestamp
                    || Some(id) == self.active_thread.as_ref()
                    || (Some(&th.project_id) == self.active_project.as_ref()
                        && !self.show_archived
                        && (compact || !self.projects_collapsed))
                {
                    return None;
                }
                let project = self.store.state.project(&th.project_id)?;
                Some((th, project, reason))
            })
            .collect();
        if pending.is_empty() {
            return div().into_any_element();
        }
        pending.sort_by(|(a, _, _), (b, _, _)| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let t = cx.theme().clone();
        let ink = if t.mode.is_dark() {
            t.warning
        } else {
            t.foreground
        };
        let mut list = v_flex()
            .id("attention")
            .flex_none()
            .min_w_0()
            .max_h(px(132.))
            .overflow_y_scroll()
            .mx_2()
            .mt_2()
            .border_t_1()
            .border_color(t.sidebar_border);
        for (th, project, reason) in pending {
            let id = th.id.clone();
            let tip = SharedString::from(format!("{} · {} · {reason}", project.name, th.title));
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("attention-{id}")))
                    .flex_none()
                    .min_w_0()
                    .w_full()
                    .h(px(if compact { 34. } else { 44. }))
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.list_hover))
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .when(compact, |s| s.justify_center())
                    .when(!compact, |s| s.px_1())
                    .child(
                        Icon::new(GIcon::TriangleAlert)
                            .size(px(15.))
                            .text_color(ink),
                    )
                    .when(!compact, |s| {
                        s.child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(ink)
                                        .child(format!("{reason} · {}", project.name)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(t.sidebar_foreground)
                                        .child(th.title.clone()),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.input_needed(&id).is_none() {
                            return;
                        }
                        let cmd = if this.pane_showing(&id).is_some() {
                            Cmd::Thread(id.clone())
                        } else {
                            Cmd::OpenMessage(id.clone(), None)
                        };
                        this.run(cmd, w, cx);
                    })),
            );
        }
        list.into_any_element()
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let has_project = self.active_project.is_some();
        let icon_btn = |id: &'static str, icon: GIcon, tip: &'static str| {
            div()
                .id(id)
                .size(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.muted_foreground)
                .cursor_pointer()
                .hover(|s| s.bg(t.list_hover).text_color(t.foreground))
                .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                .child(Icon::new(icon).size(px(14.)))
        };
        let mut list = v_flex()
            .id("sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .gap_0p5();
        if !self.projects_collapsed {
            for p in &self.store.state.projects {
                let pid = p.id.clone();
                let active_project = Some(&p.id) == self.active_project.as_ref();
                let path = SharedString::from(p.path.clone());
                list = list.child(
                    h_flex()
                        .id(SharedString::from(format!("project-{}", p.id)))
                        .flex_none()
                        .h(px(30.))
                        .px(px(8.))
                        .gap(px(7.))
                        .text_size(px(13.))
                        .font_medium()
                        .text_color(if active_project {
                            t.foreground
                        } else {
                            t.muted_foreground
                        })
                        .cursor_pointer()
                        .hover(|s| s.bg(t.list_hover).text_color(t.foreground))
                        .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run(Cmd::Project(pid.clone()), window, cx)
                        }))
                        .child(
                            Icon::new(if active_project {
                                GIcon::FolderOpen
                            } else {
                                GIcon::Folder
                            })
                            .size(px(14.)),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(p.name.clone())),
                );
                if !active_project {
                    continue;
                }
                let timestamp = now();
                let mut threads = self.store.state.threads_for(&p.id, self.show_archived);
                threads.retain(|th| self.show_archived || th.snoozed_until <= timestamp);
                if threads.is_empty() {
                    list = list.child(
                        div()
                            .pl(px(29.))
                            .py(px(4.))
                            .text_size(px(12.))
                            .text_color(t.muted_foreground)
                            .child(if self.show_archived {
                                "No archived threads"
                            } else {
                                "No threads yet"
                            }),
                    );
                }
                for th in threads {
                    let id = th.id.clone();
                    let title = SharedString::from(th.title.clone());
                    let active = Some(&th.id) == self.active_thread.as_ref();
                    let waiting = self.input_needed(&th.id);
                    let slot = if waiting.is_some() {
                        Some(
                            Icon::new(GIcon::TriangleAlert)
                                .xsmall()
                                .text_color(if t.mode.is_dark() {
                                    t.warning
                                } else {
                                    t.foreground
                                })
                                .into_any_element(),
                        )
                    } else if self.turns.contains_key(&th.id) {
                        Some(
                            motion::braille_spinner(
                                SharedString::from(format!("thread-spin-{}", th.id)),
                                &t,
                            )
                            .into_any_element(),
                        )
                    } else if th.last_status == "error" {
                        Some(
                            Icon::new(GIcon::CircleX)
                                .xsmall()
                                .text_color(t.danger)
                                .into_any_element(),
                        )
                    } else if !active && self.done_unseen.contains(&th.id) {
                        Some(
                            Icon::new(GIcon::Check)
                                .xsmall()
                                .text_color(t.success)
                                .into_any_element(),
                        )
                    } else {
                        None
                    };
                    let tip = match waiting {
                        Some(reason) => SharedString::from(format!("{} · {reason}", th.title)),
                        None => title.clone(),
                    };
                    list = list.child(
                        h_flex()
                            .id(SharedString::from(format!("thread-{}", th.id)))
                            .flex_none()
                            .ml(px(14.))
                            .border_l_2()
                            .border_color(if active {
                                t.list_active_border
                            } else {
                                t.sidebar_border
                            })
                            .pl(px(13.))
                            .pr(px(7.))
                            .py(px(6.))
                            .gap(px(5.))
                            .text_size(px(12.5))
                            .text_color(t.sidebar_foreground.opacity(0.88))
                            .cursor_pointer()
                            .when(active, |s| {
                                s.bg(t.list_active).text_color(t.foreground).font_medium()
                            })
                            .hover(|s| s.bg(t.list_hover).text_color(t.foreground))
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run(Cmd::Thread(id.clone()), window, cx)
                            }))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(title))
                                    .when_some(waiting, |s, reason| {
                                        s.child(
                                            div()
                                                .whitespace_normal()
                                                .font_family(t.mono_font_family.clone())
                                                .text_size(px(11.))
                                                .text_color(if t.mode.is_dark() {
                                                    t.warning
                                                } else {
                                                    t.foreground
                                                })
                                                .child(reason),
                                        )
                                    }),
                            )
                            .when(th.pinned, |s| {
                                s.child(Icon::new(GIcon::Star).xsmall().text_color(t.warning))
                            })
                            .map(|s| match slot {
                                Some(status) => s.child(status),
                                None => s.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.))
                                        .font_family(t.mono_font_family.clone())
                                        .text_color(t.muted_foreground)
                                        .child(relative(th.updated_at)),
                                ),
                            }),
                    );
                }
            }
        }
        let nav = |id: &'static str,
                   icon: GIcon,
                   label: &'static str,
                   selected: bool,
                   cmd: Cmd,
                   cx: &mut Context<Self>| {
            h_flex()
                .id(id)
                .mx_2()
                .px(px(8.))
                .flex_none()
                .h(px(30.))
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(t.sidebar_foreground)
                .cursor_pointer()
                .when(selected, |s| s.bg(t.list_active).font_medium())
                .hover(|s| s.bg(t.list_hover).text_color(t.foreground))
                .on_click(cx.listener(move |this, _, window, cx| this.run(cmd.clone(), window, cx)))
                .child(Icon::new(icon).size(px(14.)).text_color(if selected {
                    t.foreground
                } else {
                    t.muted_foreground
                }))
                .child(div().min_w_0().flex_1().truncate().child(label))
                .when(selected, |s| {
                    s.child(Icon::new(GIcon::ChevronRight).xsmall())
                })
        };
        v_flex()
            .w_full()
            .h_full()
            .flex_none()
            .bg(t.sidebar)
            .child(
                h_flex()
                    .h(px(44.))
                    .flex_none()
                    .pl(px(12.))
                    .pr(px(8.))
                    .child(
                        svg()
                            .path("icons/gray-logo.svg")
                            .size(px(18.))
                            .flex_none()
                            .text_color(t.foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(6.))
                            .truncate()
                            .font_family("Ancizar Serif")
                            .text_size(px(20.))
                            .text_color(t.foreground)
                            .child("Gray"),
                    )
                    .when(self.thread_tabs.len() > 1, |s| {
                        s.child(
                            icon_btn(
                                "tab-prev",
                                GIcon::ChevronLeft,
                                "Previous tab (Ctrl+Shift+Tab)",
                            )
                            .on_click(cx.listener(|this, _, w, cx| this.cycle_tab(-1, w, cx))),
                        )
                        .child(
                            icon_btn("tab-next", GIcon::ChevronRight, "Next tab (Ctrl+Tab)")
                                .on_click(cx.listener(|this, _, w, cx| this.cycle_tab(1, w, cx))),
                        )
                    })
                    .child(
                        icon_btn("sidebar-toggle", GIcon::PanelLeft, "Hide sidebar (Ctrl+B)")
                            .on_click(
                                cx.listener(|this, _, w, cx| this.run(Cmd::ToggleSidebar, w, cx)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .id("nav-new")
                    .flex_none()
                    .mx_2()
                    .mb_1()
                    .px(px(8.))
                    .h(px(32.))
                    .gap(px(8.))
                    .bg(t.primary)
                    .text_color(t.primary_foreground)
                    .text_size(px(13.))
                    .font_medium()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.primary_hover))
                    .active(|s| s.bg(t.primary_active))
                    .tooltip(move |w, cx| {
                        Tooltip::new(if has_project {
                            "New thread (Ctrl+N)"
                        } else {
                            "Open project (Ctrl+N)"
                        })
                        .build(w, cx)
                    })
                    .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::NewThread, w, cx)))
                    .child(
                        Icon::new(if has_project {
                            GIcon::Plus
                        } else {
                            GIcon::FolderOpen
                        })
                        .size(px(14.)),
                    )
                    .child(if has_project {
                        "New thread"
                    } else {
                        "Open project"
                    }),
            )
            .child(
                h_flex()
                    .id("sidebar-search")
                    .flex_none()
                    .mx_2()
                    .px(px(8.))
                    .h(px(30.))
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(t.sidebar_foreground)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.list_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette(PaletteMode::Commands, "", window, cx)
                    }))
                    .child(
                        Icon::new(GIcon::Search)
                            .size(px(14.))
                            .text_color(t.muted_foreground),
                    )
                    .tooltip(|w, cx| Tooltip::new("Command palette (Ctrl+K)").build(w, cx))
                    .child(div().flex_1().min_w_0().truncate().child("Palette"))
                    .child(
                        div()
                            .flex_none()
                            .font_family(t.mono_font_family.clone())
                            .text_size(px(10.5))
                            .text_color(t.muted_foreground)
                            .child("Ctrl+K"),
                    ),
            )
            .child(nav(
                "nav-sessions",
                GIcon::Inbox,
                "Sessions",
                self.panel == Some(Panel::Sessions),
                Cmd::ToggleSessions,
                cx,
            ))
            .child(nav(
                "nav-marketplace",
                GIcon::LayoutDashboard,
                "Marketplace",
                self.panel == Some(Panel::Plugins),
                Cmd::TogglePlugins,
                cx,
            ))
            .child(self.render_attention(false, cx))
            .when(has_project, |s| {
                s.child(
                    h_flex()
                        .flex_none()
                        .mt_2()
                        .mx_2()
                        .h(px(36.))
                        .border_t_1()
                        .border_color(t.sidebar_border)
                        .child(
                            h_flex()
                                .id("projects-header")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .pl(px(4.))
                                .gap_1()
                                .text_size(px(11.))
                                .font_family(t.mono_font_family.clone())
                                .text_color(t.muted_foreground)
                                .cursor_pointer()
                                .hover(|s| s.text_color(t.foreground))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.projects_collapsed = !this.projects_collapsed;
                                    cx.notify();
                                }))
                                .child(
                                    Icon::new(if self.projects_collapsed {
                                        GIcon::ChevronRight
                                    } else {
                                        GIcon::ChevronDown
                                    })
                                    .size(px(12.)),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(
                                    if self.show_archived {
                                        "ARCHIVE"
                                    } else {
                                        "PROJECTS"
                                    },
                                )),
                        )
                        .when(self.show_archived, |s| {
                            s.child(
                                icon_btn(
                                    "sidebar-show-current",
                                    GIcon::Undo2,
                                    "Show current threads",
                                )
                                .on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.run(Cmd::ShowArchived, w, cx)
                                    }),
                                ),
                            )
                        })
                        .child(
                            icon_btn(
                                "sidebar-find",
                                GIcon::Search,
                                "Search threads (Ctrl+Shift+F)",
                            )
                            .on_click(
                                cx.listener(|this, _, w, cx| this.run(Cmd::SearchThreads, w, cx)),
                            ),
                        )
                        .child(
                            icon_btn("open-project", GIcon::Plus, "Open project").on_click(
                                cx.listener(|this, _, w, cx| this.pick_project_folder(w, cx)),
                            ),
                        ),
                )
            })
            .child(list)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(44.))
                    .mx_2()
                    .border_t_1()
                    .border_color(t.sidebar_border)
                    .child(
                        h_flex()
                            .id("sidebar-settings")
                            .h(px(30.))
                            .pl(px(8.))
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5))
                            .text_color(t.sidebar_foreground)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.list_hover))
                            .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::Settings, w, cx)))
                            .child(
                                Icon::new(GIcon::Settings)
                                    .size(px(14.))
                                    .text_color(t.muted_foreground),
                            )
                            .child("Settings"),
                    )
                    .child(
                        icon_btn("sidebar-compact", GIcon::Minimize, "Switch to compact rail")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.run(Cmd::SetLayout("pro".into()), w, cx)
                            })),
                    ),
            )
    }

    pub(super) fn pick_project_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await;
            let _ = this.update_in(cx, |app, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(p) = paths.into_iter().next() {
                        app.run(Cmd::AddProject(p.to_string_lossy().into()), window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => app.open_palette(PaletteMode::Commands, "~/", window, cx),
            });
        })
        .detach();
    }

    fn card_action(&mut self, id: &str, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let current = match cmd {
            Cmd::Approve(_) => self.active_approval().is_some_and(|(card, _)| card == id),
            Cmd::AskPick(..) | Cmd::AskSubmit => self.active_ask().is_some_and(|a| a.card_id == id),
            _ => false,
        };
        if current {
            self.run(cmd, window, cx);
        }
    }

    pub(super) fn render_approval(
        &self,
        id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let approve_id = id.to_string();
        let reject_id = id.to_string();
        let t = cx.theme().clone();
        div()
            .w_full()
            .max_w(px(896.))
            .mx_auto()
            .px_4()
            .pb_2()
            .child(motion::enter(
                h_flex()
                    .gap_2()
                    .items_center()
                    .bg(t.warning.opacity(0.10))
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(t.warning)
                            .child(format!("Approve? {label}")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("approve-{id}")))
                            .primary()
                            .small()
                            .label("Approve")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.card_action(&approve_id, Cmd::Approve(true), window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("reject-{id}")))
                            .ghost()
                            .small()
                            .label("Reject")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.card_action(&reject_id, Cmd::Approve(false), window, cx)
                            })),
                    ),
                SharedString::from(format!("approval-in-{id}")),
                motion::CARD_MS,
                8.,
                motion::ease_out(),
            ))
    }

    pub(super) fn render_ask(
        &self,
        ask: &engine::PendingAsk,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = cx.theme().clone();
        let multi = ask.questions.len() > 1;
        let mut card = v_flex().gap_2().bg(t.warning.opacity(0.10)).px_3().py_2();
        for q in &ask.questions {
            let mut block = v_flex().gap_1();
            let head = if q.header.is_empty() {
                q.question.clone()
            } else if q.question.is_empty() {
                q.header.clone()
            } else {
                format!("{} — {}", q.header, q.question)
            };
            block = block.child(div().text_sm().text_color(t.warning).child(head));
            if !q.detail.is_empty() {
                block = block.child(
                    div()
                        .text_xs()
                        .text_color(t.muted_foreground)
                        .child(q.detail.clone()),
                );
            }
            let mut opts = h_flex().gap_1().flex_wrap();
            for (label, _) in &q.options {
                let picked = ask.picks.get(&q.id) == Some(label);
                let qid = q.id.clone();
                let lbl = label.clone();
                let id = ask.card_id.clone();
                let btn = Button::new(SharedString::from(format!("ask-{id}-{}-{label}", q.id)))
                    .small()
                    .label(label.clone());
                opts = opts.child(if picked { btn.primary() } else { btn.ghost() }.on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.card_action(&id, Cmd::AskPick(qid.clone(), lbl.clone()), window, cx)
                    }),
                ));
            }
            block = block.child(opts);
            card = card.child(block);
        }
        if ask.request.is_some() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(t.muted_foreground)
                    .child("Sending…"),
            );
        } else if multi && ask.questions.iter().all(|q| ask.picks.contains_key(&q.id)) {
            let id = ask.card_id.clone();
            card = card.child(
                h_flex().justify_end().child(
                    Button::new(SharedString::from(format!("ask-submit-{id}")))
                        .primary()
                        .small()
                        .label("Submit")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.card_action(&id, Cmd::AskSubmit, window, cx)
                        })),
                ),
            );
        }
        div()
            .w_full()
            .max_w(px(896.))
            .mx_auto()
            .px_4()
            .pb_2()
            .child(motion::enter(
                card,
                SharedString::from(format!("ask-in-{}", ask.card_id)),
                motion::CARD_MS,
                8.,
                motion::ease_out(),
            ))
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let btn = |id: &'static str, icon: GIcon, on: bool| {
            h_flex()
                .id(id)
                .h(px(22.))
                .min_w(px(24.))
                .px(px(5.))
                .gap(px(4.))
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_size(px(12.))
                .text_color(if on { t.foreground } else { t.muted_foreground })
                .when(on, |s| s.bg(t.foreground.opacity(0.08)))
                .cursor_pointer()
                .hover(|s| s.bg(t.foreground.opacity(0.08)).text_color(t.foreground))
                .child(Icon::new(icon).size(px(14.)))
        };
        let tip =
            |s: &'static str| move |w: &mut Window, cx: &mut App| Tooltip::new(s).build(w, cx);
        let worktree = self
            .active_thread
            .as_ref()
            .and_then(|id| self.store.state.thread(id))
            .and_then(|t| t.worktree.clone())
            .and_then(|w| {
                Path::new(&w)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            });
        let branch = worktree.or_else(|| self.branch.clone());
        h_flex()
            .h(px(28.))
            .flex_none()
            .px(px(6.))
            .gap(px(2.))
            .items_center()
            .bg(t.sidebar)
            .border_t_1()
            .border_color(t.border)
            .child(
                btn("sb-sidebar", GIcon::PanelLeft, self.sidebar_open)
                    .tooltip(tip("Toggle sidebar (Ctrl+B)"))
                    .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::ToggleSidebar, w, cx))),
            )
            .when_some(branch, |s, b| {
                s.child(
                    btn("sb-branch", GIcon::Github, false)
                        .tooltip(tip("Switch branch (Ctrl+Shift+G)"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.open_palette(PaletteMode::Commands, "Branch:", w, cx)
                        }))
                        .child(div().max_w(px(220.)).truncate().child(b)),
                )
            })
            .child(div().flex_1())
            .child(
                btn(
                    "sb-files",
                    GIcon::FileText,
                    self.panel == Some(Panel::Files),
                )
                .tooltip(tip("Files (Ctrl+E)"))
                .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::ToggleFiles, w, cx))),
            )
            .child(
                btn("sb-diff", GIcon::Copy, self.panel == Some(Panel::Diff))
                    .tooltip(tip("Diff (Ctrl+D)"))
                    .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::ToggleDiff, w, cx)))
                    .when(!self.diff_files.is_empty(), |s| {
                        s.child(self.diff_files.len().to_string())
                    }),
            )
            .child(
                btn("sb-terminal", GIcon::SquareTerminal, self.terminal_open)
                    .tooltip(tip("Terminal (Ctrl+J)"))
                    .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::ToggleTerminal, w, cx))),
            )
    }

    pub(super) fn render_toast(
        &self,
        msg: String,
        err: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = cx.theme().clone();
        div()
            .absolute()
            .right(px(20.))
            .bottom(px(40.))
            .child(motion::enter(
                h_flex()
                    .id(SharedString::from(format!("toast-{}", self.toast_seq)))
                    .max_w(px(360.))
                    .gap_2()
                    .items_center()
                    .border_1()
                    .border_color(if err {
                        t.danger.opacity(0.7)
                    } else {
                        float_border(&t)
                    })
                    .bg(t.popover)
                    .relative()
                    .px_3()
                    .py(px(8.))
                    .text_sm()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if err { GIcon::CircleX } else { GIcon::Check })
                            .small()
                            .text_color(if err { t.danger } else { t.primary }),
                    )
                    .child(div().flex_1().child(msg)),
                SharedString::from(format!("toast-in-{}", self.toast_seq)),
                motion::CARD_MS,
                8.,
                motion::ease_pop(),
            ))
    }
}

use super::*;

pub struct Updates {
    pub programs: update::Stamps,
    pub rebuilt: update::Stamps,
    pub gui_update_pending: bool,
    pub update_checked: Instant,
}

impl Gray {
    pub fn can_recycle(conv: &Conv) -> bool {
        conv.engine.is_some()
            && !remote::far(&conv.cwd)
            && !conv.running
            && !conv.halting
            && conv.ask.is_none()
            && conv.aside.is_none()
            && conv.outbox.is_empty()
            && conv.pending.is_empty()
            && conv.queued.is_empty()
            && conv.jobs.idle()
            && (!conv.worked || conv.session.is_some())
    }

    pub fn recycle_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys: Vec<usize> = self
            .convs
            .iter()
            .filter(|c| c.stale && Self::can_recycle(c))
            .map(|c| c.key)
            .collect();
        for key in keys {
            if let Some(conv) = self.by_key(key) {
                if conv.near() {
                    conv.stale = !conv.engine.as_ref().is_some_and(Engine::renew);
                    continue;
                }
                conv.release();
            }
            if self.side_of(key).is_some() {
                self.ensure_engine(key, window, cx);
            }
        }
    }

    pub fn mark_local_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for conv in &mut self.convs {
            if conv.engine.is_some() && !remote::far(&conv.cwd) {
                conv.stale = true;
            }
        }
        self.replug(window, cx);
        self.load_catalog(cx);
        self.load_commands(cx);
        self.recycle_stale(window, cx);
    }

    pub fn maybe_auto_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.defer_restart(window) {
            return false;
        }
        self.check_restart(true, window, cx);
        true
    }

    fn defer_restart(&self, window: &Window) -> bool {
        !self.updates.gui_update_pending
            || std::env::var_os("GRAY_GUI_NO_AUTO_RESTART").is_some()
            || std::env::var_os("GRAY_GUI_STATE").is_some()
            || self.plugin_page.busy.contains("update")
            || self.settings.is_some()
            || self.studio.is_some()
            || self.asking.is_some()
            || self.picking.picker.is_some()
            || self.picking.command_picker.is_some()
            || self.picking.command_panel.is_some()
            || self.undo.is_some()
            || self.recall.is_some()
            || self.losable().is_some()
            || self.convs.iter().any(|c| !c.near() && !c.jobs.idle())
            || self.convs.iter().any(|c| c.near() && !c.carried())
            || self
                .convs
                .iter()
                .any(|c| c.running && !(c.near() && c.carried()))
            || self
                .convs
                .iter()
                .any(|c| c.halting || c.pending_pick.is_some())
            || self.recording.is_some()
            || self.scrolled_up()
            || (window.is_window_active() && self.typed.elapsed() < TYPING)
    }

    pub fn losable(&self) -> Option<&'static str> {
        let unsent = |p: &Prompt| match &p.relay {
            Some(Relay::Waiting(_) | Relay::Sent(_)) => false,
            Some(_) => true,
            None => !p.sent,
        };
        if self.convs.iter().any(|c| c.ask.is_some() && !c.near()) {
            return Some("A chat is waiting for your answer. Answer it, then restart.");
        }
        if self.convs.iter().any(Conv::half_answered) {
            return Some(
                "You have answered some of the questions in a chat. Send them, then restart.",
            );
        }
        if self.convs.iter().any(|c| c.setup.is_some()) {
            return Some("Gray is still being set up on another machine. Restart when it is done.");
        }
        if self.convs.iter().any(|c| c.queued.iter().any(unsent)) {
            return Some(
                "A queued message has not been sent yet. Send or remove it, then restart.",
            );
        }
        None
    }

    pub fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_restart(false, window, cx);
    }

    fn check_restart(&mut self, automatic: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.plugin_page.busy.insert("restart".into()) {
            return;
        }
        let candidate = update::gui_stamp();
        let task = cx
            .background_executor()
            .spawn(async { update::can_launch() });
        cx.spawn_in(window, async move |this, cx| {
            let ready = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.plugin_page.busy.remove("restart");
                if candidate != update::gui_stamp() {
                    return;
                }
                if !ready || candidate.is_none() {
                    this.updates.gui_update_pending = false;
                    return complain(
                        "The installed copy of Gray cannot start. This window will stay open."
                            .into(),
                        window,
                        cx,
                    );
                }
                if automatic && this.defer_restart(window) {
                    return;
                }
                if let Some(said) = this.losable() {
                    return window.push_notification(Notification::new().message(said), cx);
                }
                this.finish_restart(window, cx);
            });
        })
        .detach();
    }

    fn finish_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_window(cx);
        let marked = self.keep_now().and_then(|()| {
            if self.conv_at(0).session.is_none() {
                return Ok(());
            }
            std::fs::write(restarted(), "").map_err(|e| e.to_string())
        });
        if let Err(why) = marked {
            self.told.extend(prefs::unsaved());
            let said = format!("Gray did not restart, because your work was not saved. {why}");
            return complain(said, window, cx);
        }
        self.updates.gui_update_pending = false;
        cx.restart();
    }

    pub fn tell_rebuilt(
        &mut self,
        programs: update::Stamps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settled = self.updates.rebuilt == programs;
        self.updates.rebuilt = programs;
        if !settled || self.plugin_page.busy.contains("update") {
            return;
        }
        if self.updates.rebuilt.cli.is_some()
            && self.updates.rebuilt.cli != self.updates.programs.cli
        {
            self.updates.programs.cli = self.updates.rebuilt.cli;
            self.mark_local_stale(window, cx);
        }
        if self.updates.rebuilt.gui.is_some()
            && self.updates.rebuilt.gui != self.updates.programs.gui
        {
            self.updates.programs.gui = self.updates.rebuilt.gui;
            self.updates.gui_update_pending = true;
            if !self.maybe_auto_restart(window, cx) {
                self.offer_restart("Gray was updated.", window, cx);
            }
        }
    }

    pub fn tell_torn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wrong = self.torn.clone();
        wrong.extend(prefs::unsaved());
        for said in wrong.iter().filter(|said| !self.told.contains(said)) {
            complain(said.clone(), window, cx);
        }
        self.told = wrong;
    }

    pub fn update_gray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            let said =
                "The newest Gray is downloading in your browser. Unzip it and replace the app.";
            window.push_notification(Notification::new().message(said), cx);
            return cx.open_url(&update::zip());
        }
        if !self.plugin_page.busy.insert("update".into()) {
            return;
        }
        window.push_notification(Notification::new().message("Updating Gray."), cx);
        cx.notify();
        let before = self.updates.programs.clone();
        let task = cx.background_executor().spawn(async { update::run() });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.plugin_page.busy.remove("update");
                cx.notify();
                let after = match done {
                    Ok(after) => after,
                    Err(e) => return complain(e, window, cx),
                };
                if after == before {
                    let said = Notification::new().message("Gray is up to date.");
                    return window.push_notification(said, cx);
                }
                let cli_changed = after.cli.is_some() && after.cli != before.cli;
                let gui_changed = after.gui.is_some() && after.gui != before.gui;
                this.updates.programs = after.clone();
                this.updates.rebuilt = after;
                if cli_changed {
                    this.mark_local_stale(window, cx);
                }
                if gui_changed {
                    this.updates.gui_update_pending = true;
                    if !this.maybe_auto_restart(window, cx) {
                        this.offer_restart("Gray was updated.", window, cx);
                    }
                } else {
                    let said = Notification::new().message("Gray was updated.");
                    window.push_notification(said, cx);
                }
            });
        })
        .detach();
    }

    pub fn offer_restart(&self, said: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let said = Notification::new().message(said).action(move |_, _, _| {
            let me = me.clone();
            Button::new("restart")
                .label("Restart")
                .on_click(move |_, window, cx| {
                    let _ = me.update(cx, |this, cx| this.run("restart", window, cx));
                })
        });
        window.push_notification(said, cx);
    }
}

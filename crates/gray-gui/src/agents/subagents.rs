use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::agents::follow::{self, Relay};
use crate::agents::grid::Way;
use crate::app::{Act, Choice, Conv, Gray, Kinds, Prompt};
use crate::art::brands;
use crate::art::icons::GIcon;
use crate::chat::model::{self, text_of};
use crate::config::prefs::gray_home;
use crate::extend::plugins;
use crate::look::theme::{Ink, px};
use crate::system::link;
use crate::system::remote::{self, Problem};
use crate::view;

const TICK: Duration = Duration::from_secs(1);
const QUIET: Duration = Duration::from_secs(3);
const ACTIVE: Duration = Duration::from_secs(2);
const TIMES: u32 = 4;
pub const ASKS: Duration = Duration::from_secs(4);

#[derive(Clone, PartialEq, Debug)]
pub struct Subagent {
    pub run: String,
    pub name: String,
    pub owner: String,
    pub session: String,
    pub running: bool,
    pub managed: bool,
    pub machine: Option<String>,
    pub(crate) status: String,
    pub(crate) activity: String,
    pub(crate) error: String,
    pub(crate) time: String,
    pub(crate) model: String,
    pub(crate) task: String,
    uses: Option<[String; 3]>,
}

impl Subagent {
    fn read(entry: &Value) -> Self {
        let stats = text_of(entry, "stats");
        Self {
            run: text_of(entry, "target"),
            name: text_of(entry, "name"),
            owner: text_of(entry, "owner"),
            session: text_of(entry, "session"),
            running: entry["running"] == true,
            managed: entry["managed"] == true,
            machine: None,
            status: text_of(entry, "status"),
            activity: text_of(entry, "activity"),
            error: text_of(entry, "error"),
            time: stats.split(" · ").next().unwrap_or_default().to_string(),
            model: stats.split(" · ").skip(1).collect::<Vec<_>>().join(" "),
            task: text_of(entry, "task"),
            uses: entry["provider"]
                .is_string()
                .then(|| ["provider", "model", "effort"].map(|key| text_of(entry, key))),
        }
    }

    pub fn tunable(&self) -> bool {
        self.managed && self.machine.is_none() && self.uses.is_some()
    }

    pub fn dress(&self, conv: &mut Conv) {
        let Some([provider, model, effort]) = self.uses.as_ref().filter(|_| self.tunable()) else {
            return;
        };
        if !model.is_empty() {
            conv.model.clone_from(model);
        }
        if !provider.is_empty() {
            conv.provider = match provider.contains(':') && !provider.starts_with("custom:") {
                true => format!("plugin:{}", provider.trim_start_matches("plugin:")),
                false => provider.clone(),
            };
        }
        if !effort.is_empty() {
            conv.effort.clone_from(effort);
        }
    }

    pub(crate) fn state(&self) -> &str {
        match self.status.as_str() {
            "running" => "Working",
            "completed" => "Finished",
            "failed" => "Failed",
            "stopped" => "Stopped",
            "stopping" => "Stopping",
            "stalled" => "Stalled",
            "timeout" => "Timed out",
            "lost" => "Lost",
            "waiting" | "queued" => "Waiting",
            other => other,
        }
    }

    pub(crate) fn icon(&self) -> GIcon {
        match self.status.as_str() {
            "completed" => GIcon::Check,
            _ if self.running => GIcon::Working,
            _ => GIcon::Close,
        }
    }

    pub(crate) fn brand(&self) -> Option<&'static str> {
        brands::model("", &self.model, "")
    }

    pub(crate) fn short_model(&self) -> String {
        let model = self.model.split(" ctx ").next().unwrap_or_default();
        model.to_string()
    }

    pub(crate) fn live_activity(&self) -> String {
        let first = self.activity.lines().next().unwrap_or_default().trim();
        if !first.is_empty() {
            first.to_string()
        } else if self.running {
            self.state().to_string()
        } else {
            String::new()
        }
    }

    pub fn about(&self) -> String {
        let said = match self.status.as_str() {
            "failed" | "stalled" | "timeout" | "lost" if !self.error.is_empty() => &self.error,
            _ => &self.task,
        };
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        opening(&said)
    }

    fn brief(&self) -> String {
        let state = match self.status.as_str() {
            "running" | "completed" => "",
            _ => self.state(),
        };
        let model = self.short_model();
        let parts = [model.as_str(), state, &self.time];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    }

    pub fn ended(&self) -> Option<String> {
        (!self.running).then(|| self.detail())
    }

    fn detail(&self) -> String {
        let doing = if self.running {
            &self.activity
        } else {
            &self.error
        };
        let doing = doing.lines().next().unwrap_or_default();
        let parts = [self.state(), &self.time, doing];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    }
}

fn opening(said: &str) -> String {
    let marks = |s: &str| {
        s.trim_start_matches(|c: char| c.is_whitespace() || "#:.,-*".contains(c))
            .to_string()
    };
    let mut rest = marks(said);
    let headed = said.starts_with('#');
    if let Some(after) = rest.strip_prefix("Task")
        && !after.starts_with(char::is_alphanumeric)
        && (headed
            || after.starts_with([':', '.'])
            || after.trim_start().starts_with("One task only"))
    {
        rest = marks(after);
    }
    if let Some(after) = rest.strip_prefix("One task only") {
        rest = marks(after);
    }
    let end = rest
        .match_indices(['.', '?', '!'])
        .find(|(at, _)| rest[at + 1..].starts_with(' '))
        .map_or(rest.len(), |(at, _)| at + 1);
    crate::chat::model::capital(&rest[..end])
}

fn changed() -> Option<SystemTime> {
    std::fs::metadata(gray_home().join("subagents").join("runs"))
        .ok()?
        .modified()
        .ok()
}

fn entries(running: bool) -> Option<Vec<Subagent>> {
    let mut args = vec!["entries", "--all"];
    args.extend(running.then_some("--running"));
    let said = plugins::ask(
        plugins::Owner::Subagents.plugin(),
        &gray_home(),
        None,
        &args,
    )
    .ok()?;
    let answer: Value = serde_json::from_str(&said).ok()?;
    let entries = answer["entries"].as_array()?;
    Some(entries.iter().map(Subagent::read).collect())
}

enum Refresh {
    Live(Vec<Subagent>),
    Full(Vec<Subagent>),
}

impl Gray {
    pub fn subagents(&self, conv: &Conv) -> Vec<&Subagent> {
        let id = conv.session.as_deref();
        let mine = self.subagents.iter().filter(|s| Some(&*s.owner) == id);
        mine.collect()
    }

    pub fn subagent(&self, conv: &Conv) -> Option<&Subagent> {
        let id = conv.session.as_deref().filter(|id| !id.is_empty())?;
        self.subagents.iter().find(|s| s.session == id)
    }

    pub fn stray_subagents(&self) -> Vec<usize> {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return Vec::new();
        }
        let stray = |side: &usize| {
            let owner = self.subagent(self.conv_at(*side)).map(|s| &s.owner);
            *side != 0 && owner.is_some_and(|id| self.session_side(id).is_none())
        };
        self.grid.slots().filter(stray).collect()
    }

    pub fn busy_subagents(&self, session: &str) -> Option<String> {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return None;
        }
        let mut mine = self.subagents.iter().filter(|s| s.owner == session);
        mine.any(|s| s.running)
            .then(|| "Working in the background".into())
    }

    pub fn watch_subagents(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = None;
            let mut next = Instant::now();
            loop {
                let Ok((busy, stirring)) = this.update(cx, |this, _| {
                    let mut near = this.subagents.iter().filter(|s| s.machine.is_none());
                    let busy = near.any(|s| s.running);
                    let running = this.convs.iter().any(|c| c.running);
                    (busy, busy || running || this.live.values().any(|w| *w))
                }) else {
                    break;
                };
                let stamp = cx.background_executor().spawn(async { changed() }).await;
                if stamp.is_some() && Instant::now() >= next && (busy || stamp != seen) {
                    let began = Instant::now();
                    let found = if busy {
                        match cx
                            .background_executor()
                            .spawn(async { entries(true) })
                            .await
                        {
                            Some(live) => Some(Refresh::Live(live)),
                            None => cx
                                .background_executor()
                                .spawn(async { entries(false) })
                                .await
                                .map(Refresh::Full),
                        }
                    } else {
                        cx.background_executor()
                            .spawn(async { entries(false) })
                            .await
                            .map(Refresh::Full)
                    };
                    let mut need_full = false;
                    let updated = this.update(cx, |this, cx| match found {
                        Some(Refresh::Live(live)) => {
                            need_full = !this.merge_live_subagents(live, cx);
                        }
                        Some(Refresh::Full(mut found)) => {
                            let far = this.subagents.iter().filter(|s| s.machine.is_some());
                            found.extend(far.cloned());
                            this.know_subagents(found, cx);
                        }
                        None => {}
                    });
                    if updated.is_err() {
                        break;
                    }
                    if need_full {
                        let full = cx
                            .background_executor()
                            .spawn(async { entries(false) })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if let Some(mut found) = full {
                                let far = this.subagents.iter().filter(|s| s.machine.is_some());
                                found.extend(far.cloned());
                                this.know_subagents(found, cx);
                            }
                        });
                    }
                    next = Instant::now() + (began.elapsed() * TIMES).max(ACTIVE);
                    seen = stamp;
                }
                let pace = if stirring { TICK } else { QUIET };
                cx.background_executor().timer(pace).await;
            }
        })
        .detach();
    }

    fn merge_live_subagents(&mut self, live: Vec<Subagent>, cx: &mut Context<Self>) -> bool {
        let mut by_run: HashMap<String, Subagent> =
            live.into_iter().map(|s| (s.run.clone(), s)).collect();
        let mut updates: Vec<(usize, Subagent)> = Vec::new();
        for (ix, old) in self.subagents.iter().enumerate() {
            if old.machine.is_some() {
                continue;
            }
            match by_run.remove(&old.run) {
                Some(new) => {
                    if *old != new {
                        updates.push((ix, new));
                    }
                }
                None if old.running || old.status == "queued" => return false,
                None => {}
            }
        }
        if !by_run.is_empty() {
            return false;
        }
        if updates.is_empty() {
            return true;
        }
        for (ix, new) in updates {
            if let Some(conv) = self
                .convs
                .iter_mut()
                .find(|c| c.session.as_deref() == Some(&*new.session))
            {
                new.dress(conv);
            }
            self.subagents[ix] = new;
        }
        self.stopping
            .retain(|run, _| self.subagents.iter().any(|s| s.running && s.run == *run));
        self.refill(Kinds::Subagents, cx);
        self.sync(cx);
        true
    }

    fn know_subagents(&mut self, found: Vec<Subagent>, cx: &mut Context<Self>) {
        if found != self.subagents {
            self.stopping
                .retain(|run, _| found.iter().any(|s| s.running && s.run == *run));
            for conv in &mut self.convs {
                let Some(id) = conv.session.as_deref().filter(|id| !id.is_empty()) else {
                    continue;
                };
                if let Some(sub) = found.iter().find(|s| s.session == id)
                    && self.subagents.iter().find(|s| s.run == sub.run) != Some(sub)
                {
                    sub.dress(conv);
                }
            }
            self.subagents = found;
            self.refill(Kinds::Subagents, cx);
            self.sync(cx);
        }
    }

    pub fn heard_subagents(&mut self, machine: &str, entries: &Value, cx: &mut Context<Self>) {
        let far = |s: &&Subagent| s.machine.as_deref() == Some(machine);
        let (old, mut all): (Vec<_>, Vec<_>) =
            self.subagents.iter().cloned().partition(|s| far(&s));
        let found: Vec<Subagent> = match entries.as_array() {
            Some(entries) => entries
                .iter()
                .map(|entry| Subagent {
                    machine: Some(machine.into()),
                    ..Subagent::read(entry)
                })
                .collect(),
            None => old.clone(),
        };
        for conv in &self.convs {
            let id = conv.session.as_deref().filter(|id| !id.is_empty());
            let mine = |list: &[Subagent]| list.iter().find(|s| Some(&*s.session) == id).cloned();
            let now = mine(&found);
            let sent = conv.queued.iter().any(|p| p.relay.is_some());
            let moving = now.as_ref().is_some_and(|s| s.running || sent) || now != mine(&old);
            if moving {
                conv.again();
            }
        }
        all.extend(found);
        self.know_subagents(all, cx);
    }

    pub fn about_subagent(&self, run: &str) -> Option<String> {
        let found = self.subagents.iter().find(|s| s.run == run)?;
        Some(found.about()).filter(|s| !s.is_empty())
    }

    pub fn subagent_brand(&self, run: &str) -> Option<&'static str> {
        self.subagents.iter().find(|s| s.run == run)?.brand()
    }

    pub fn subagent_choices(&self) -> Vec<Choice> {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return Vec::new();
        }
        let conv = self.conv();
        let mut mine = self.subagents(conv);
        if mine.is_empty()
            && let Some(here) = self.subagent(conv)
        {
            let all = self.subagents.iter();
            mine = all.filter(|s| s.owner == here.owner).collect();
        }
        mine.sort_by_key(|s| !s.running);
        let choice = |s: &&Subagent| Choice {
            icon: s.icon(),
            title: s.name.clone(),
            detail: s.brief(),
            group: match s.running {
                true => "Working",
                false => "Finished",
            },
            act: Act::Subagent(s.run.clone()),
        };
        mine.iter().map(choice).collect()
    }

    pub fn stoppable(&self) -> Vec<String> {
        let shown = self.subagent_choices().into_iter();
        let runs = shown.filter_map(|c| match c.act {
            Act::Subagent(run) => Some(run),
            _ => None,
        });
        runs.filter(|run| self.can_stop(run)).collect()
    }

    fn can_stop(&self, run: &str) -> bool {
        let running = self.subagents.iter().any(|s| s.running && s.run == run);
        running && !matches!(self.stopping.get(run), Some(None))
    }

    pub fn stop_all(&mut self, cx: &mut Context<Self>) {
        if self.stop_asked.is_some_and(|at| at.elapsed() < ASKS) {
            self.stop_asked = None;
            self.stop_subagents(self.at, self.stoppable(), cx);
            return;
        }
        self.stop_asked = Some(Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ASKS).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub fn stop_picked(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let chord = key.key == "backspace"
            && key.modifiers.secondary()
            && !key.modifiers.shift
            && !key.modifiers.alt;
        let Some(picker) = self
            .picking
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Subagents)
        else {
            return false;
        };
        let run = match picker.shown.get(picker.at).map(|c| &c.act) {
            Some(Act::Subagent(run)) if chord && self.can_stop(run) => run.clone(),
            _ => return false,
        };
        self.stop_subagents(self.at, vec![run], cx);
        true
    }

    pub fn at_work(&self, conv: &Conv) -> Vec<&Subagent> {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return Vec::new();
        }
        let mine = self.subagents(conv).into_iter();
        mine.filter(|s| s.running).collect()
    }

    pub fn finished(&self, conv: &Conv) -> usize {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return 0;
        }
        let mine = self.subagents(conv).into_iter();
        mine.filter(|s| !s.running).count()
    }

    pub fn working_rows(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mine = self.at_work(self.conv_at(side));
        let team = self.team_at(side).is_some();
        let mine = mine
            .into_iter()
            .filter(|s| self.team_task(&s.run).is_none());
        let rows = mine.enumerate().map(|(at, sub)| {
            let (open, stop) = (sub.run.clone(), sub.run.clone());
            let to = (sub.run.clone(), sub.name.clone());
            let asked = self.stopping.get(&sub.run);
            let going = matches!(asked, Some(None));
            let refused = asked.and_then(Clone::clone);
            let doing = refused.clone().unwrap_or_else(|| sub.live_activity());
            let about = [sub.short_model(), sub.time.clone()];
            let about: Vec<_> = about.into_iter().filter(|s| !s.is_empty()).collect();
            h_flex()
                .id(("working", at))
                .flex_none()
                .gap(px(10.))
                .px(px(12.))
                .py(ink.gap(10.))
                .bg(ink.code)
                .rounded(ink.round)
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    this.act(Act::Subagent(open.clone()), window, cx)
                }))
                .child(view::spinner(self.team_hue(side, &sub.name, ink)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .gap(px(10.))
                                .child(div().min_w_0().truncate().child(sub.name.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(ink.mute)
                                        .child(about.join(", ")),
                                ),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(ink.size(13.))
                                .text_color(if refused.is_some() { ink.del } else { ink.mute })
                                .child(doing),
                        ),
                )
                .when(team && sub.managed, |s| {
                    s.child(
                        Button::new(("write-working", at))
                            .ghost()
                            .small()
                            .flex_none()
                            .rounded(ink.round)
                            .icon(GIcon::Message)
                            .tooltip("Message")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.write_to(Some(to.clone()), window, cx)
                            })),
                    )
                })
                .child(
                    Button::new(("stop-working", at))
                        .outline()
                        .small()
                        .flex_none()
                        .rounded(ink.round)
                        .label(if going { "Stopping" } else { "Stop" })
                        .disabled(going)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.stop_subagents(side, vec![stop.clone()], cx)
                        })),
                )
                .into_any_element()
        });
        rows.collect()
    }

    pub fn open_subagent(&mut self, run: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::extend::plugins::owned(crate::extend::plugins::Owner::Subagents) {
            return;
        }
        let Some(found) = self.subagents.iter().find(|s| s.run == run) else {
            return;
        };
        if found.session.is_empty() {
            let said = format!("{} has not started yet.", found.name);
            window.push_notification(Notification::new().message(said), cx);
            return;
        }
        let (session, cwd) = (found.session.clone(), self.conv().cwd.clone());
        self.home = false;
        let old = |s: &usize| *s != 0 && self.subagent(self.conv_at(*s)).is_some();
        let side = self
            .session_side(&session)
            .or_else(|| self.grid.slots().find(old))
            .or_else(|| self.widen(self.at, Way::Right, window, cx));
        if let Some(side) = side {
            self.show_saved(side, &session, cwd, window, cx);
        }
    }

    pub fn rejoins(&mut self, key: usize, reason: &str, cx: &mut Context<Self>) -> bool {
        let watched = |c: &Conv| remote::far(&c.cwd) && self.subagent(c).is_some();
        if !reason.contains(link::RESTARTED) || !self.known(key).is_some_and(watched) {
            return false;
        }
        if let Some(conv) = self.by_key(key) {
            conv.release();
        }
        self.reread(key, cx);
        true
    }

    pub fn stop_subagents(&mut self, side: usize, runs: Vec<String>, cx: &mut Context<Self>) {
        let conv = self.conv_at(side);
        let cwd = place(&conv.cwd);
        for run in runs {
            if !self.can_stop(&run) {
                continue;
            }
            let Some(sub) = self.subagents.iter().find(|s| s.run == run) else {
                continue;
            };
            let (sub, cwd) = (sub.clone(), cwd.clone());
            let far = sub.machine.clone();
            self.stopping.insert(run.clone(), None);
            let task = cx
                .background_executor()
                .spawn(async move { order(&sub, &cwd, None) });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |this, cx| {
                    if let Err(why) = done {
                        let said = match why.lasting {
                            true => format!("Not stopped: {}.", bare(why)),
                            false => why.text,
                        };
                        this.stopping.insert(run, Some(said));
                    }
                    if let Some(machine) = far {
                        this.ask_subagents(machine, cx);
                    }
                    this.refill(Kinds::Subagents, cx);
                    this.sync(cx);
                });
            })
            .detach();
        }
        self.sync(cx);
    }

    pub fn stop_subagent(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let conv = self.conv();
        let key = conv.key;
        let Some(sub) = self.subagent(conv).filter(|s| s.running) else {
            return false;
        };
        let (sub, cwd) = (sub.clone(), place(&conv.cwd));
        let far = sub.machine.clone();
        let task = cx
            .background_executor()
            .spawn(async move { order(&sub, &cwd, None) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(conv) = this.by_key(key) {
                    conv.trouble = done.err().map(|why| unstopped("The subagent was", why));
                }
                if let Some(machine) = far {
                    this.ask_subagents(machine, cx);
                }
                this.sync(cx);
            });
        })
        .detach();
        true
    }

    pub fn steer(
        &mut self,
        key: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(conv) = self.known(key) else {
            return false;
        };
        let Some(sub) = self.subagent(conv) else {
            return false;
        };
        if !sub.managed {
            let why = "This subagent cannot take messages.";
            window.push_notification(Notification::new().message(why), cx);
            return true;
        }
        let (sub, cwd) = (sub.clone(), place(&conv.cwd));
        let far = sub.machine.clone();
        let token = self.token();
        self.fill("", window, cx);
        let Some(conv) = self.by_key(key) else {
            return true;
        };
        let files = std::mem::take(&mut conv.files);
        let mut prompt = Prompt::new(text.clone(), files.clone());
        prompt.relay = Some(Relay::Sending(token));
        conv.queued.push(prompt);
        let task = cx
            .background_executor()
            .spawn(async move { order(&sub, &cwd, Some((&text, &files))) });
        cx.spawn_in(window, async move |this, cx| {
            let sent = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let sent = sent.map_err(|why| match why.lasting {
                    true => follow::unsent(bare(why)),
                    false => why.text,
                });
                this.relayed(
                    key,
                    token,
                    sent.map(|_| Relay::Sent(model::now())),
                    window,
                    cx,
                );
                if let Some(machine) = far {
                    this.ask_subagents(machine, cx);
                }
                this.sync(cx);
            });
        })
        .detach();
        true
    }

    pub fn tune(
        &mut self,
        key: usize,
        model: Option<(&str, &str)>,
        effort: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(conv) = self.known(key) else {
            return false;
        };
        let Some(sub) = self.subagent(conv).filter(|s| s.tunable()).cloned() else {
            return false;
        };
        let cwd = place(&conv.cwd);
        let before = [&conv.provider, &conv.model, &conv.effort].map(String::clone);
        if let Some(conv) = self.by_key(key) {
            if let Some((provider, model)) = model {
                conv.provider = provider.into();
                conv.model = model.into();
            }
            if let Some(effort) = effort {
                conv.effort = effort.into();
            }
        }
        cx.notify();
        let model = model.map(|(provider, model)| {
            let provider = provider.strip_prefix("plugin:").unwrap_or(provider);
            format!("{provider}/{model}")
        });
        let effort = effort.map(str::to_string);
        let task = cx.background_executor().spawn(async move {
            let mut words = vec!["set", &*sub.run];
            for (flag, value) in [("--model", &model), ("--effort", &effort)] {
                words.extend(value.iter().flat_map(|value| [flag, value]));
            }
            plugins::ask(
                plugins::Owner::Subagents.plugin(),
                &cwd,
                Some(&sub.owner),
                &words,
            )?;
            Ok::<_, String>(entries(false))
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| match done {
                Ok(Some(mut found)) => {
                    let far = this.subagents.iter().filter(|s| s.machine.is_some());
                    found.extend(far.cloned());
                    this.know_subagents(found, cx);
                }
                Ok(None) => {}
                Err(why) => {
                    if let Some(conv) = this.by_key(key) {
                        [conv.provider, conv.model, conv.effort] = before;
                    }
                    window.push_notification(Notification::new().message(why), cx);
                }
            });
        })
        .detach();
        true
    }
}

fn order(sub: &Subagent, cwd: &Path, said: Option<(&str, &[PathBuf])>) -> Result<(), Problem> {
    let (owner, run) = (&*sub.owner, &*sub.run);
    if let Some(machine) = &sub.machine {
        let mut asked = json!({"op": "subagent", "owner": owner, "run": run});
        match said {
            Some((text, files)) => {
                let files = files.iter().filter_map(|f| Some(remote::split(f)?.1));
                asked["text"] = json!(text);
                asked["files"] = json!(files.collect::<Vec<_>>());
            }
            None => asked["stop"] = json!(true),
        }
        return remote::ask_once(machine, asked).map(|_| ());
    }
    let (text, files) = said.unwrap_or_default();
    let files: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
    let mut words = vec![if said.is_some() { "steer" } else { "stop" }];
    for file in &files {
        words.extend(["--attach", file]);
    }
    match said {
        Some(_) => words.extend(["--", run, text]),
        None => words.push(run),
    }
    let done =
        plugins::ask(plugins::Owner::Subagents.plugin(), cwd, Some(owner), &words).map(|_| ());
    done.map_err(|text| Problem {
        text,
        lasting: true,
        cure: None,
    })
}

fn unstopped(who: &str, why: Problem) -> String {
    match why.lasting {
        true => format!("{who} not stopped: {}.", bare(why)),
        false => why.text,
    }
}

fn bare(why: Problem) -> String {
    why.text.trim_end_matches('.').to_string()
}

fn place(cwd: &Path) -> PathBuf {
    match cwd.is_dir() {
        true => cwd.to_path_buf(),
        false => gray_home(),
    }
}

pub(crate) fn counted(count: usize) -> String {
    match count {
        1 => "1 subagent".into(),
        _ => format!("{count} subagents"),
    }
}

pub fn send_order(sub: &Subagent, cwd: &Path, said: Option<&str>) -> Result<(), String> {
    let cwd = place(cwd);
    order(sub, &cwd, said.map(|t| (t, &[][..]))).map_err(|why| match why.lasting {
        true => follow::unsent(bare(why)),
        false => why.text,
    })
}

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Act, Choice, Conv, Gray, Kinds, Prompt};
use crate::follow::{self, Relay};
use crate::grid::Way;
use crate::icons::GIcon;
use crate::model::{self, text_of};
use crate::prefs::gray_home;
use crate::remote;
use crate::theme::{ink, px};
use crate::{plugins, view};

pub const PLUGIN: &str = "subagents";
const TICK: Duration = Duration::from_secs(1);
const ACTIVE: Duration = Duration::from_secs(2);
const TIMES: u32 = 4;
const SHOWN: usize = 3;

#[derive(Clone, PartialEq, Debug)]
pub struct Subagent {
    pub run: String,
    pub name: String,
    pub owner: String,
    pub session: String,
    pub running: bool,
    pub managed: bool,
    status: String,
    activity: String,
    error: String,
    time: String,
    model: String,
    task: String,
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
            status: text_of(entry, "status"),
            activity: text_of(entry, "activity"),
            error: text_of(entry, "error"),
            time: stats.split(" · ").next().unwrap_or_default().to_string(),
            model: stats.split(" · ").skip(1).collect::<Vec<_>>().join(" "),
            task: text_of(entry, "task"),
        }
    }

    fn state(&self) -> &str {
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

    fn icon(&self) -> GIcon {
        match self.status.as_str() {
            "completed" => GIcon::Check,
            _ if self.running => GIcon::Working,
            _ => GIcon::Close,
        }
    }

    pub fn about(&self) -> String {
        let said = match self.status.as_str() {
            "failed" | "stalled" | "timeout" | "lost" if !self.error.is_empty() => &self.error,
            _ => &self.task,
        };
        said.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn brief(&self) -> String {
        let state = match self.status.as_str() {
            "running" | "completed" => "",
            _ => self.state(),
        };
        let parts = [state, &self.time, &self.model];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" · ")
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
        parts.join(" · ")
    }
}

fn changed() -> Option<SystemTime> {
    std::fs::metadata(gray_home().join("subagents").join("runs"))
        .ok()?
        .modified()
        .ok()
}

fn entries() -> Option<Vec<Subagent>> {
    let said = plugins::ask(PLUGIN, &gray_home(), None, &["entries", "--all"]).ok()?;
    let answer: Value = serde_json::from_str(&said).ok()?;
    let entries = answer["entries"].as_array()?;
    Some(entries.iter().map(Subagent::read).collect())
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
        let stray = |side: &usize| {
            let owner = self.subagent(self.conv_at(*side)).map(|s| &s.owner);
            *side != 0 && owner.is_some_and(|id| self.session_side(id).is_none())
        };
        self.grid.slots().filter(stray).collect()
    }

    pub fn busy_subagents(&self, session: &str) -> Option<String> {
        let mine = self.subagents.iter().filter(|s| s.owner == session);
        let busy = mine.filter(|s| s.running).count();
        (busy > 0).then(|| format!("{} working", counted(busy)))
    }

    pub fn watch_subagents(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = None;
            let mut next = Instant::now();
            loop {
                let Ok(busy) = this.update(cx, |this, _| this.subagents.iter().any(|s| s.running))
                else {
                    break;
                };
                let stamp = cx.background_executor().spawn(async { changed() }).await;
                if stamp.is_some() && Instant::now() >= next && (busy || stamp != seen) {
                    let began = Instant::now();
                    let found = cx.background_executor().spawn(async { entries() }).await;
                    next = Instant::now() + (began.elapsed() * TIMES).max(ACTIVE);
                    seen = stamp;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(found) = found.filter(|f| *f != this.subagents) {
                            this.subagents = found;
                            this.refill(Kinds::Subagents, cx);
                            this.sync(cx);
                        }
                    });
                }
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
    }

    pub fn about_subagent(&self, run: &str) -> Option<String> {
        let found = self.subagents.iter().find(|s| s.run == run)?;
        Some(found.about()).filter(|s| !s.is_empty())
    }

    pub fn subagent_choices(&self) -> Vec<Choice> {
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
                false => "Done",
            },
            act: Act::Subagent(s.run.clone()),
        };
        let busy = mine.iter().filter(|s| s.running);
        let busy: Vec<String> = busy.map(|s| s.run.clone()).collect();
        let stop = (busy.len() > 1).then(|| Choice {
            icon: GIcon::Close,
            title: format!("Stop all {}", busy.len()),
            detail: String::new(),
            group: "Working",
            act: Act::StopSubagents(busy.clone()),
        });
        let (busy, done) = mine.split_at(busy.len());
        let busy = busy.iter().map(choice).chain(stop);
        busy.chain(done.iter().map(choice)).collect()
    }

    pub fn subagent_line(&self, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let mine = self.subagents(self.conv_at(side));
        let busy = mine.iter().filter(|s| s.running).count();
        let said = match (busy, mine.len()) {
            (_, 0) => return None,
            (0, all) => counted(all),
            _ => format!("{} working", counted(busy)),
        };
        let line = h_flex()
            .id(("subagents", side))
            .px(px(14.))
            .gap(px(8.))
            .cursor_pointer()
            .text_size(ink.size(13.))
            .text_color(ink.mute)
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.act(Act::Pick(Kinds::Subagents), window, cx)
            }))
            .map(|s| match busy {
                0 => s.child(Icon::new(GIcon::Bot).size(px(14.))),
                _ => s.child(view::spinner(ink.mute)),
            })
            .child(said)
            .child(Icon::new(GIcon::ChevronRight).size(px(12.)));
        let rows = mine.iter().filter(|s| s.running).take(SHOWN).map(|s| {
            let run = s.run.clone();
            h_flex()
                .id(SharedString::from(format!("bone-{side}-{run}")))
                .h(ink.row(26.))
                .px(px(14.))
                .gap(px(12.))
                .cursor_pointer()
                .rounded(ink.round)
                .text_size(ink.size(13.))
                .text_color(ink.mute)
                .hover(|s| s.bg(ink.hover).text_color(ink.text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    this.act(Act::Subagent(run.clone()), window, cx)
                }))
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.5))
                        .truncate()
                        .child(s.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(view::bone(ink.pick).h(px(8.))),
                )
                .child(div().flex_none().child(s.time.clone()))
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .gap(px(2.))
                .child(line)
                .children(rows)
                .into_any_element(),
        )
    }

    pub fn open_subagent(&mut self, run: &str, window: &mut Window, cx: &mut Context<Self>) {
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

    pub fn stop_subagents(
        &mut self,
        runs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conv = self.conv();
        let key = conv.key;
        if remote::far(&conv.cwd) {
            window.push_notification(Notification::new().message(remote::NOT_YET), cx);
            return;
        }
        let cwd = place(&conv.cwd);
        let mine = |s: &&Subagent| s.running && runs.contains(&s.run);
        let runs: Vec<(String, String)> = self
            .subagents
            .iter()
            .filter(mine)
            .map(|s| (s.owner.clone(), s.run.clone()))
            .collect();
        let tasks: Vec<_> = runs
            .into_iter()
            .map(|(owner, run)| {
                let cwd = cwd.clone();
                cx.background_executor()
                    .spawn(async move { plugins::ask(PLUGIN, &cwd, Some(&owner), &["stop", &run]) })
            })
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let mut wrong = None;
            for task in tasks {
                wrong = task.await.err().or(wrong);
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(conv) = this.by_key(key) {
                    conv.trouble =
                        wrong.map(|why| format!("Some subagents were not stopped: {why}."));
                }
                this.sync(cx);
            });
        })
        .detach();
    }

    pub fn stop_subagent(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let conv = self.conv();
        let key = conv.key;
        let Some(sub) = self.subagent(conv).filter(|s| s.running) else {
            return false;
        };
        if remote::far(&conv.cwd) {
            window.push_notification(Notification::new().message(remote::NOT_YET), cx);
            return true;
        }
        let (owner, run) = (sub.owner.clone(), sub.run.clone());
        let cwd = place(&conv.cwd);
        let task = cx
            .background_executor()
            .spawn(async move { plugins::ask(PLUGIN, &cwd, Some(&owner), &["stop", &run]) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(conv) = this.by_key(key) {
                    conv.trouble = done
                        .err()
                        .map(|why| format!("The subagent was not stopped: {why}."));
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
        let refused = if remote::far(&conv.cwd) {
            Some(remote::NOT_YET)
        } else if !sub.managed {
            Some("This subagent cannot take messages.")
        } else {
            None
        };
        if let Some(why) = refused {
            window.push_notification(Notification::new().message(why), cx);
            return true;
        }
        let (owner, run) = (sub.owner.clone(), sub.run.clone());
        let cwd = place(&conv.cwd);
        let token = self.token();
        self.fill("", window, cx);
        let Some(conv) = self.by_key(key) else {
            return true;
        };
        let files = std::mem::take(&mut conv.files);
        let mut prompt = Prompt::new(text.clone(), files.clone());
        prompt.relay = Some(Relay::Sending(token));
        conv.queued.push(prompt);
        let task = cx.background_executor().spawn(async move {
            let files: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
            let mut words = vec!["steer"];
            for file in &files {
                words.extend(["--attach", file]);
            }
            words.extend(["--", &run, &text]);
            plugins::ask(PLUGIN, &cwd, Some(&owner), &words)
        });
        cx.spawn_in(window, async move |this, cx| {
            let sent = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let sent = sent.map_err(follow::unsent);
                this.relayed(
                    key,
                    token,
                    sent.map(|_| Relay::Sent(model::now())),
                    window,
                    cx,
                );
                this.sync(cx);
            });
        })
        .detach();
        true
    }
}

fn place(cwd: &std::path::Path) -> PathBuf {
    match cwd.is_dir() {
        true => cwd.to_path_buf(),
        false => gray_home(),
    }
}

fn counted(count: usize) -> String {
    match count {
        1 => "1 subagent".into(),
        _ => format!("{count} subagents"),
    }
}

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Conv, Gray, Prompt, complain};
use crate::chat::live::{self, Fate, Sight};
use crate::chat::model::{self, Kind, Turn};
use crate::config::prefs;
use crate::system::engine;

const EVERY: Duration = Duration::from_millis(700);
const QUIET: Duration = Duration::from_secs(2);
const HEARD: Duration = Duration::from_secs(3);
pub const APART: Duration = Duration::from_secs(20);
pub const LINGER: u64 = 20_000;
const FROM: &str = "Gray window";
const MISSING: &str = "install plugin gateway";
pub const TAKEN: &str = "already open in another process";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Relay {
    Sending(usize),
    Waiting(String),
    Sent(u64),
    Back,
}

struct Look {
    key: usize,
    session: String,
    sight: Sight,
    fates: Vec<(String, Fate)>,
    ours: bool,
}

pub fn last_line(said: &[u8]) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().rev().find(|l| !l.trim().is_empty())?;
    let line = line.trim_start_matches(['⬢', '✗', '└', ' ']).trim();
    let line = line.strip_prefix("Error: ").unwrap_or(line);
    let line = line.strip_prefix("gray send: ").unwrap_or(line);
    Some(line.trim_end_matches('.').to_string())
}

pub fn unsent(why: String) -> String {
    format!("The message was not sent: {why}.")
}

fn send(cwd: &Path, session: &str, text: &str, files: &[PathBuf]) -> Result<String, String> {
    let mut command = crate::command(engine::binary());
    command
        .args(["send", "--from", FROM])
        .env_remove("GRAY_SESSION_ID")
        .current_dir(cwd)
        .stdin(Stdio::null());
    for file in files {
        command.arg("--attach").arg(file);
    }
    let out = command
        .args(["--", session, text])
        .output()
        .map_err(|e| unsent(e.to_string()))?;
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    match answer["id"].as_str() {
        Some(id) if out.status.success() => Ok(id.to_string()),
        _ => Err(unsent(match last_line(&out.stderr) {
            Some(why) if why.contains(MISSING) => "the gateway plugin is not installed".into(),
            Some(why) => why,
            None => "the gateway plugin did not answer".into(),
        })),
    }
}

pub fn resume(turns: &mut [Turn], items: &[Value]) {
    let Some(turn) = turns.last_mut() else { return };
    turn.running = true;
    turn.confirmed = true;
    for item in &mut turn.items {
        if let Kind::Tool(tool) = &mut item.kind {
            tool.done = !items
                .iter()
                .any(|i| i["id"] == tool.id.as_str() && i["output"].is_null());
        }
    }
}

pub fn arrived(conv: &Conv, text: &str) -> bool {
    let items = conv.turns.iter().rev().take(2).flat_map(|t| &t.items);
    items
        .filter_map(|i| match &i.kind {
            Kind::User { text, files } => Some((text, files)),
            _ => None,
        })
        .any(|(said, files)| match text.trim() {
            "" => !files.is_empty(),
            text => said.contains(text),
        })
}

pub fn keep_place<T: PartialEq>(list: &ListState, old: &[T], new: &[T], change: impl FnOnce()) {
    let top = list.logical_scroll_top();
    let read = old.get(..=top.item_ix).unwrap_or_default();
    let reading = !list.is_following_tail();
    change();
    let still = |row: &T| new.iter().position(|r| r == row);
    if let Some(ix) = read.iter().rev().find_map(still).filter(|_| reading) {
        let same = read.last() == new.get(ix);
        list.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: if same { top.offset_in_item } else { px(0.) },
        });
    }
}

impl Gray {
    pub fn held_elsewhere(&self, key: usize) -> bool {
        self.known(key).is_some_and(|conv| {
            if self.subagent(conv).is_some() {
                return true;
            }
            let session = conv.session.as_ref().filter(|_| !conv.live());
            session
                .is_some_and(|id| conv.queued.iter().any(|p| p.relay.is_some()) || live::held(id))
        })
    }

    fn can_join(&self, key: usize) -> bool {
        engine::lasting()
            && self.known(key).is_some_and(|conv| {
                conv.queued.is_empty()
                    && self.subagent(conv).is_none()
                    && conv.session.as_deref().is_some_and(live::served)
            })
    }

    pub fn refuse(
        &self,
        key: usize,
        instead: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.adrift(key, window, cx) {
            return true;
        }
        let held = self.held_elsewhere(key) && !self.can_join(key);
        if let Some(id) = self.known(key).and_then(|c| c.session.as_ref())
            && held
        {
            let said = match self.known(key).and_then(|c| self.subagent(c)) {
                Some(_) => "This is a subagent, so that does not work here.".into(),
                None => format!("This chat is open in {}. {instead} there.", live::place(id)),
            };
            window.push_notification(Notification::new().message(said), cx);
        }
        held
    }

    pub fn stoppable_elsewhere(&self, side: usize) -> bool {
        let conv = self.conv_at(side);
        let session = conv.session.as_ref().filter(|_| !conv.live());
        self.subagent(conv).is_none()
            && !crate::system::remote::far(&conv.cwd)
            && session.is_some_and(|id| self.live.get(id) == Some(&true))
    }

    pub fn stop_elsewhere(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.stoppable_elsewhere(side) {
            return;
        }
        let Some(session) = self.conv_at(side).session.clone() else {
            return;
        };
        if let Err(why) = live::ask_stop(&session) {
            return complain(format!("Not stopped: {why}."), window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HEARD).await;
            if live::unheard(&session) {
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.live.get(&session) != Some(&true) {
                        return;
                    }
                    let place = live::place(&session);
                    let said = format!(
                        "Not stopped. {} is running an older Gray, so stop it there.",
                        crate::chat::model::capital(place)
                    );
                    complain(said, window, cx)
                });
            }
        })
        .detach();
    }

    pub fn relay(
        &mut self,
        key: usize,
        mut prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let token = self.token();
        let Some(conv) = self.by_key(key) else { return };
        let Some(session) = conv.session.clone() else {
            return;
        };
        let (text, files) = (prompt.text.clone(), prompt.files.clone());
        let cwd = match conv.cwd.is_dir() {
            true => conv.cwd.clone(),
            false => prefs::gray_home(),
        };
        prompt.relay = Some(Relay::Sending(token));
        conv.queued.push(prompt);
        conv.tray.scroll_to_bottom();
        let task = cx
            .background_executor()
            .spawn(async move { send(&cwd, &session, &text, &files) });
        cx.spawn_in(window, async move |this, cx| {
            let sent = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.relayed(key, token, sent.map(Relay::Waiting), window, cx);
                this.sync(cx);
            });
        })
        .detach();
    }

    pub fn relayed(
        &mut self,
        key: usize,
        token: usize,
        sent: Result<Relay, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.by_key(key) else { return };
        let mine = |p: &Prompt| p.relay == Some(Relay::Sending(token));
        let Some(at) = conv.queued.iter().position(mine) else {
            return;
        };
        match sent {
            Ok(relay) => {
                conv.trouble = None;
                conv.queued[at].relay = Some(relay);
            }
            Err(why) => {
                let prompt = conv.queued.remove(at);
                conv.trouble = Some(why);
                self.put_back(key, vec![prompt], window, cx);
            }
        }
    }

    pub fn watch_shown(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut pace = EVERY;
            let mut last = Vec::new();
            loop {
                cx.background_executor().timer(pace).await;
                let Ok(wanted) = this.update(cx, |this, _| this.followed()) else {
                    break;
                };
                if wanted.is_empty() {
                    pace = QUIET;
                    continue;
                }
                let looks = cx.background_executor().spawn(async move {
                    let look = |(key, session, sends): (usize, String, Vec<String>)| {
                        let sight = live::sight(&session);
                        let fate = |send: String| {
                            let fate = live::fate(&session, &send);
                            (send, fate)
                        };
                        let fates = sends.into_iter().map(fate).collect();
                        Look {
                            key,
                            session,
                            sight,
                            fates,
                            ours: false,
                        }
                    };
                    let mut looks: Vec<Look> = wanted.into_iter().map(look).collect();
                    let served = |l: &Look| {
                        l.sight.working.is_some() && live::place(&l.session) == live::WINDOW
                    };
                    if engine::lasting() && looks.iter().any(served) {
                        let held = crate::system::remote::held();
                        for look in &mut looks {
                            look.ours = held.iter().any(|(id, _)| *id == look.session);
                        }
                    }
                    looks
                });
                let looks = looks.await;
                let sights: Vec<(usize, Sight)> =
                    looks.iter().map(|l| (l.key, l.sight.clone())).collect();
                let still = |l: &Look| l.sight.working != Some(true) && l.fates.is_empty();
                pace = if sights == last && looks.iter().all(still) {
                    QUIET
                } else {
                    EVERY
                };
                last = sights;
                let seen = this.update_in(cx, |this, window, cx| {
                    for look in looks {
                        this.notice_look(look, window, cx);
                    }
                });
                if seen.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn followed(&self) -> Vec<(usize, String, Vec<String>)> {
        let shown = self.talks.each_ref().map(|t| t.key);
        let relaying = |c: &Conv| c.queued.iter().any(|p| p.relay.is_some());
        self.convs
            .iter()
            .filter(|c| {
                !c.live()
                    && !crate::system::remote::far(&c.cwd)
                    && (shown.contains(&c.key) || relaying(c))
            })
            .filter_map(|c| {
                let sends = c.queued.iter().filter_map(|p| match &p.relay {
                    Some(Relay::Waiting(id)) => Some(id.clone()),
                    _ => None,
                });
                Some((c.key, c.session.clone()?, sends.collect()))
            })
            .collect()
    }

    fn notice_look(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        let held = look.sight.working.is_some();
        let idle = look.sight.working != Some(true);
        if self.known(look.key).is_none_or(Conv::live) {
            return;
        }
        if look.ours && self.may_rejoin(look.key) {
            return self.join_chat(look.key, cx);
        }
        let Some(conv) = self.by_key(look.key) else {
            return;
        };
        let before = conv.queued.len();
        let mut moved = false;
        for (send, fate) in look.fates {
            let same = |p: &&mut Prompt| p.relay == Some(Relay::Waiting(send.clone()));
            let Some(prompt) = conv.queued.iter_mut().find(same) else {
                continue;
            };
            prompt.relay = match fate {
                Fate::Taken => Some(Relay::Sent(model::now())),
                Fate::Waiting if !held && live::withdraw(&look.session, &send) => Some(Relay::Back),
                Fate::Gone if !held => Some(Relay::Back),
                _ => continue,
            };
            moved = true;
        }
        let gone: Vec<bool> = conv
            .queued
            .iter()
            .map(|p| match p.relay {
                Some(Relay::Sent(at)) => {
                    arrived(conv, &p.text) || idle && model::now().saturating_sub(at) > LINGER
                }
                _ => false,
            })
            .collect();
        let mut gone = gone.into_iter();
        conv.queued.retain(|_| !gone.next().unwrap_or(false));
        moved |= conv.queued.len() != before;
        let settled = conv.sight.as_ref() == Some(&look.sight);
        if !settled && look.sight.stamp.is_some() && conv.rested() {
            self.see(&look.session, look.sight.working, cx);
            self.reread(look.key, cx);
        } else if settled && conv.rested() && !held {
            moved |= self.take_over(look.key, window, cx);
        }
        if moved {
            self.sync(cx);
        }
    }

    fn may_rejoin(&self, key: usize) -> bool {
        self.known(key).is_some_and(|conv| {
            conv.queued.is_empty()
                && conv.apart_until.is_none_or(|until| Instant::now() >= until)
                && self.subagent(conv).is_none()
        })
    }

    pub fn see(&mut self, session: &str, working: Option<bool>, cx: &mut Context<Self>) {
        let before = match working {
            Some(working) => self.live.insert(session.to_string(), working),
            None => self.live.remove(session),
        };
        if before != working {
            self.refresh_sessions(cx);
        }
    }

    fn take_over(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(conv) = self.by_key(key) else {
            return false;
        };
        let back = |p: &Prompt| p.relay == Some(Relay::Back);
        if !conv.queued.iter().any(back) {
            return false;
        }
        let (mine, rest): (Vec<Prompt>, Vec<Prompt>) =
            std::mem::take(&mut conv.queued).into_iter().partition(back);
        conv.queued = rest;
        let mut mine = mine.into_iter().map(|p| Prompt::new(p.text, p.files));
        let Some(first) = mine.next() else {
            return false;
        };
        if !self.ensure_engine(key, window, cx) {
            let all = std::iter::once(first).chain(mine).collect();
            self.put_back(key, all, window, cx);
            return true;
        }
        self.ask_model(key, first, window, cx);
        if let Some(conv) = self.by_key(key) {
            conv.queued.extend(mine);
        }
        true
    }
}

pub fn rest_after(took: Duration) -> Instant {
    Instant::now() + took * 2
}

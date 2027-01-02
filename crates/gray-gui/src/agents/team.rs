use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::agents::subagents::{self, Subagent};
use crate::app::{Act, Gray};
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::chat::model::{clock, text_of};
use crate::config::prefs::gray_home;
use crate::extend::plugins;
use crate::look::theme::{Ink, px};
use crate::system::remote;
use crate::view;

const TICK: Duration = Duration::from_secs(1);
const EVERYONE: &str = "team";
const TOGETHER: f64 = 300.;
const SEGMENTS: usize = 40;

type Stamp = [Option<SystemTime>; 2];

#[derive(Clone, PartialEq)]
pub struct Task {
    id: u64,
    pub title: String,
    details: String,
    after: Vec<u64>,
    state: String,
    owner: String,
    run: String,
    result: String,
    note: String,
}

#[derive(Clone, PartialEq)]
struct Said {
    at: f64,
    from: String,
    to: String,
    text: String,
    user: bool,
}

#[derive(Default)]
struct Found {
    tasks: Vec<Task>,
    waiting: Vec<String>,
    said: Vec<Said>,
}

pub struct Team {
    owner: String,
    stamp: Stamp,
    found: Found,
    input: Entity<InputState>,
    to: Option<(String, String)>,
    sending: bool,
    open: HashSet<u64>,
    names: Vec<String>,
    feed: ScrollHandle,
    _heard: Subscription,
}

fn folder() -> PathBuf {
    gray_home().join("subagents")
}

fn stamp(owner: &str) -> Stamp {
    let plain = |c: char| match c.is_ascii_alphanumeric() {
        true => c,
        false => '-',
    };
    let list: String = owner.chars().map(plain).collect();
    let tasks = folder().join("tasks").join(format!("{list}.json"));
    let said = folder().join("messages").join(format!("{owner}.jsonl"));
    [tasks, said].map(|path| std::fs::metadata(path).ok()?.modified().ok())
}

fn read(owner: &str) -> Option<Found> {
    let said = plugins::ask(
        plugins::Owner::Subagents.plugin(),
        &gray_home(),
        Some(owner),
        &["team"],
    );
    let answer: Value = serde_json::from_str(&said.ok()?).ok()?;
    let rows = |key: &str| answer[key].as_array().cloned().unwrap_or_default();
    let task = |row: &Value| Task {
        id: row["id"].as_u64().unwrap_or_default(),
        title: text_of(row, "title"),
        details: text_of(row, "details"),
        after: row["after"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .collect(),
        state: text_of(row, "state"),
        owner: text_of(row, "owner"),
        run: text_of(row, "run"),
        result: text_of(row, "result"),
        note: row["notes"]
            .as_array()
            .and_then(|notes| notes.last()?.as_str())
            .unwrap_or_default()
            .to_string(),
    };
    let said = |row: &Value| Said {
        at: row["at"].as_f64().unwrap_or_default(),
        from: text_of(row, "from"),
        to: text_of(row, "to"),
        text: text_of(row, "text"),
        user: row["user"] == true,
    };
    Some(Found {
        tasks: rows("tasks").iter().map(task).collect(),
        waiting: rows("waiting")
            .iter()
            .filter_map(|run| Some(run.as_str()?.to_string()))
            .collect(),
        said: rows("messages").iter().map(said).collect(),
    })
}

impl Task {
    fn done(&self) -> bool {
        self.state == "done"
    }

    fn taken(&self) -> bool {
        self.state == "taken"
    }
}

impl Team {
    fn waits(&self, task: &Task) -> Vec<String> {
        let undone = |id: &&u64| self.found.tasks.iter().any(|t| t.id == **id && !t.done());
        let left = task.after.iter().filter(undone);
        left.map(u64::to_string).collect()
    }

    fn hue(&self, name: &str, ink: &Ink) -> Hsla {
        let Some(at) = self.names.iter().position(|n| n == name) else {
            return ink.mute;
        };
        let turn = (0.6 + at as f32 * 0.618_034).fract();
        match ink.page.l > 0.5 {
            true => hsla(turn, 0.65, 0.4, 1.),
            false => hsla(turn, 0.65, 0.72, 1.),
        }
    }

    fn rank(&self, task: &Task) -> u8 {
        match () {
            _ if task.done() => 3,
            _ if task.taken() => 0,
            _ if self.waits(task).is_empty() => 1,
            _ => 2,
        }
    }

    fn keep_last(&self) {
        if self.feed.offset().y <= -self.feed.max_offset().y + px(24.) {
            self.feed.scroll_to_bottom();
        }
    }

    fn done(&self) -> usize {
        self.found.tasks.iter().filter(|t| t.done()).count()
    }
}

impl Gray {
    fn team_wanted(&self) -> Option<String> {
        let open = self.pane_view.pane == Some("jobs") && !self.home && self.settings.is_none();
        let conv = self.conv_at(if open { self.jobs_at() } else { self.at });
        let near = !remote::far(&conv.cwd) && plugins::owned(plugins::Owner::Subagents);
        let mine = self.subagents(conv);
        let wanted = near && (open && !mine.is_empty() || mine.iter().any(|s| s.running));
        conv.session.clone().filter(|_| wanted)
    }

    pub fn watch_team(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(wanted) = this.update(cx, |this, _| {
                    let owner = this.team_wanted()?;
                    let known = this.team.as_ref().filter(|t| t.owner == owner);
                    Some((owner, known.map(|t| t.stamp)))
                }) else {
                    break;
                };
                if let Some((owner, seen)) = wanted {
                    let asked = owner.clone();
                    let task = cx.background_executor().spawn(async move {
                        let now = stamp(&asked);
                        if seen == Some(now) {
                            return None;
                        }
                        let found = match now {
                            [None, None] => None,
                            _ => read(&asked),
                        };
                        Some((now, found.unwrap_or_default()))
                    });
                    if let Some((stamp, found)) = task.await {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.know_team(owner, stamp, found, window, cx)
                        });
                    }
                }
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
    }

    fn know_team(
        &mut self,
        owner: String,
        stamp: Stamp,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.team.as_mut().filter(|t| t.owner == owner) {
            Some(team) => {
                if team.found.said != found.said {
                    team.keep_last();
                }
                team.stamp = stamp;
                team.found = found;
            }
            None => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Message"));
                let heard = cx.subscribe_in(
                    &input,
                    window,
                    |this, _, ev: &InputEvent, window, cx| match ev {
                        InputEvent::Change => cx.notify(),
                        InputEvent::PressEnter { .. } => this.tell_team(window, cx),
                        _ => {}
                    },
                );
                let feed = ScrollHandle::new();
                feed.scroll_to_bottom();
                self.team = Some(Team {
                    owner,
                    stamp,
                    found,
                    input,
                    to: None,
                    sending: false,
                    open: HashSet::new(),
                    names: Vec::new(),
                    feed,
                    _heard: heard,
                });
            }
        }
        if let Some(team) = self.team.as_mut() {
            let mut met: Vec<_> = self
                .subagents
                .iter()
                .filter(|s| s.owner == team.owner)
                .map(|s| s.name.clone())
                .collect();
            met.sort();
            met.extend(team.found.said.iter().map(|row| row.from.clone()));
            met.extend(team.found.tasks.iter().map(|task| task.owner.clone()));
            for name in met {
                if !name.is_empty() && !team.names.contains(&name) {
                    team.names.push(name);
                }
            }
        }
        cx.notify();
    }

    pub fn team_at(&self, side: usize) -> Option<&Team> {
        let conv = self.conv_at(side);
        let team = self.team.as_ref()?;
        let same = conv.session.as_deref() == Some(&*team.owner);
        let found = &team.found;
        let shown =
            !found.tasks.is_empty() || !found.said.is_empty() || self.at_work(conv).len() > 1;
        (same && shown).then_some(team)
    }

    pub fn team_progress(&self, side: usize) -> Option<String> {
        let team = self.team_at(side)?;
        let all = team.found.tasks.len();
        (all > 0).then(|| format!("{} of {all} tasks done", team.done()))
    }

    pub fn team_task(&self, run: &str) -> Option<&Task> {
        let tasks = &self.team.as_ref()?.found.tasks;
        tasks.iter().find(|t| t.taken() && t.run == run)
    }

    pub fn team_hue(&self, side: usize, name: &str, ink: &Ink) -> Hsla {
        match self.team_at(side) {
            Some(team) => team.hue(name, ink),
            None => ink.mute,
        }
    }

    pub fn write_to(
        &mut self,
        to: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(team) = self.team.as_mut() {
            team.to = to;
            team.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    fn tell_team(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(team) = self.team.as_mut().filter(|t| !t.sending) else {
            return;
        };
        let text = team.input.read(cx).value().trim().to_string();
        let run = team.to.as_ref().map(|(run, _)| run.as_str());
        let of = |s: &&Subagent| s.owner == team.owner && run.is_none_or(|run| s.run == run);
        let Some(mut sub) = self.subagents.iter().find(of).cloned() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if run.is_none() {
            sub.run = EVERYONE.into();
        }
        team.sending = true;
        team.feed.scroll_to_bottom();
        team.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let owner = team.owner.clone();
        let cwd = self.conv().cwd.clone();
        let words = text.clone();
        let task = cx.background_executor().spawn(async move {
            let sent = subagents::send_order(&sub, &cwd, Some(&words));
            (sent, stamp(&owner), read(&owner), owner)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (sent, stamp, found, owner) = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(team) = this.team.as_mut().filter(|t| t.owner == owner) {
                    team.sending = false;
                    if sent.is_err() && team.input.read(cx).value().is_empty() {
                        team.input
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                    }
                }
                if let Err(why) = sent {
                    crate::app::complain(why, window, cx);
                }
                if let Some(found) = found {
                    this.know_team(owner, stamp, found, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn team_tasks(
        &self,
        side: usize,
        team: &Team,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tasks = &team.found.tasks;
        if tasks.is_empty() {
            return None;
        }
        let done = team.done();
        let bar = h_flex().h(px(4.)).gap(px(2.)).map(|s| match tasks.len() {
            n if n > SEGMENTS => s.rounded_full().overflow_hidden().bg(ink.line).child(
                div()
                    .h_full()
                    .w(relative(done as f32 / n as f32))
                    .rounded_full()
                    .bg(ink.add),
            ),
            _ => s.children(tasks.iter().map(|task| {
                let color = match () {
                    _ if task.done() => ink.add,
                    _ if task.taken() => team.hue(&task.owner, ink),
                    _ => ink.line,
                };
                div().h_full().flex_1().rounded_full().bg(color)
            })),
        });
        let mut ranked: Vec<_> = tasks.iter().collect();
        ranked.sort_by_key(|task| team.rank(task));
        let rows = ranked.into_iter().map(|task| {
            let id = task.id;
            let worker = self.subagents.iter().find(|s| s.run == task.run);
            let busy = worker.filter(|s| task.taken() && s.running);
            let waits = team.waits(task);
            let open = team.open.contains(&id);
            let mark = match () {
                _ if task.done() => Icon::new(GIcon::Check)
                    .size(px(14.))
                    .text_color(ink.add)
                    .into_any_element(),
                _ if task.taken() => view::spinner(team.hue(&task.owner, ink)).into_any_element(),
                _ => div()
                    .size(px(10.))
                    .mx(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(if waits.is_empty() { ink.text } else { ink.mute })
                    .into_any_element(),
            };
            let who = match () {
                _ if !task.owner.is_empty() => div()
                    .id(("team-owner", id))
                    .text_color(team.hue(&task.owner, ink))
                    .child(task.owner.clone())
                    .when_some(worker.map(|s| s.run.clone()), |s, run| {
                        s.cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.at = side;
                                this.act(Act::Subagent(run.clone()), window, cx)
                            }))
                    }),
                _ => div().id(("team-owner", id)).text_color(ink.mute).child(
                    match waits.is_empty() {
                        true => "Ready".to_string(),
                        false => format!("After {}", waits.join(", ")),
                    },
                ),
            };
            let group = SharedString::from(format!("team-row-{id}"));
            let orders = busy.map(|sub| {
                let (to, stop) = ((sub.run.clone(), sub.name.clone()), sub.run.clone());
                h_flex()
                    .flex_none()
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible())
                    .child(
                        Button::new(("team-write", id))
                            .ghost()
                            .xsmall()
                            .icon(GIcon::Message)
                            .tooltip("Message")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.write_to(Some(to.clone()), window, cx)
                            })),
                    )
                    .child(
                        Button::new(("team-stop", id))
                            .ghost()
                            .xsmall()
                            .icon(GIcon::Square)
                            .tooltip("Stop")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.stop_subagents(side, vec![stop.clone()], cx)
                            })),
                    )
            });
            let doing = busy.map(|sub| {
                let doing = match self.stopping.get(&sub.run) {
                    Some(None) => "Stopping".into(),
                    Some(Some(why)) => why.clone(),
                    None => sub.live_activity(),
                };
                h_flex()
                    .gap(px(10.))
                    .pl(px(24.))
                    .text_size(ink.size(12.))
                    .text_color(ink.mute)
                    .child(div().flex_1().min_w_0().truncate().child(doing))
                    .child(div().flex_none().child(sub.time.clone()))
            });
            let quiet = task.done() || !task.taken() && !waits.is_empty();
            let head = v_flex()
                .id(("team-task", id))
                .group(group)
                .gap(px(2.))
                .px(px(8.))
                .py(ink.gap(5.))
                .rounded(ink.round)
                .cursor_pointer()
                .when(busy.is_some(), |s| s.bg(ink.code).mb(px(4.)))
                .hover(|s| s.bg(ink.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(team) = this.team.as_mut() {
                        team.keep_last();
                        if !team.open.remove(&id) {
                            team.open.insert(id);
                        }
                    }
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .gap(px(10.))
                        .child(div().flex_none().child(mark))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if quiet { ink.mute } else { ink.text })
                                .child(format!("{id}. {}", task.title)),
                        )
                        .children(orders)
                        .child(who.flex_none().text_size(ink.size(12.))),
                )
                .children(doing);
            let told = [
                ("details", &task.details, ink.mute),
                ("note", &task.note, ink.warn),
                ("result", &task.result, ink.text),
            ];
            let told = told
                .into_iter()
                .filter(|(_, text, _)| open && !text.is_empty());
            let told = told.map(|(part, text, color)| {
                let key = SharedString::from(format!("team-{part}-{id}"));
                div()
                    .pl(px(32.))
                    .pr(px(8.))
                    .pb(px(6.))
                    .text_color(color)
                    .child(view::markdown(key, text, cx))
            });
            v_flex()
                .flex_none()
                .child(head)
                .children(told.collect::<Vec<_>>())
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .flex_none()
                .gap(ink.gap(8.))
                .text_size(ink.size(13.))
                .child(
                    div()
                        .text_color(ink.mute)
                        .child(format!("{done} of {} tasks done", tasks.len())),
                )
                .child(bar)
                .child(v_flex().mx(px(-8.)).children(rows))
                .into_any_element(),
        )
    }

    fn team_idle(&self, team: &Team, ink: &Ink, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let waiting = team.found.waiting.iter();
        let idle = waiting.filter_map(|run| {
            let mut all = self.subagents.iter();
            all.find(|s| s.run == *run && !s.running)
        });
        let row = |(at, sub): (usize, &Subagent)| {
            let open = sub.run.clone();
            h_flex()
                .id(("team-idle", at))
                .flex_none()
                .gap(px(10.))
                .mx(px(-8.))
                .px(px(8.))
                .py(ink.gap(5.))
                .rounded(ink.round)
                .text_size(ink.size(13.))
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Subagent(open.clone()), window, cx)
                }))
                .child(
                    div()
                        .size(px(10.))
                        .mx(px(2.))
                        .rounded_full()
                        .border_1()
                        .border_color(team.hue(&sub.name, ink)),
                )
                .child(div().min_w_0().truncate().child(sub.name.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_color(ink.mute)
                        .child("Waiting for a task"),
                )
                .into_any_element()
        };
        idle.enumerate().map(row).collect()
    }

    fn team_feed(&self, team: &Team, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = &team.found.said;
        if said.is_empty() {
            return None;
        }
        let named = |name: &str| match name {
            EVERYONE => div().child("everyone"),
            "" => div().child("the main chat"),
            _ => div()
                .text_color(team.hue(name, ink))
                .child(name.to_string()),
        };
        let rows = said.iter().enumerate().map(|(at, row)| {
            let key = (row.at * 1000.) as u64;
            let before = at.checked_sub(1).map(|at| &said[at]);
            let joined = before.is_some_and(|b| {
                (&b.from, &b.to, b.user) == (&row.from, &row.to, row.user)
                    && row.at - b.at < TOGETHER
            });
            let who = match () {
                _ if row.user => div().child("You"),
                _ if row.from.is_empty() => div().child("Main chat"),
                _ => named(&row.from),
            };
            let head = h_flex()
                .gap(px(6.))
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .child(
                    who.font_weight(FontWeight::MEDIUM)
                        .when(row.from.is_empty(), |s| s.text_color(ink.text)),
                )
                .child("to")
                .child(named(&row.to))
                .child(div().flex_1())
                .child(clock(key));
            let text = div()
                .text_size(ink.size(13.))
                .when(row.user, |s| {
                    s.px(px(10.)).py(px(6.)).rounded(ink.round).bg(ink.pick)
                })
                .child(view::markdown(("team-said", key), &row.text, cx));
            let row = v_flex()
                .flex_none()
                .min_w_0()
                .gap(px(3.))
                .pt(px(if joined { 4. } else { 14. }))
                .when(!joined, |s| s.child(head))
                .child(text);
            motion::risen(("team-said-in", key), row, ink.moves)
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .id("team-feed")
                .track_scroll(&team.feed)
                .flex_1()
                .min_h(px(120.))
                .px(px(20.))
                .pb(px(12.))
                .border_t_1()
                .border_color(ink.line)
                .overflow_y_scroll()
                .children(rows)
                .into_any_element(),
        )
    }

    fn team_box(&self, team: &Team, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let mut mates: Vec<&Subagent> = self
            .subagents
            .iter()
            .filter(|s| s.owner == team.owner && s.managed)
            .collect();
        mates.sort_by_key(|s| !s.running);
        let mates: Vec<_> = mates
            .into_iter()
            .map(|s| (s.run.clone(), s.name.clone()))
            .collect();
        let me = cx.weak_entity();
        let to = team.to.as_ref().map(|(_, name)| name.clone());
        let color = to.as_ref().map_or(ink.mute, |name| team.hue(name, ink));
        let pick = Button::new("team-to")
            .ghost()
            .small()
            .flex_none()
            .rounded(ink.round)
            .child(
                h_flex()
                    .gap(px(4.))
                    .text_size(ink.size(13.))
                    .text_color(color)
                    .child(to.clone().unwrap_or("Everyone".into()))
                    .child(Icon::new(GIcon::ChevronDown).size(px(12.))),
            )
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let everyone = std::iter::once((None, "Everyone".to_string()));
                let each = mates.iter().cloned();
                let each = each.map(|(run, name)| (Some((run, name.clone())), name));
                everyone.chain(each).fold(menu, |menu, (to, name)| {
                    let me = me.clone();
                    let item = PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let to = to.clone();
                        let _ = me.update(cx, |this, cx| this.write_to(to, window, cx));
                    });
                    menu.item(item)
                })
            });
        let empty = team.input.read(cx).value().trim().is_empty();
        h_flex()
            .flex_none()
            .px(px(12.))
            .py(px(8.))
            .gap(px(4.))
            .border_t_1()
            .border_color(ink.line)
            .child(pick)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&team.input)
                        .appearance(false)
                        .text_size(ink.size(13.)),
                ),
            )
            .child(
                Button::new("team-send")
                    .ghost()
                    .small()
                    .disabled(team.sending || empty)
                    .child(Icon::new(GIcon::ArrowUp).size(px(14.)).text_color(ink.text))
                    .tooltip("Send")
                    .on_click(cx.listener(|this, _, window, cx| this.tell_team(window, cx))),
            )
            .into_any_element()
    }

    pub fn team_pane(
        &self,
        side: usize,
        agents: Vec<AnyElement>,
        rest: Vec<AnyElement>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let team = self.team_at(side)?;
        let idle = self.team_idle(team, ink, cx);
        let feed = self.team_feed(team, ink, cx);
        let work = v_flex()
            .id("team-work")
            .min_h_0()
            .px(px(20.))
            .pb(px(16.))
            .gap(ink.gap(16.))
            .overflow_y_scroll()
            .map(|s| match feed.is_some() {
                true => s.max_h(relative(0.6)).flex_initial(),
                false => s.flex_1(),
            })
            .when(!agents.is_empty(), |s| {
                s.child(v_flex().flex_none().gap(ink.gap(8.)).children(agents))
            })
            .children(self.team_tasks(side, team, ink, cx))
            .when(!idle.is_empty(), |s| {
                s.child(v_flex().flex_none().children(idle))
            })
            .children(rest);
        Some(
            v_flex()
                .flex_1()
                .min_h_0()
                .child(work)
                .children(feed)
                .child(self.team_box(team, ink, cx))
                .into_any_element(),
        )
    }
}

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::agents::subagents::counted;
use crate::app::{Act, Conv, Gray, Kinds};
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::chat::model::{Kind, Tool, text_of};
use crate::look::theme::{Ink, ink, px};
use crate::panes::float::{Panel, Showing};
use crate::system::remote;
use crate::view;

const EVERY: Duration = Duration::from_secs(1);
const LINES: usize = 200;
const LONG: Duration = Duration::from_secs(3);

struct Job {
    id: String,
    title: String,
    status: String,
    command: String,
    elapsed: u64,
    stopping: bool,
    output: String,
}

pub struct Watched {
    key: usize,
    id: String,
    name: String,
    output: String,
    elapsed: u64,
    over: bool,
    scroll: ScrollHandle,
}

#[derive(Default)]
pub struct Jobs {
    list: Vec<Job>,
    scrolls: HashMap<String, ScrollHandle>,
    refused: bool,
    waiting: bool,
    began: Option<Instant>,
}

fn job(row: &Value) -> Job {
    let output = text_of(row, "output");
    let lines: Vec<&str> = output.trim_end().lines().collect();
    Job {
        id: text_of(row, "id"),
        title: text_of(row, "title"),
        status: text_of(row, "status"),
        command: text_of(row, "command"),
        elapsed: row["elapsed_ms"].as_u64().unwrap_or_default() / 1000,
        stopping: row["stopping"] == true,
        output: lines[lines.len().saturating_sub(LINES)..].join("\n"),
    }
}

fn ran(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

impl Job {
    fn name(&self) -> &str {
        let first = self.command.lines().next().unwrap_or_default();
        let names = [self.title.as_str(), first];
        names
            .into_iter()
            .find(|n| !n.is_empty())
            .unwrap_or(&self.id)
    }
}

impl Jobs {
    pub fn lists(&self, status: &str) -> bool {
        self.list.iter().any(|j| j.status == status)
    }

    pub fn idle(&self) -> bool {
        self.list.is_empty()
    }

    pub fn shown(&self) -> Vec<(&str, &str)> {
        let all = self.list.iter();
        all.map(|j| (j.name(), j.output.as_str())).collect()
    }

    fn take(&mut self, row: &Value) {
        self.refused = row["ok"] != true;
        let rows = row["jobs"].as_array().into_iter().flatten();
        let list: Vec<Job> = rows.map(job).collect();
        self.scrolls
            .retain(|id, _| list.iter().any(|j| j.id == *id));
        for job in &list {
            let scroll = self.scrolls.entry(job.id.clone()).or_default();
            if scroll.offset().y <= -scroll.max_offset().y + px(4.) {
                scroll.scroll_to_bottom();
            }
        }
        self.list = list;
    }
}

impl Conv {
    fn invoked_subagents(&self) -> impl Iterator<Item = &Tool> {
        self.turns
            .last()
            .filter(|t| self.running && t.running)
            .into_iter()
            .flat_map(|t| t.invoked_subagents())
    }

    pub fn ask_jobs(&mut self) {
        if !self.jobs.refused {
            self.post("jobs", json!({"type": "jobs"}));
        }
    }

    pub fn time_command(&mut self) {
        let waits = |t: &crate::chat::model::Tool| !t.done && !t.draft && t.name == "bash";
        let waits = self.turns.last().is_some_and(|turn| {
            let mut items = turn.items.iter();
            items.any(|i| matches!(&i.kind, Kind::Tool(tool) if waits(tool)))
        });
        self.jobs.began = waits.then(|| self.jobs.began.unwrap_or_else(Instant::now));
    }

    pub fn waits(&self) -> bool {
        self.running && self.ready && self.jobs.began.is_some_and(|at| at.elapsed() >= LONG)
    }

    pub fn stop_job(&mut self, id: &str) {
        self.post("stop_job", json!({"type": "stop_job", "job": id}));
        self.ask_jobs();
    }
}

impl Gray {
    pub fn take_jobs(&mut self, key: usize, row: &Value, cx: &mut Context<Self>) {
        let Some(conv) = self.convs.iter_mut().find(|c| c.key == key) else {
            return;
        };
        conv.jobs.take(row);
        let now = conv.jobs.list.iter();
        if let Some(seen) = self.float.job.as_mut().filter(|w| w.key == key) {
            match now.into_iter().find(|j| j.id == seen.id) {
                Some(job) => {
                    seen.output = job.output.clone();
                    seen.elapsed = job.elapsed;
                    let scroll = &seen.scroll;
                    if scroll.offset().y <= -scroll.max_offset().y + px(4.) {
                        scroll.scroll_to_bottom();
                    }
                }
                None => seen.over |= !conv.jobs.refused,
            }
            cx.notify();
        }
        if conv.jobs.list.is_empty() || conv.jobs.waiting {
            return;
        }
        conv.jobs.waiting = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EVERY).await;
            let _ = this.update(cx, |this, _| {
                if let Some(conv) = this.by_key(key) {
                    conv.jobs.waiting = false;
                    conv.ask_jobs();
                }
            });
        })
        .detach();
    }

    pub fn jobs_line(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conv = self.conv_at(side);
        let jobs = &conv.jobs.list;
        let showing = self.pane_view.pane == Some("jobs") && !self.home && self.settings.is_none();
        let working = self.at_work(conv).len();
        let invoked = conv.invoked_subagents().count();
        let quiet = jobs.is_empty() && working + invoked == 0;
        if quiet || showing && self.pane_view.jobs_side == side {
            return None;
        }
        let label = match (invoked, jobs.len()) {
            (0, _) => "Running in background".into(),
            (_, 0) => counted(working + invoked),
            (_, 1) => format!("{} · 1 job", counted(working + invoked)),
            (_, n) => format!("{} · {n} jobs", counted(working + invoked)),
        };
        let label = match self.team_progress(side) {
            Some(tasks) if working > 0 => format!("{}, {tasks}", counted(working)),
            _ => label,
        };
        let line = h_flex()
            .id(("jobs-line", side))
            .flex_none()
            .gap(px(8.))
            .cursor_pointer()
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.act(Act::Pane("jobs"), window, cx)
            }))
            .child(view::spinner(ink.mute))
            .child(div().min_w_0().truncate().child(label))
            .child(Icon::new(GIcon::ChevronRight).size(px(12.)).flex_none());
        Some(motion::risen(("jobs-line-in", side), line, ink.moves).into_any_element())
    }

    fn keep_job(&mut self, key: usize, id: &str, cx: &mut Context<Self>) {
        let found = self.by_key(key).and_then(|conv| {
            let job = conv.jobs.list.iter().find(|j| j.id == id)?;
            Some(Watched {
                key,
                id: job.id.clone(),
                name: job.name().to_string(),
                output: job.output.clone(),
                elapsed: job.elapsed,
                over: false,
                scroll: ScrollHandle::new(),
            })
        });
        if let Some(found) = found {
            found.scroll.scroll_to_bottom();
            self.float.job = Some(found);
            self.surface(Showing::Job, cx);
        }
    }

    pub fn job_panel(&self, cx: &mut Context<Self>) -> Option<Panel> {
        let job = self.float.job.as_ref()?;
        let ink = ink(cx);
        let lost = !self.convs.iter().any(|c| c.key == job.key && c.ready);
        let over = job.over || lost;
        let mark = match over {
            true => Icon::new(if job.over {
                GIcon::Check
            } else {
                GIcon::Square
            })
            .size(px(14.))
            .text_color(if job.over { ink.add } else { ink.mute })
            .into_any_element(),
            false => view::spinner(ink.mute).into_any_element(),
        };
        let time = match over {
            true if !job.over => "Stopped".to_string(),
            true => "Finished".to_string(),
            false => ran(job.elapsed),
        };
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .text_size(ink.size(13.))
            .child(mark)
            .child(div().min_w_0().truncate().child(job.name.clone()))
            .child(div().flex_none().text_color(ink.mute).child(time));
        let (key, id) = (job.key, job.id.clone());
        let tools = div().flex_none().when(!over, |s| {
            s.child(
                Button::new("float-stop")
                    .ghost()
                    .xsmall()
                    .label("Stop")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(conv) = this.by_key(key) {
                            conv.stop_job(&id);
                        }
                        cx.notify();
                    })),
            )
        });
        let body = div()
            .id("float-output")
            .track_scroll(&job.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.))
            .text_color(ink.mute)
            .map(|s| match job.output.is_empty() {
                true => s.child("No output yet"),
                false => s.child(view::verbatim(("float-text", 0usize), "", &job.output, cx)),
            });
        Some(Panel {
            title: title.into_any_element(),
            tools: tools.into_any_element(),
            body: body.into_any_element(),
        })
    }

    pub fn jobs_at(&self) -> usize {
        let shown = self.grid.slots().any(|s| s == self.pane_view.jobs_side);
        if shown { self.pane_view.jobs_side } else { 0 }
    }

    pub fn jobs_pane(&self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let side = self.jobs_at();
        let jobs = &self.conv_at(side).jobs;
        let mut agents = self.working_rows(side, ink, cx);
        for tool in self.conv_at(side).invoked_subagents() {
            let field = |name: &str| tool.args[name].as_str().filter(|s| !s.is_empty());
            let name = field("Role")
                .or_else(|| field("role"))
                .unwrap_or("Subagent");
            let task = field("Prompt")
                .or_else(|| field("prompt"))
                .map(view::first_line);
            let state = if tool.done { "Invoked" } else { "Starting" };
            let row = h_flex()
                .flex_none()
                .gap(px(10.))
                .px(px(12.))
                .py(ink.gap(10.))
                .bg(ink.code)
                .rounded(ink.round)
                .child(
                    Icon::new(GIcon::Subagents)
                        .size(px(14.))
                        .text_color(ink.mute),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .gap(px(10.))
                                .child(div().min_w_0().truncate().child(name.to_owned()))
                                .child(div().flex_none().text_color(ink.mute).child(state)),
                        )
                        .children(task.map(|text| {
                            div()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(text)
                        })),
                );
            agents.push(row.into_any_element());
        }
        let finished = self.finished(self.conv_at(side));
        let past = (finished > 0).then(|| {
            h_flex()
                .id("finished-subagents")
                .flex_none()
                .gap(px(8.))
                .text_size(ink.size(13.))
                .text_color(ink.mute)
                .cursor_pointer()
                .hover(|s| s.text_color(ink.text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    this.act(Act::Pick(Kinds::Subagents), window, cx)
                }))
                .child(Icon::new(GIcon::Check).size(px(14.)).flex_none())
                .child(format!("{} finished", counted(finished)))
                .child(Icon::new(GIcon::ChevronRight).size(px(12.)).flex_none())
        });
        let unavailable =
            "This version of Gray cannot show what runs in the background. Update Gray to see it.";
        let here = !remote::far(&self.conv_at(side).cwd);
        let team = self.team_at(side).is_some();
        if jobs.list.is_empty() && agents.is_empty() && !team {
            let said = match jobs.refused {
                true => unavailable,
                false => "Nothing is running",
            };
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(ink.gap(12.))
                .text_color(ink.mute)
                .child(said)
                .when(jobs.refused && here, |s| {
                    s.child(self.update_button(cx).outline())
                })
                .children(past)
                .into_any_element();
        }
        let single = jobs.list.len() == 1 && agents.is_empty();
        let key = self.conv_at(side).key;
        let problem = jobs.refused.then(|| {
            v_flex()
                .flex_none()
                .items_center()
                .gap(ink.gap(12.))
                .text_color(ink.mute)
                .child(unavailable)
                .when(here, |s| s.child(self.update_button(cx).outline()))
        });
        let rows = jobs.list.iter().enumerate().map(|(at, job)| {
            let id = job.id.clone();
            let kept = id.clone();
            let quiet = job.output.is_empty();
            let stop = Button::new(("stop-job", at))
                .map(|s| match quiet {
                    true => s.outline(),
                    false => s.ghost(),
                })
                .small()
                .rounded(ink.round)
                .label(if job.stopping { "Stopping" } else { "Stop" })
                .disabled(job.stopping)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::StopJob(id.clone()), window, cx)
                }));
            let scroll = jobs.scrolls.get(&job.id).cloned().unwrap_or_default();
            let name = div().id(("job-name", at)).min_w_0().truncate().map(|s| {
                match (job.command.is_empty(), job.title.is_empty()) {
                    (true, _) => s.child(job.name().to_string()),
                    (false, false) => s
                        .tooltip(view::whole(job.command.clone()))
                        .child(job.title.clone()),
                    (false, true) => s
                        .font_family(ink.mono.clone())
                        .text_size(ink.mono_size)
                        .tooltip(view::whole(job.command.clone()))
                        .child(job.command.clone()),
                }
            });
            let time = div()
                .flex_none()
                .text_color(ink.mute)
                .child(ran(job.elapsed));
            let doing = job.command.lines().next().unwrap_or_default();
            let doing = (quiet && !job.title.is_empty() && !doing.is_empty()).then(|| {
                div()
                    .truncate()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(doing.to_string())
            });
            let head = h_flex()
                .gap(px(10.))
                .when(quiet, |s| {
                    s.flex_none()
                        .px(px(12.))
                        .py(ink.gap(10.))
                        .bg(ink.code)
                        .rounded(ink.round)
                })
                .child(view::spinner(ink.mute))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(h_flex().gap(px(10.)).child(name).child(time))
                        .children(doing),
                )
                .child(
                    Button::new(("keep-job", at))
                        .ghost()
                        .small()
                        .child(Icon::new(GIcon::Corner).size(px(15.)))
                        .tooltip("Keep in a corner")
                        .on_click(cx.listener(move |this, _, _, cx| this.keep_job(key, &kept, cx))),
                )
                .child(div().flex_none().child(stop));
            if quiet {
                return head.into_any_element();
            }
            let output = div()
                .id(("job-output", at))
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .min_h_0()
                .when(single, |s| s.flex_1())
                .when(!single, |s| s.max_h(px(260.)))
                .p(px(12.))
                .bg(ink.code)
                .rounded(ink.round)
                .text_color(ink.mute)
                .child(view::verbatim(("job-text", at), "", &job.output, cx));
            let output = crate::chat::quote::selectable(output, side, cx);
            v_flex()
                .gap(ink.gap(8.))
                .when(single, |s| s.flex_1().min_h_0())
                .when(!single, |s| s.flex_none())
                .child(head)
                .child(output)
                .into_any_element()
        });
        if team {
            let mut rest: Vec<_> = rows.collect();
            rest.extend(past.map(IntoElement::into_any_element));
            let pane = self.team_pane(side, agents, rest, ink, cx);
            return pane.unwrap_or_else(|| div().into_any_element());
        }
        v_flex()
            .id("jobs")
            .flex_1()
            .min_h_0()
            .px(px(20.))
            .pb(px(20.))
            .gap(ink.gap(20.))
            .overflow_y_scroll()
            .when(!agents.is_empty(), |s| {
                s.child(v_flex().flex_none().gap(ink.gap(8.)).children(agents))
            })
            .children(problem)
            .children(rows)
            .children(past)
            .into_any_element()
    }
}

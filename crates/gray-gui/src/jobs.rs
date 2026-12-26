use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Conv, Gray};
use crate::icons::GIcon;
use crate::model::{Kind, text_of};
use crate::remote;
use crate::theme::{Ink, px};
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
    pub fn ask_jobs(&mut self) {
        if !self.jobs.refused {
            self.post("jobs", json!({"type": "jobs"}));
        }
    }

    pub fn time_command(&mut self) {
        let waits = |t: &crate::model::Tool| !t.done && t.name == "bash";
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
        let Some(conv) = self.by_key(key) else { return };
        conv.jobs.take(row);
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
        let jobs = &self.conv_at(side).jobs.list;
        let showing = self.pane == Some("jobs") && !self.home && self.settings.is_none();
        if jobs.is_empty() || showing && self.jobs_side == side {
            return None;
        }
        let longest = jobs.iter().map(|j| j.elapsed).max().unwrap_or_default();
        let said = match jobs.as_slice() {
            [job] => job.name().to_string(),
            all => format!("{} background jobs", all.len()),
        };
        let line = h_flex()
            .id(("jobs-line", side))
            .px(px(14.))
            .gap(px(8.))
            .min_w_0()
            .cursor_pointer()
            .text_size(ink.size(13.))
            .text_color(ink.mute)
            .hover(|s| s.text_color(ink.text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.at = side;
                this.act(Act::Pane("jobs"), window, cx)
            }))
            .child(Icon::new(GIcon::SquareTerminal).size(px(14.)).flex_none())
            .child(div().min_w_0().truncate().child(said))
            .child(div().flex_none().child(ran(longest)))
            .child(Icon::new(GIcon::ChevronRight).size(px(12.)).flex_none());
        Some(line.into_any_element())
    }

    pub fn jobs_pane(&self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.grid.slots().any(|s| s == self.jobs_side);
        let side = if shown { self.jobs_side } else { 0 };
        let jobs = &self.conv_at(side).jobs;
        if jobs.list.is_empty() {
            let said = match jobs.refused {
                true => "This version of Gray cannot list background jobs",
                false => "No background jobs",
            };
            let here = !remote::far(&self.conv_at(side).cwd);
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
                .into_any_element();
        }
        let single = jobs.list.len() == 1;
        let rows = jobs.list.iter().enumerate().map(|(at, job)| {
            let id = job.id.clone();
            let stop = Button::new(("stop-job", at))
                .outline()
                .small()
                .rounded(ink.round)
                .label(if job.stopping { "Stopping" } else { "Stop" })
                .disabled(job.stopping)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::StopJob(id.clone()), window, cx)
                }));
            let scroll = jobs.scrolls.get(&job.id).cloned().unwrap_or_default();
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
                .map(|s| match job.output.is_empty() {
                    true => s.child("No output yet"),
                    false => s.child(view::verbatim(("job-text", at), "", &job.output, cx)),
                });
            let output = crate::quote::selectable(output, side, cx);
            v_flex()
                .gap(ink.gap(8.))
                .when(single, |s| s.flex_1().min_h_0())
                .when(!single, |s| s.flex_none())
                .child(
                    h_flex()
                        .gap(px(10.))
                        .child(div().id(("job-name", at)).min_w_0().truncate().map(|s| {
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
                        }))
                        .child(
                            div()
                                .flex_none()
                                .text_color(ink.mute)
                                .child(ran(job.elapsed)),
                        )
                        .child(div().flex_1())
                        .child(div().flex_none().child(stop)),
                )
                .child(output)
        });
        v_flex()
            .id("jobs")
            .flex_1()
            .min_h_0()
            .px(px(20.))
            .pb(px(20.))
            .gap(ink.gap(20.))
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }
}

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Conv, Gray};
use crate::model::text_of;
use crate::theme::{Ink, px};
use crate::view;

const EVERY: Duration = Duration::from_secs(1);
const LINES: usize = 200;

struct Job {
    id: String,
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
}

fn job(row: &Value) -> Job {
    let output = text_of(row, "output");
    let lines: Vec<&str> = output.trim_end().lines().collect();
    Job {
        id: text_of(row, "id"),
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

impl Jobs {
    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn shown(&self) -> Vec<(&str, &str)> {
        let all = self.list.iter();
        all.map(|j| (j.id.as_str(), j.output.as_str())).collect()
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
        let count = self.conv_at(side).jobs.count();
        if count == 0 || side == 0 && self.pane == Some("jobs") {
            return None;
        }
        let said = match count {
            1 => "1 background job".to_string(),
            n => format!("{n} background jobs"),
        };
        let line = h_flex().px(px(6.)).text_color(ink.mute);
        let line = match side {
            0 => line.child(
                Button::new("jobs-line")
                    .ghost()
                    .small()
                    .rounded(ink.round)
                    .text_color(ink.mute)
                    .label(said)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::Pane("jobs"), window, cx)),
                    ),
            ),
            _ => line.child(div().px(px(8.)).child(said)),
        };
        Some(line.into_any_element())
    }

    pub fn jobs_pane(&self, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let jobs = &self.conv_at(0).jobs;
        if jobs.list.is_empty() {
            let said = match jobs.refused {
                true => "This version of Gray cannot list background jobs",
                false => "No background jobs",
            };
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink.mute)
                .child(said)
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
                .font_family(ink.mono.clone())
                .text_size(ink.mono_size)
                .line_height(ink.mono_size * 1.6)
                .text_color(ink.mute)
                .child(match job.output.is_empty() {
                    true => "No output yet".to_string(),
                    false => job.output.clone(),
                });
            v_flex()
                .gap(ink.gap(8.))
                .when(single, |s| s.flex_1().min_h_0())
                .when(!single, |s| s.flex_none())
                .child(
                    h_flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .id(("job-name", at))
                                .min_w_0()
                                .truncate()
                                .map(|s| match job.command.is_empty() {
                                    true => s.child(job.id.clone()),
                                    false => s
                                        .font_family(ink.mono.clone())
                                        .text_size(ink.mono_size)
                                        .tooltip(view::whole(job.command.clone()))
                                        .child(job.command.clone()),
                                }),
                        )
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

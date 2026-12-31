use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::agents::follow;
use crate::agents::subagents::{self, Subagent};
use crate::app::{Act, Gray};
use crate::art::brands;
use crate::art::icons::GIcon;
use crate::chat::live::{self, FeedItem, FeedKind};
use crate::chat::model::Tool;
use crate::look::theme::{Ink, ink, px};
use crate::panes::float::{Panel, Showing};
use crate::panes::lens;
use crate::view;

pub struct Inspector {
    pub run: String,
    pub session: String,
    pub items: Vec<FeedItem>,
    pub stamp: Option<(u64, Option<SystemTime>)>,
    pub input: Entity<InputState>,
    pub sending: bool,
    pub list: ListState,
    folder: PathBuf,
    open: HashSet<String>,
    _sub: Subscription,
}

impl Gray {
    pub fn inspect_subagent(&mut self, run: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.subagents.iter().find(|s| s.run == run).cloned() else {
            return;
        };
        if self
            .pane_view
            .inspector
            .as_ref()
            .is_some_and(|i| i.run == found.run)
        {
            match self.in_front(Showing::Subagent) {
                true => self.close_float(Showing::Subagent, cx),
                false => self.surface(Showing::Subagent, cx),
            }
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Message subagent…"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.steer_inspected(window, cx);
            }
        });
        let session = found.session.clone();
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        self.pane_view.inspector = Some(Inspector {
            run: found.run.clone(),
            session: session.clone(),
            items: Vec::new(),
            stamp: None,
            input,
            sending: false,
            list,
            folder: PathBuf::new(),
            open: HashSet::new(),
            _sub: sub,
        });
        self.surface(Showing::Subagent, cx);
        self.refresh_inspector(cx);
        let run_id = found.run;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1200))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let same = this
                            .pane_view
                            .inspector
                            .as_ref()
                            .is_some_and(|i| i.run == run_id);
                        if same {
                            this.refresh_inspector(cx);
                        }
                        same
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub fn refresh_inspector(&mut self, cx: &mut Context<Self>) {
        let Some(insp) = self.pane_view.inspector.as_mut() else {
            return;
        };
        if let Some(sub) = self.subagents.iter().find(|s| s.run == insp.run)
            && !sub.session.is_empty()
            && insp.session != sub.session
        {
            insp.session = sub.session.clone();
            insp.stamp = None;
        }
        let session = insp.session.clone();
        if session.is_empty() {
            return;
        }
        let run = insp.run.clone();
        let prev = insp.stamp;
        let task = cx.background_executor().spawn(async move {
            let stamp = live::stamp(&session);
            if stamp == prev && stamp.is_some() {
                return None;
            }
            let items = live::feed(&session, 200);
            Some((stamp, items, live::folder(&session).unwrap_or_default()))
        });
        cx.spawn(async move |this, cx| {
            let Some((stamp, items, folder)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(insp) = this.pane_view.inspector.as_mut().filter(|i| i.run == run) {
                    insp.stamp = stamp;
                    insp.folder = folder;
                    let head = insp
                        .items
                        .iter()
                        .zip(&items)
                        .take_while(|(a, b)| a == b)
                        .count();
                    let tail = insp.items[head..]
                        .iter()
                        .rev()
                        .zip(items[head..].iter().rev())
                        .take_while(|(a, b)| a == b)
                        .count();
                    let (list, old) = (insp.list.clone(), insp.items.len());
                    follow::keep_place(&list, &insp.items, &items, || {
                        list.splice(head..old - tail, items.len() - tail - head);
                    });
                    insp.items = items;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn steer_inspected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(insp) = self.pane_view.inspector.as_mut() else {
            return;
        };
        if insp.sending {
            return;
        }
        let text = insp.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let run = insp.run.clone();
        let Some(sub) = self.subagents.iter().find(|s| s.run == run).cloned() else {
            return;
        };
        if !sub.managed {
            window.push_notification(
                Notification::new().message("This subagent cannot take messages."),
                cx,
            );
            return;
        }
        insp.sending = true;
        insp.list.set_follow_mode(FollowMode::Tail);
        insp.list.scroll_to_end();
        insp.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let cwd = self.conv().cwd.clone();
        let far = sub.machine.clone();
        let task = cx
            .background_executor()
            .spawn(async move { subagents::send_order(&sub, &cwd, Some(&text)) });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(insp) = this.pane_view.inspector.as_mut().filter(|i| i.run == run) {
                    insp.sending = false;
                }
                if let Err(err) = res {
                    crate::app::complain(err, window, cx);
                } else {
                    crate::chat::flash::show("Sent to subagent", cx);
                    if let Some(machine) = far {
                        this.ask_subagents(machine, cx);
                    }
                    this.refresh_inspector(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn inspector_item(&self, idx: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let Some(insp) = self.pane_view.inspector.as_ref() else {
            return div().into_any_element();
        };
        let Some(item) = insp.items.get(idx) else {
            return div().into_any_element();
        };
        let row = match item.kind {
            FeedKind::User => div()
                .px(px(10.))
                .py(px(6.))
                .rounded(ink.round)
                .bg(ink.pick)
                .text_size(ink.size(12.5))
                .text_color(ink.text)
                .child(item.text.clone())
                .into_any_element(),
            FeedKind::Tool => match &item.tool {
                Some(tool) => inspected(idx, tool, insp.open.contains(&tool.id), ink, cx),
                None => return div().into_any_element(),
            },
            FeedKind::Thinking => div()
                .text_size(ink.size(12.))
                .text_color(ink.mute)
                .italic()
                .child(item.text.clone())
                .into_any_element(),
            FeedKind::Reply => div()
                .text_size(ink.size(13.))
                .child(view::reply(("insp-md", idx), &item.text, &insp.folder, cx))
                .into_any_element(),
        };
        let images = &item.images;
        if images.is_empty() {
            return v_flex().min_w_0().pb(px(8.)).child(row).into_any_element();
        }
        let shown = lens::sized(images);
        let shown = self.thumbnails(format!("insp-{idx}"), shown, ink, cx);
        v_flex()
            .flex_none()
            .min_w_0()
            .pb(px(8.))
            .gap(px(6.))
            .child(row)
            .child(shown.pl(px(18.)))
            .into_any_element()
    }

    pub fn inspector_panel(&self, cx: &mut Context<Self>) -> Option<Panel> {
        let insp = self.pane_view.inspector.as_ref()?;
        let sub: Option<&Subagent> = self.subagents.iter().find(|s| s.run == insp.run);
        let ink = ink(cx);
        let name = sub
            .map(|s| s.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| insp.run.clone());
        let running = sub.is_some_and(|s| s.running);
        let managed = sub.is_some_and(|s| s.managed);
        let stopping = matches!(self.stopping.get(&insp.run), Some(None));
        let model = sub.map(|s| s.model.clone()).unwrap_or_default();
        let brand = sub.and_then(|s| s.brand());
        let time = sub.map(|s| s.time.clone()).unwrap_or_default();
        let activity = sub.map(|s| s.live_activity()).unwrap_or_default();
        let status = sub.map(|s| s.state().to_string()).unwrap_or_default();
        let task = sub.map(|s| s.about()).unwrap_or_default();
        let run_open = insp.run.clone();
        let run_stop = insp.run.clone();

        let title = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(match running {
                true => view::spinner(ink.mute).into_any_element(),
                false => Icon::new(sub.map_or(GIcon::Bot, |s| s.icon()))
                    .size(px(14.))
                    .text_color(if status == "Failed" { ink.del } else { ink.add })
                    .into_any_element(),
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(ink.size(13.))
                            .child(name),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .text_size(ink.size(11.))
                            .text_color(ink.mute)
                            .when(!model.is_empty(), |s| {
                                s.child(brands::logo(brand, 12., &ink))
                                    .child(div().min_w_0().truncate().child(model))
                            })
                            .when(!time.is_empty(), |s| s.child(div().flex_none().child(time))),
                    ),
            );
        let tools = h_flex()
            .flex_none()
            .gap(px(8.))
            .when(running && managed, |s| {
                s.child(
                    Button::new("insp-stop")
                        .flex_none()
                        .size(px(28.))
                        .p_0()
                        .border_0()
                        .rounded(ink.round)
                        .child(
                            div()
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(ink.round)
                                .bg(ink.del)
                                .when(stopping, |s| s.opacity(0.4))
                                .when(!stopping, |s| s.hover(|s| s.bg(ink.del.opacity(0.85))))
                                .child(Icon::new(GIcon::Square).size(px(20.)).text_color(ink.page)),
                        )
                        .tooltip(if stopping { "Stopping" } else { "Stop" })
                        .accessibility_label(if stopping { "Stopping" } else { "Stop" })
                        .disabled(stopping)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stop_subagents(this.at, vec![run_stop.clone()], cx);
                        })),
                )
            })
            .child(
                Button::new("insp-open")
                    .ghost()
                    .xsmall()
                    .child(Icon::new(GIcon::Columns).size(px(13.)).text_color(ink.mute))
                    .tooltip("Open in split view")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_float(Showing::Subagent, cx);
                        this.act(Act::Subagent(run_open.clone()), window, cx);
                    })),
            );

        let body: AnyElement = if insp.items.is_empty() {
            v_flex()
                .gap(px(6.))
                .text_size(ink.size(13.))
                .text_color(ink.mute)
                .when(!task.is_empty(), |s| {
                    s.child(div().text_color(ink.text).child(task))
                })
                .child(if running {
                    "Starting up…".to_string()
                } else if !status.is_empty() {
                    status
                } else {
                    "No output yet".to_string()
                })
                .into_any_element()
        } else {
            let state = insp.list.clone();
            v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(
                            list(
                                state.clone(),
                                cx.processor(|this, ix: usize, _, cx| {
                                    let ink = crate::look::theme::ink(cx);
                                    this.inspector_item(ix, &ink, cx)
                                }),
                            )
                            .size_full(),
                        )
                        .vertical_scrollbar(&state),
                )
                .into_any_element()
        };

        let body = v_flex()
            .flex_1()
            .min_h_0()
            .p(px(12.))
            .gap(px(8.))
            .child(body)
            .when(running && !activity.is_empty(), |s| {
                s.child(
                    h_flex()
                        .gap(px(6.))
                        .pt(px(4.))
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(view::spinner(ink.mute))
                        .child(div().min_w_0().truncate().child(activity)),
                )
            });

        let footer = managed.then(|| {
            h_flex()
                .flex_none()
                .p(px(8.))
                .gap(px(6.))
                .border_t(ink.edge)
                .border_color(ink.line)
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&insp.input)
                            .appearance(false)
                            .text_size(ink.size(13.)),
                    ),
                )
                .child(
                    Button::new("insp-send")
                        .ghost()
                        .xsmall()
                        .disabled(insp.sending || insp.input.read(cx).value().trim().is_empty())
                        .child(Icon::new(GIcon::ArrowUp).size(px(13.)).text_color(ink.text))
                        .tooltip("Message subagent")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.steer_inspected(window, cx);
                        })),
                )
        });

        Some(Panel {
            title: title.into_any_element(),
            tools: tools.into_any_element(),
            body: v_flex()
                .flex_1()
                .min_h_0()
                .child(body)
                .children(footer)
                .into_any_element(),
        })
    }
}

fn inspected(idx: usize, tool: &Tool, open: bool, ink: &Ink, cx: &mut Context<Gray>) -> AnyElement {
    let id = tool.id.clone();
    let mono = |s: Div| s.font_family(ink.mono.clone()).text_size(ink.size(11.5));
    let rows = tool.lines(0).into_iter().map(|(verb, title, about)| {
        let glyph = match verb {
            Some(_) => view::line_glyph(verb, &title, &about, ink),
            None => Icon::new(view::tool_icon(tool))
                .size(px(14.))
                .into_any_element(),
        };
        h_flex()
            .min_w_0()
            .gap(px(7.))
            .child(div().size(px(14.)).flex_none().child(glyph))
            .child(div().flex_none().text_color(ink.text).child(title))
            .child(mono(div().flex_1().min_w_0().truncate()).child(about))
    });
    let head = v_flex()
        .id(("insp-step", idx))
        .min_w_0()
        .gap(px(4.))
        .cursor_pointer()
        .hover(|s| s.text_color(ink.text))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(insp) = this.pane_view.inspector.as_mut() {
                if !insp.open.remove(&id) {
                    insp.open.insert(id.clone());
                }
                cx.notify();
            }
        }))
        .children(rows)
        .children(tool.fault().map(|fault| view::faulted(fault, ink)));
    let seen = if open { Vec::new() } else { tool.glimpse() };
    let subject = tool.subject();
    let detail = open.then(|| {
        let (asked, said) = (view::opening(&subject), view::shown(tool));
        let language = if tool.shell() { "bash" } else { "" };
        let part = || div().min_w_0().px(px(10.)).py(px(7.));
        v_flex()
            .min_w_0()
            .rounded(ink.round)
            .border(ink.edge)
            .border_color(ink.line)
            .bg(ink.code)
            .text_color(ink.text)
            .when(!asked.is_empty(), |s| {
                s.child(part().child(view::verbatim(("insp-asked", idx), language, asked, cx)))
            })
            .when(!said.is_empty(), |s| {
                s.child(
                    part()
                        .border_t_1()
                        .border_color(ink.line)
                        .child(view::verbatim(
                            ("insp-said", idx),
                            tool.language(),
                            said,
                            cx,
                        )),
                )
            })
    });
    v_flex()
        .flex_none()
        .min_w_0()
        .gap(px(4.))
        .text_size(ink.size(12.5))
        .text_color(ink.mute)
        .child(head)
        .when(!seen.is_empty(), |s| {
            let seen = seen.into_iter().map(|line| div().truncate().child(line));
            s.child(mono(v_flex().min_w_0().pl(px(21.))).children(seen))
        })
        .children(detail)
        .into_any_element()
}

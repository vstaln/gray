//! The wakes of a chat: the line under the message box, and the list it opens.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Gray, complain};
use crate::chat::live::{self, Wake};
use crate::extend::plugins;
use crate::look::theme::{Ink, ink, px};

const OFF: &str = "The gateway is off, so these run only while this chat is open. \
                   Start it with \u{201c}gray gateway install\u{201d}.";

/// The open list of wakes.
pub struct Waking {
    pub side: usize,
    gateway: bool,
    /// The wake whose Delete was pressed once: a second press deletes it.
    sure: Option<String>,
}

impl Gray {
    pub fn wakes_chip(&self, side: usize, on: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = self.conv_at(side).wake.clone()?;
        let open = self.waking.as_ref().is_some_and(|w| w.side == side);
        let trigger = Button::new(("wakes", side))
            .ghost()
            .small()
            .rounded(on.round)
            .text_size(on.size(12.))
            .text_color(on.mute)
            .px(px(8.))
            .tooltip("Show what wakes this chat")
            .label(said);
        let me = cx.weak_entity();
        Some(
            div()
                .flex_none()
                .child(
                    Popover::new(("wakes-list", side))
                        .anchor(Anchor::BottomRight)
                        .rounded(on.round)
                        .trigger(trigger)
                        .open(open)
                        .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                            this.waking = open.then(|| Waking {
                                side,
                                gateway: live::gateway_runs(),
                                sure: None,
                            });
                            if !open {
                                this.refocus(window, cx);
                            }
                            cx.notify();
                        }))
                        .content(move |_, _, cx| match me.upgrade() {
                            Some(gray) => gray.update(cx, |gray, cx| gray.wakes_card(side, cx)),
                            None => div().into_any_element(),
                        }),
                )
                .into_any_element(),
        )
    }

    fn wakes_card(&self, side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let wakes = &self.conv_at(side).wakes;
        let off = self.waking.as_ref().is_some_and(|w| !w.gateway);
        v_flex()
            .w(px(440.))
            .text_size(ink.size(14.))
            .child(
                v_flex()
                    .id("wakes-rows")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .children(
                        wakes
                            .iter()
                            .enumerate()
                            .map(|(i, wake)| self.wake_row(side, i, wake, &ink, cx)),
                    ),
            )
            .when(off && !wakes.is_empty(), |s| {
                s.child(
                    div()
                        .pt(ink.gap(10.))
                        .text_size(ink.size(13.))
                        .text_color(ink.warn)
                        .child(OFF),
                )
            })
            .when(wakes.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(ink.mute)
                        .child("Nothing wakes this chat any more."),
                )
            })
            .into_any_element()
    }

    fn wake_row(
        &self,
        side: usize,
        at: usize,
        wake: &Wake,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |name: &'static str, label: &'static str, verb: &'static str| {
            let id = wake.id.clone();
            Button::new((name, at))
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_wake(side, verb, &id, window, cx)
                }))
        };
        let sure = self.waking.as_ref().and_then(|w| w.sure.as_ref()) == Some(&wake.id);
        let id = wake.id.clone();
        let ask = Button::new(("wake-ask", at))
            .ghost()
            .small()
            .label("Delete")
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(waking) = &mut this.waking {
                    waking.sure = Some(id.clone());
                }
                cx.notify();
            }));
        let when = match &wake.repeats {
            Some(every) => format!("{} \u{b7} {every}", wake.when()),
            None => wake.when(),
        };
        let told = wake.trouble.as_deref().unwrap_or(&wake.prompt);
        let color = match wake.trouble {
            Some(_) => ink.del,
            None => ink.mute,
        };
        v_flex()
            .py(ink.gap(8.))
            .gap(ink.gap(2.))
            .when(at > 0, |s| s.border_t(ink.edge).border_color(ink.line))
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(wake.name.clone()))
                    .child(div().flex_none().text_color(ink.mute).child(when)),
            )
            .when(told != wake.name && !told.is_empty(), |s| {
                s.child(
                    div()
                        .text_size(ink.size(13.))
                        .text_color(color)
                        .line_clamp(2)
                        .child(told.to_string()),
                )
            })
            .child(
                h_flex()
                    .ml(px(-8.))
                    .child(button("wake-run", "Run now", "run").disabled(wake.paused))
                    .child(match wake.paused {
                        true => button("wake-resume", "Resume", "resume"),
                        false => button("wake-pause", "Pause", "pause"),
                    })
                    .child(match sure {
                        true => button("wake-remove", "Delete for good", "remove").danger(),
                        false => ask,
                    }),
            )
    }

    fn change_wake(
        &mut self,
        side: usize,
        verb: &'static str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conv = self.conv_at(side);
        let (cwd, session, id) = (conv.cwd.clone(), conv.session.clone(), id.to_string());
        let task = cx.background_executor().spawn(async move {
            plugins::ask("gateway", &cwd, session.as_deref(), &["cron", verb, &id])
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(why) = task.await {
                let _ = this.update_in(cx, |_, window, cx| complain(why, window, cx));
            }
        })
        .detach();
    }
}

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::{Input, MoveDown, MoveUp, Textarea};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{self, Act, Gray, Kinds, folder_name};
use crate::icons::GIcon;
use crate::model::{Item, Kind, Level, Row, Tool, age, text_of};
use crate::theme::{Ink, Look, Mode, PALETTES, hex, ink};

const COLUMN: f32 = 748.;
const NARROW: f32 = 760.;

fn markdown(id: impl Into<ElementId>, text: &str, cx: &App) -> TextView {
    let ink = ink(cx);
    let code = StyleRefinement::default()
        .bg(ink.side)
        .border_1()
        .border_color(ink.line)
        .rounded(px(8.))
        .p(px(12.))
        .text_size(px(12.))
        .line_height(px(19.));
    let style = TextViewStyle {
        is_dark: cx.theme().mode.is_dark(),
        highlight_theme: cx.theme().highlight_theme.clone(),
        ..TextViewStyle::default()
    }
    .paragraph_gap(rems(0.75))
    .heading_font_size(|level, _| match level {
        1 => px(19.),
        2 => px(17.),
        3 => px(15.),
        _ => px(14.),
    })
    .code_block(code)
    .table(
        StyleRefinement::default()
            .bg(cx.theme().background)
            .rounded(px(8.)),
    );
    TextView::markdown(id, text.to_string())
        .style(style)
        .selectable(true)
}

fn verbatim(id: impl Into<ElementId>, language: &str, text: &str, cx: &App) -> TextView {
    let longest = text
        .lines()
        .map(|l| l.trim_start())
        .map(|l| l.len() - l.trim_start_matches('`').len())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let plain = StyleRefinement::default()
        .bg(transparent_black())
        .border_0()
        .p_0()
        .text_size(px(12.))
        .line_height(px(19.));
    let style = TextViewStyle {
        is_dark: cx.theme().mode.is_dark(),
        highlight_theme: cx.theme().highlight_theme.clone(),
        ..TextViewStyle::default()
    }
    .paragraph_gap(rems(0.))
    .code_block(plain);
    TextView::markdown(
        id,
        format!("{fence}{language}\n{}\n{fence}", text.trim_end()),
    )
    .style(style)
    .code_block_actions(|_, _, _| Empty)
    .selectable(true)
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(|l| l.trim().trim_matches(['*', '#', '`']).trim())
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .chars()
        .take(240)
        .collect()
}

fn tool_icon(tool: &Tool) -> GIcon {
    let name = tool.name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["bash", "shell", "exec"]) {
        GIcon::SquareTerminal
    } else if has(&["edit", "write", "patch"]) {
        GIcon::FileText
    } else if has(&["search", "grep", "glob", "find"]) {
        GIcon::Search
    } else if has(&["fetch", "web", "browser", "url"]) {
        GIcon::ExternalLink
    } else if has(&["read", "file", "view"]) {
        GIcon::File
    } else if has(&["agent", "task"]) {
        GIcon::Bot
    } else {
        GIcon::Settings
    }
}

fn dot(color: Hsla) -> Div {
    div()
        .size(px(2.))
        .mx(px(2.))
        .flex_none()
        .rounded_full()
        .bg(color)
}

impl Gray {
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let current = self.conv().session.clone();
        let mut body = v_flex()
            .id("sessions")
            .flex_1()
            .min_h_0()
            .px(px(6.))
            .pb(px(12.))
            .overflow_y_scroll();
        for (cwd, ids) in self.folders() {
            let open = self.expanded.contains(&cwd);
            let shown = if open { ids.len() } else { 5 };
            let place = cwd.clone();
            let key = cwd.display().to_string();
            body = body.child(
                h_flex()
                    .group("folder")
                    .h(px(28.))
                    .mt(px(14.))
                    .pl(px(10.))
                    .pr(px(4.))
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(ink.third)
                    .child(Icon::new(GIcon::Folder).size(px(14.)))
                    .child(div().flex_1().min_w_0().truncate().child(folder_name(&cwd)))
                    .child(
                        div()
                            .invisible()
                            .group_hover("folder", |s| s.visible())
                            .child(
                                Button::new(SharedString::from(format!("new-{key}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(GIcon::Plus)
                                    .tooltip("New session here")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.act(Act::NewIn(place.clone()), window, cx)
                                    })),
                            ),
                    ),
            );
            let total = ids.len();
            for i in ids.into_iter().take(shown) {
                let session = &self.sessions[i];
                let id = session.id.clone();
                let active = current.as_deref() == Some(&session.id);
                let conv = self.of_session(&session.id);
                let running = conv.is_some_and(|c| c.running && c.ask.is_none());
                let waiting = conv.is_some_and(|c| c.unread || c.ask.is_some());
                body = body.child(
                    h_flex()
                        .id(SharedString::from(format!("s-{}", session.id)))
                        .h(px(30.))
                        .flex_none()
                        .pl(px(32.))
                        .pr(px(10.))
                        .gap(px(8.))
                        .rounded(px(6.))
                        .text_size(px(13.))
                        .cursor_pointer()
                        .text_color(if active { ink.primary } else { ink.second })
                        .when(active, |s| s.bg(ink.active))
                        .when(!active, |s| s.hover(|s| s.bg(ink.hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(Act::Open(id.clone()), window, cx)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(session.title.clone()),
                        )
                        .when(running, |s| {
                            s.child(Spinner::new().xsmall().color(ink.third))
                        })
                        .when(!running && !waiting, |s| {
                            s.child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(ink.caption)
                                    .child(age(session.at)),
                            )
                        })
                        .when(waiting && !running, |s| {
                            s.child(div().size(px(6.)).flex_none().rounded_full().bg(ink.accent))
                        }),
                );
            }
            if total > 5 {
                body = body.child(
                    h_flex()
                        .id(SharedString::from(format!("more-{key}")))
                        .h(px(26.))
                        .flex_none()
                        .px(px(32.))
                        .rounded(px(6.))
                        .text_size(px(12.))
                        .text_color(ink.caption)
                        .cursor_pointer()
                        .hover(|s| s.text_color(ink.second))
                        .child(if open {
                            "Show fewer".to_string()
                        } else {
                            format!("{} more", total - 5)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded.remove(&cwd) {
                                this.expanded.insert(cwd.clone());
                            }
                            cx.notify();
                        })),
                );
            }
        }
        v_flex()
            .w(px(268.))
            .h_full()
            .flex_none()
            .child(
                h_flex()
                    .h(px(52.))
                    .flex_none()
                    .pl(px(18.))
                    .pr(px(10.))
                    .gap(px(2.))
                    .child(
                        svg()
                            .path("icons/gray-logo.svg")
                            .size(px(18.))
                            .text_color(ink.primary),
                    )
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "hide",
                        GIcon::PanelLeft,
                        "Hide sidebar",
                        Act::Sidebar,
                        cx,
                    )),
            )
            .child(
                v_flex()
                    .flex_none()
                    .px(px(6.))
                    .child(self.nav("new", GIcon::Plus, "New session", Act::New, cx))
                    .child(self.nav(
                        "search",
                        GIcon::Search,
                        "Search",
                        Act::Pick(Kinds::Everything),
                        cx,
                    )),
            )
            .child(body)
            .child(div().flex_none().p(px(6.)).child(self.nav(
                "appearance",
                GIcon::Moon,
                "Appearance",
                Act::Appearance,
                cx,
            )))
    }

    fn nav(
        &self,
        id: &'static str,
        icon: GIcon,
        label: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        h_flex()
            .id(id)
            .h(px(32.))
            .px(px(10.))
            .gap(px(8.))
            .rounded(px(6.))
            .text_size(px(13.))
            .text_color(ink.second)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover).text_color(ink.primary))
            .child(Icon::new(icon).size(px(14.)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    fn appearance(&self, docked: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tuning {
            return None;
        }
        let ink = ink(cx);
        let look = self.look;
        let dark = cx.theme().mode.is_dark();
        let mut modes = h_flex()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(9.))
            .bg(ink.active);
        for mode in Mode::ALL {
            let on = mode == look.mode;
            modes = modes.child(
                div()
                    .id(mode.name())
                    .flex_1()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .text_color(if on { ink.primary } else { ink.third })
                    .when(on, |s| s.bg(ink.base).shadow_xs())
                    .when(!on, |s| s.hover(|s| s.text_color(ink.primary)))
                    .child(mode.name())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::Look(Look { mode, ..look }), window, cx)
                    })),
            );
        }
        let mut palettes = v_flex().pt(px(6.));
        for (palette, p) in PALETTES.iter().enumerate() {
            let shade = p.shade(dark);
            palettes = palettes.child(
                h_flex()
                    .id(p.name)
                    .h(px(36.))
                    .px(px(6.))
                    .gap(px(10.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .child(
                        h_flex()
                            .w(px(34.))
                            .h(px(22.))
                            .flex_none()
                            .justify_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(hex(shade.line))
                            .bg(hex(shade.background))
                            .child(div().size(px(8.)).rounded_full().bg(hex(shade.accent))),
                    )
                    .child(div().flex_1().child(p.name))
                    .when(palette == look.palette, |s| {
                        s.child(Icon::new(GIcon::Check).size(px(14.)).text_color(ink.accent))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(Act::Look(Look { palette, ..look }), window, cx)
                    })),
            );
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(
                    v_flex()
                        .absolute()
                        .left(px(8.))
                        .bottom(px(if docked { 46. } else { 8. }))
                        .w(px(252.))
                        .p(px(6.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.raised)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(modes)
                        .child(palettes),
                )
                .into_any_element(),
        )
    }

    fn icon_button(
        &self,
        id: &'static str,
        icon: GIcon,
        about: &'static str,
        act: Act,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .tooltip(about)
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
    }

    fn topbar(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let (added, removed) = self.stats;
        let hidden = !wide || !self.sidebar;
        h_flex()
            .h(px(48.))
            .flex_none()
            .pl(px(if hidden { 10. } else { 24. }))
            .pr(px(12.))
            .gap(px(4.))
            .when(hidden, |s| {
                s.when(wide, |s| {
                    s.child(self.icon_button(
                        "sidebar",
                        GIcon::PanelLeft,
                        "Show sidebar",
                        Act::Sidebar,
                        cx,
                    ))
                })
                .child(self.icon_button(
                    "search-top",
                    GIcon::Search,
                    "Search",
                    Act::Pick(Kinds::Everything),
                    cx,
                ))
                .child(self.icon_button(
                    "new-top",
                    GIcon::Plus,
                    "New session",
                    Act::New,
                    cx,
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(ink.second)
                    .when(hidden, |s| s.pl(px(8.)))
                    .child(self.title()),
            )
            .when(self.changes.is_some(), |s| {
                s.child(
                    h_flex()
                        .id("changes")
                        .h(px(28.))
                        .px(px(10.))
                        .gap(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .font_family(ink.mono.clone())
                        .text_size(px(12.))
                        .when(self.changes_open, |s| s.bg(ink.active))
                        .hover(|s| s.bg(ink.hover))
                        .child(div().text_color(ink.success).child(format!("+{added}")))
                        .child(div().text_color(ink.danger).child(format!("−{removed}")))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.act(Act::Changes, window, cx)),
                        ),
                )
            })
    }

    fn row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let previous = ix.checked_sub(1).and_then(|i| self.rows.get(i)).copied();
        let conv = self.conv();
        let step = |row: Row| match row {
            Row::Item(t, i) => conv.turns[t]
                .items
                .get(i)
                .is_some_and(|i| matches!(i.kind, Kind::Thinking(_) | Kind::Tool(_))),
            _ => false,
        };
        let gap = match row {
            Row::Foot(_) => 6.,
            Row::Item(t, i) if matches!(conv.turns[t].items[i].kind, Kind::User { .. }) => 28.,
            _ if step(row) && previous.is_some_and(step) => 4.,
            _ if step(row) && matches!(previous, Some(Row::Head(_))) => 6.,
            _ => 14.,
        };
        let body = match row {
            Row::Head(t) => self.head(t, &ink, cx),
            Row::Item(t, i) => self.item(t, i, &ink, cx),
            Row::Foot(t) => {
                let answer = conv.turns[t].answer();
                h_flex()
                    .ml(px(-6.))
                    .child(
                        Button::new(("copy", t))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Copy).text_color(ink.third))
                            .tooltip("Copy")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(answer.clone()))
                            }),
                    )
                    .into_any_element()
            }
            Row::Queued(q) => bubble(&conv.queued[q].text, &conv.queued[q].files, &ink)
                .opacity(0.5)
                .into_any_element(),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .pt(px(if ix == 0 { 12. } else { gap }))
            .when(ix + 1 == self.rows.len(), |s| s.pb(px(28.)))
            .child(div().w_full().max_w(px(COLUMN)).min_w_0().child(body))
            .into_any_element()
    }

    fn head(&self, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let turn = &self.conv().turns[t];
        let steps = turn
            .items
            .iter()
            .any(|i| matches!(i.kind, Kind::Thinking(_) | Kind::Tool(_)));
        h_flex()
            .id(("head", t))
            .h(px(24.))
            .gap(px(6.))
            .text_color(ink.third)
            .child(turn.headline())
            .when(turn.running, |s| {
                s.child(Spinner::new().xsmall().color(ink.third))
            })
            .when(steps, |s| {
                s.cursor_pointer()
                    .hover(|s| s.text_color(ink.second))
                    .child(
                        Icon::new(if turn.open {
                            GIcon::ChevronDown
                        } else {
                            GIcon::ChevronRight
                        })
                        .size(px(14.)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(Row::Head(t), cx)))
            })
            .into_any_element()
    }

    fn item(&self, t: usize, i: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let conv = self.conv();
        let item: &Item = &conv.turns[t].items[i];
        let id = |what: &str| {
            let session = conv.session.as_deref().unwrap_or("new");
            SharedString::from(format!("{what}-{session}-{t}-{i}"))
        };
        match &item.kind {
            Kind::User { text, files } => bubble(text, files, ink).into_any_element(),
            Kind::Text(text) => div()
                .line_height(px(24.))
                .child(markdown(id("text"), text, cx))
                .into_any_element(),
            Kind::Compacted => h_flex()
                .gap(px(12.))
                .text_size(px(12.))
                .text_color(ink.caption)
                .child(div().h(px(1.)).flex_1().bg(ink.line))
                .child("Context compacted")
                .child(div().h(px(1.)).flex_1().bg(ink.line))
                .into_any_element(),
            Kind::Notice { level, text } => div()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(match level {
                    Level::Error => ink.danger,
                    Level::Warn => ink.accent,
                    Level::Info => ink.second,
                })
                .child(if *level == Level::Info && text.contains('\n') {
                    verbatim(id("notice"), "", text, cx).into_any_element()
                } else {
                    div().child(text.clone()).into_any_element()
                })
                .into_any_element(),
            Kind::Thinking(text) => {
                let live = conv.turns[t].running && i + 1 == conv.turns[t].items.len();
                let glyph = if live {
                    Spinner::new().xsmall().color(ink.third).into_any_element()
                } else {
                    Icon::new(GIcon::Star).size(px(14.)).into_any_element()
                };
                let title = if live { "Thinking" } else { "Thought" };
                let detail = div()
                    .pl(px(22.))
                    .pt(px(4.))
                    .text_color(ink.third)
                    .text_size(px(13.))
                    .line_height(px(21.))
                    .child(markdown(id("think"), text, cx))
                    .into_any_element();
                self.step(
                    t,
                    i,
                    glyph,
                    title.into(),
                    first_line(text),
                    item.open,
                    detail,
                    ink,
                    cx,
                )
            }
            Kind::Tool(tool) => {
                let glyph = if !tool.done {
                    Spinner::new().xsmall().color(ink.third).into_any_element()
                } else if tool.failed {
                    Icon::new(GIcon::CircleX)
                        .size(px(14.))
                        .text_color(ink.danger)
                        .into_any_element()
                } else {
                    Icon::new(tool_icon(tool)).size(px(14.)).into_any_element()
                };
                let subject = tool.subject();
                let shell = tool.title() == "Run" && !subject.is_empty();
                let mut text = match &tool.args {
                    Value::Object(map) if map.len() > 1 => map
                        .iter()
                        .map(|(k, v)| match v {
                            Value::String(s) if s.contains('\n') => format!("{k}:\n{s}"),
                            Value::String(s) => format!("{k}: {s}"),
                            _ => format!("{k}: {v}"),
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => subject.clone(),
                };
                if shell {
                    text.clear();
                }
                if !tool.output.trim().is_empty() {
                    text = format!("{text}\n\n{}", tool.output.trim_matches('\n'));
                }
                if let Some(code) = tool.exit.filter(|c| *c != 0) {
                    text = format!("{text}\n\nexit {code}");
                }
                let detail = div()
                    .id(id("detail"))
                    .my(px(4.))
                    .py(px(12.))
                    .px(px(16.))
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.side)
                    .text_color(ink.second)
                    .when(shell, |s| {
                        s.child(verbatim(id("command"), "bash", &subject, cx))
                    })
                    .when(shell && !text.trim().is_empty(), |s| {
                        s.child(div().h(px(10.)))
                    })
                    .when(!text.trim().is_empty(), |s| {
                        s.child(verbatim(id("output"), "", text.trim_matches('\n'), cx))
                    })
                    .into_any_element();
                self.step(
                    t,
                    i,
                    glyph,
                    tool.title(),
                    first_line(&subject),
                    item.open,
                    detail,
                    ink,
                    cx,
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &self,
        t: usize,
        i: usize,
        glyph: AnyElement,
        title: String,
        summary: String,
        open: bool,
        detail: AnyElement,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chevron = Icon::new(if open {
            GIcon::ChevronDown
        } else {
            GIcon::ChevronRight
        })
        .size(px(14.));
        let slot = || {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
        };
        v_flex()
            .child(
                h_flex()
                    .id(SharedString::from(format!("step-{t}-{i}")))
                    .group("step")
                    .h(px(24.))
                    .min_w_0()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(if open { ink.second } else { ink.third })
                    .hover(|s| s.text_color(ink.second))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(Row::Item(t, i), cx)))
                    .child(
                        div()
                            .relative()
                            .size(px(16.))
                            .flex_none()
                            .child(slot().group_hover("step", |s| s.invisible()).child(glyph))
                            .child(
                                slot()
                                    .invisible()
                                    .group_hover("step", |s| s.visible())
                                    .child(chevron),
                            ),
                    )
                    .child(div().flex_none().child(title))
                    .when(!summary.is_empty(), |s| {
                        s.child(dot(ink.caption)).child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(ink.mono.clone())
                                .text_size(px(12.))
                                .child(summary),
                        )
                    }),
            )
            .when(open, |s| s.child(detail))
            .into_any_element()
    }

    fn choices_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picker.as_ref()?;
        let mut body = v_flex()
            .id("choices")
            .max_h(px(320.))
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .p(px(6.));
        for (i, choice) in picker.shown.iter().enumerate() {
            let act = choice.act.clone();
            body = body.child(
                h_flex()
                    .id(("choice", i))
                    .h(px(32.))
                    .flex_none()
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(6.))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .when(i == picker.at, |s| s.bg(ink.active))
                    .when(i != picker.at, |s| s.hover(|s| s.bg(ink.hover)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
                    .child(Icon::new(choice.icon).size(px(14.)).text_color(ink.third))
                    .child(div().min_w_0().truncate().child(choice.title.clone()))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.45))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ink.caption)
                            .child(choice.detail.clone()),
                    ),
            );
        }
        Some(body.into_any_element())
    }

    fn chip(
        &self,
        id: &'static str,
        label: String,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(id)
            .h(px(28.))
            .max_w(px(220.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(ink.third)
            .cursor_pointer()
            .hover(|s| s.bg(ink.hover).text_color(ink.second))
            .child(div().truncate().child(label))
            .child(Icon::new(GIcon::ChevronDown).size(px(10.)).flex_none())
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
    }

    fn composer(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv();
        let blank = conv.session.is_none() && conv.turns.is_empty();
        let empty = self.composer.read(cx).value().trim().is_empty() && conv.files.is_empty();
        let stop = conv.running && empty;
        let entity = cx.entity();
        let mut files = h_flex().flex_wrap().gap(px(8.)).px(px(12.)).pt(px(12.));
        for (i, path) in conv.files.iter().enumerate() {
            files = files.child(
                div()
                    .id(("file", i))
                    .group("file")
                    .relative()
                    .child(
                        img(path.clone())
                            .size(px(56.))
                            .rounded(px(8.))
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .invisible()
                            .group_hover("file", |s| s.visible())
                            .child(
                                Button::new(("drop", i))
                                    .xsmall()
                                    .icon(GIcon::Close)
                                    .tooltip("Remove")
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.detach(i, cx)),
                                    ),
                            ),
                    ),
            );
        }
        let bar = h_flex()
            .px(px(8.))
            .pb(px(8.))
            .gap(px(2.))
            .child(self.icon_button("attach", GIcon::Plus, "Attach", Act::Attach, cx))
            .when(blank, |s| {
                s.child(self.chip("folder", folder_name(&conv.cwd), Kinds::Folders, &ink, cx))
            })
            .child(div().flex_1())
            .when_some(conv.context.filter(|c| *c >= 0.5), |s, used| {
                s.child(
                    div()
                        .px(px(6.))
                        .text_size(px(12.))
                        .text_color(if used > 0.85 { ink.accent } else { ink.caption })
                        .child(format!("{:.0}% full", used * 100.)),
                )
            })
            .when(!conv.model.is_empty(), |s| {
                s.child(self.chip("model", self.model_name(), Kinds::Models, &ink, cx))
            })
            .when(!conv.effort.is_empty() && !self.efforts().is_empty(), |s| {
                s.child(self.chip("effort", conv.effort.clone(), Kinds::Efforts, &ink, cx))
            })
            .child(if stop {
                self.icon_button("stop", GIcon::Square, "Stop", Act::Stop, cx)
                    .primary()
                    .rounded(px(8.))
            } else {
                Button::new("send")
                    .primary()
                    .small()
                    .rounded(px(8.))
                    .icon(GIcon::ArrowUp)
                    .tooltip("Send")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
            });
        let inline = self
            .picker
            .as_ref()
            .is_some_and(|p| p.kind.inline() && !p.shown.is_empty());
        div()
            .relative()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(ink.line)
                    .bg(ink.raised)
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(6.), black().opacity(0.07)).blur_radius(px(20.)),
                    ])
                    .when(!conv.files.is_empty(), |s| s.child(files))
                    .child(
                        div().px(px(6.)).pt(px(8.)).pb(px(4.)).child(
                            Textarea::new(&self.composer)
                                .appearance(false)
                                .aria_label("Message")
                                .on_paste(move |item, window, cx| {
                                    entity.update(cx, |this, cx| this.paste(item, window, cx))
                                }),
                        ),
                    )
                    .child(bar),
            )
            .when(inline, |s| {
                s.child(
                    div()
                        .absolute()
                        .bottom_full()
                        .left_0()
                        .right_0()
                        .mb(px(8.))
                        .occlude()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.raised)
                        .shadow_lg()
                        .children(self.choices_list(cx)),
                )
            })
            .into_any_element()
    }

    fn question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let ask = self.conv().ask.as_ref()?;
        let question = ask.questions.get(ask.at)?;
        let options = question["options"].as_array().cloned().unwrap_or_default();
        let multi = question["multi"] == true;
        let typing = options.is_empty() || question["no_other"] != true;
        let detail = text_of(question, "detail");
        let mut body = v_flex()
            .id("ask")
            .track_focus(&self.ask_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.ask_key(&ev.keystroke.key, window, cx)
            }))
            .w_full()
            .p(px(14.))
            .gap(px(10.))
            .rounded(px(14.))
            .border_1()
            .border_color(ink.line)
            .bg(ink.raised)
            .child(
                div()
                    .line_height(px(22.))
                    .child(text_of(question, "question")),
            );
        if !detail.is_empty() {
            body = body.child(
                div()
                    .id("ask-detail")
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .bg(ink.side)
                    .p(px(10.))
                    .text_color(ink.second)
                    .child(verbatim(
                        SharedString::from(format!("ask-{}", ask.id)),
                        "",
                        &detail,
                        cx,
                    )),
            );
        }
        let mut list = v_flex().gap(px(2.));
        for (i, option) in options.iter().enumerate() {
            let label = text_of(option, "label");
            let about = text_of(option, "description");
            let on = ask.picked.contains(&label);
            let choice = label.clone();
            list = list.child(
                h_flex()
                    .id(("option", i))
                    .min_h(px(34.))
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .when(i == ask.cursor, |s| s.bg(ink.active))
                    .hover(|s| s.bg(ink.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_answer(&choice, window, cx)
                    }))
                    .when(multi, |s| {
                        s.child(
                            div()
                                .size(px(16.))
                                .flex_none()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(ink.caption)
                                .when(on, |s| s.child(Icon::new(GIcon::Check).size(px(12.)))),
                        )
                    })
                    .child(div().flex_none().child(label))
                    .child(div().min_w_0().text_color(ink.third).child(about)),
            );
        }
        Some(
            body.when(!options.is_empty(), |s| s.child(list))
                .when(typing || multi, |s| {
                    s.child(
                        h_flex()
                            .gap(px(8.))
                            .when(typing, |s| {
                                s.child(
                                    div()
                                        .flex_1()
                                        .child(Input::new(&self.reply).aria_label("Your answer")),
                                )
                            })
                            .when(!typing, |s| s.child(div().flex_1()))
                            .child(Button::new("answer").primary().label("Answer").on_click(
                                cx.listener(|this, _, window, cx| this.answer(None, window, cx)),
                            )),
                    )
                })
                .into_any_element(),
        )
    }

    fn dock(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let conv = self.conv();
        let setup = self.unconfigured && conv.trouble.is_none();
        v_flex()
            .w_full()
            .max_w(px(COLUMN))
            .gap(px(8.))
            .when_some(conv.trouble.clone(), |s, trouble| {
                s.child(
                    div()
                        .px(px(4.))
                        .text_size(px(13.))
                        .text_color(ink.danger)
                        .child(trouble),
                )
            })
            .when(setup, |s| {
                s.child(
                    div()
                        .px(px(4.))
                        .text_size(px(13.))
                        .text_color(ink.accent)
                        .child("Run gray in a terminal to connect a model."),
                )
            })
            .child(self.question(cx).unwrap_or_else(|| self.composer(cx)))
    }

    fn conversation(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv();
        if conv.loading {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new().small().color(ink.third))
                .into_any_element();
        }
        if self.rows.is_empty() {
            return v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px(px(24.))
                .pb(px(72.))
                .gap(px(28.))
                .child(
                    svg()
                        .path("icons/gray-logo.svg")
                        .size(px(36.))
                        .text_color(ink.primary),
                )
                .child(self.dock(cx))
                .into_any_element();
        }
        let away = !self.list.is_following_tail() && self.list.is_scrolled_to_end() == Some(false);
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(
                            self.list.clone(),
                            cx.processor(|this, ix: usize, _, cx| this.row(ix, cx)),
                        )
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.list)
                    .when(away, |s| {
                        s.child(
                            h_flex()
                                .absolute()
                                .bottom(px(8.))
                                .left_0()
                                .right_0()
                                .justify_center()
                                .child(
                                    Button::new("latest")
                                        .small()
                                        .rounded(px(999.))
                                        .icon(GIcon::ArrowDown)
                                        .tooltip("Latest")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.list.set_follow_mode(FollowMode::Tail);
                                            this.list.scroll_to_end();
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .justify_center()
                    .px(px(24.))
                    .pb(px(20.))
                    .child(self.dock(cx)),
            )
            .into_any_element()
    }

    fn pane(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        v_flex()
            .size_full()
            .border_l_1()
            .border_color(ink.line)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_none()
                    .pl(px(16.))
                    .pr(px(10.))
                    .justify_between()
                    .text_size(px(13.))
                    .text_color(ink.second)
                    .child("Changes")
                    .child(self.icon_button(
                        "close-changes",
                        GIcon::Close,
                        "Close",
                        Act::Changes,
                        cx,
                    )),
            )
            .child(match &self.changes {
                Some(state) => Diff::new(state)
                    .soft_wrap(true)
                    .flex_1()
                    .min_h_0()
                    .into_any_element(),
                None => div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(ink.caption)
                    .child("No changes")
                    .into_any_element(),
            })
    }

    fn overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picker.as_ref().filter(|p| !p.kind.inline())?;
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(96.))
                .px(px(24.))
                .bg(black().opacity(if cx.theme().mode.is_dark() { 0.5 } else { 0.24 }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(560.))
                        .rounded(px(14.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.raised)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(6.))
                                .border_b_1()
                                .border_color(ink.line)
                                .child(Input::new(&self.search).appearance(false)),
                        )
                        .when(!picker.shown.is_empty(), |s| {
                            s.children(self.choices_list(cx))
                        }),
                )
                .into_any_element(),
        )
    }
}

fn bubble(text: &str, files: &[std::path::PathBuf], ink: &Ink) -> Div {
    let mut pictures = h_flex().flex_wrap().justify_end().gap(px(8.));
    for path in files {
        pictures = pictures.child(
            img(path.clone())
                .max_w(px(220.))
                .max_h(px(160.))
                .rounded(px(10.)),
        );
    }
    v_flex()
        .w_full()
        .items_end()
        .gap(px(8.))
        .when(!files.is_empty(), |s| s.child(pictures))
        .when(!text.is_empty(), |s| {
            s.child(
                div()
                    .max_w(relative(0.78))
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(14.))
                    .bg(ink.active)
                    .line_height(px(22.))
                    .child(text.to_string()),
            )
        })
}

impl Render for Gray {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let wide = window.viewport_size().width >= px(NARROW);
        let docked = self.sidebar && wide;
        let main = v_flex()
            .size_full()
            .min_w_0()
            .child(self.topbar(wide, cx))
            .child(self.conversation(cx));
        let stage = match (self.changes_open, wide) {
            (false, _) => main.into_any_element(),
            (true, false) => self.pane(cx).into_any_element(),
            (true, true) => h_resizable("stage")
                .child(
                    resizable_panel()
                        .size_range(px(360.)..px(4000.))
                        .child(main),
                )
                .child(
                    resizable_panel()
                        .size(px(460.))
                        .size_range(px(300.)..px(1200.))
                        .child(self.pane(cx)),
                )
                .into_any_element(),
        };
        div()
            .relative()
            .size_full()
            .flex()
            .bg(if docked { ink.side } else { ink.base })
            .text_color(ink.primary)
            .text_size(px(14.))
            .font_family(cx.theme().font_family.clone())
            .on_action(cx.listener(|this, _: &app::Palette, window, cx| {
                this.open_picker(Kinds::Everything, window, cx)
            }))
            .on_action(cx.listener(|this, _: &app::Models, window, cx| {
                this.open_picker(Kinds::Models, window, cx)
            }))
            .on_action(cx.listener(|this, _: &app::OpenFolder, window, cx| {
                this.open_picker(Kinds::Folders, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &app::NewSession, window, cx| this.act(Act::New, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &app::Sidebar, window, cx| {
                    this.act(Act::Sidebar, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &app::Changes, window, cx| {
                    this.act(Act::Changes, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &app::NextSession, window, cx| {
                this.step_session(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &app::PreviousSession, window, cx| {
                this.step_session(-1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &app::Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &app::Complete, window, cx| {
                if this.picker.is_some() {
                    this.complete(window, cx);
                } else {
                    window.focus_next(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.move_pick(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.move_pick(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach(paths.paths(), window, cx)
            }))
            .when(docked, |s| s.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(docked, |s| s.py(px(8.)).pr(px(8.)))
                    .child(
                        div()
                            .size_full()
                            .when(docked, |s| {
                                s.rounded(px(12.))
                                    .border_1()
                                    .border_color(ink.line)
                                    .bg(ink.base)
                                    .overflow_hidden()
                            })
                            .child(stage),
                    ),
            )
            .children(self.appearance(docked, cx))
            .children(self.overlay(cx))
    }
}

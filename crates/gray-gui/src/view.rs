use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::{Input, MoveDown, MoveUp, Textarea};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{self, Act, Gray, Kinds, folder_name, sidebar_width};
use crate::icons::GIcon;
use crate::index::{IndexEdge, Signal, counts};
use crate::model::{Class, Kind, Level, Row, Tool, now, text_of, took};
use crate::prefs::PROMPT_SIZE;
use crate::ruler::{At, Mark, RULER, RULER_NARROW, Spread, State, fold_height, ruler};
use crate::theme::{Ink, ink};

const INDEX_FROM: f32 = 1100.;
const RULER_FROM: f32 = 1000.;
const WIDEST: f32 = 1400.;

fn markdown(id: impl Into<ElementId>, text: &str, cx: &App) -> TextView {
    let ink = ink(cx);
    let heads = [22., 18., 16., 16.].map(|size| ink.size(size));
    let code = StyleRefinement::default()
        .bg(ink.code)
        .border_0()
        .rounded(px(12.))
        .px(px(16.))
        .py(px(12.))
        .text_size(ink.mono_size)
        .line_height(ink.mono_size * 1.68);
    let style = TextViewStyle {
        is_dark: cx.theme().mode.is_dark(),
        highlight_theme: cx.theme().highlight_theme.clone(),
        inline_code: HighlightStyle {
            background_color: Some(ink.code),
            ..HighlightStyle::default()
        },
        ..TextViewStyle::default()
    }
    .paragraph_gap(rems(0.75))
    .heading_font_size(move |level, _| match level {
        1 => heads[0],
        2 => heads[1],
        3 => heads[2],
        _ => heads[3],
    })
    .code_block(code)
    .table(
        StyleRefinement::default()
            .bg(ink.page)
            .border_0()
            .rounded_none(),
    )
    .table_head(
        StyleRefinement::default()
            .bg(transparent_black())
            .text_color(ink.text)
            .font_weight(FontWeight::SEMIBOLD),
    )
    .table_cell(
        StyleRefinement::default()
            .pl_0()
            .pr(px(24.))
            .border_color(transparent_black()),
    );
    TextView::markdown(id, text.to_string())
        .style(style)
        .code_block_actions(|block, _, _| {
            let code = block.code();
            Button::new("copy-code")
                .ghost()
                .xsmall()
                .icon(GIcon::Copy)
                .tooltip("Copy")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()))
                })
        })
        .selectable(true)
}

fn verbatim(id: impl Into<ElementId>, language: &str, text: &str, cx: &App) -> TextView {
    let ink = ink(cx);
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
        .text_size(ink.mono_size)
        .line_height(ink.mono_size * 1.68);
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

fn lifted() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(18.), black().opacity(0.38))
            .blur_radius(px(50.))
            .spread_radius(px(-12.)),
    ]
}

fn sheet(ink: &Ink) -> Div {
    div()
        .bg(ink.page)
        .rounded(px(20.))
        .overflow_hidden()
        .min_w_0()
}

fn long(text: &str, first: bool) -> bool {
    let (letters, lines) = if first { (130, 3) } else { (360, 6) };
    text.chars().count() > letters || text.lines().count() > lines
}

impl Gray {
    fn gutter(&self) -> f32 {
        if self.narrow { RULER_NARROW } else { RULER }
    }

    pub fn inset(&self) -> f32 {
        if self.narrow { 28. } else { 44. }
    }

    fn latest(&self, conv: &app::Conv) -> Vec<Mark> {
        let Some(t) = conv.turns.len().checked_sub(1) else {
            return Vec::new();
        };
        let steps = 0..conv.turns[t].items.len();
        steps
            .filter(|i| conv.turns[t].items[*i].is_work())
            .filter_map(|i| self.mark_in(conv, (t, i)))
            .collect()
    }

    fn mark(&self, at: At) -> Option<Mark> {
        self.mark_in(self.conv(), at)
    }

    fn mark_in(&self, conv: &app::Conv, at: At) -> Option<Mark> {
        let (t, i) = at;
        let turn = conv.turns.get(t)?;
        let item = turn.items.get(i)?;
        let live = turn.running && i + 1 == turn.items.len();
        let (state, lines, label) = match &item.kind {
            Kind::User { .. } => (State::Prompt, 0, String::new()),
            Kind::Thinking(_) if live => (State::Running, 0, String::new()),
            Kind::Thinking(_) => (State::Quiet, 0, String::new()),
            Kind::Tool(tool) => {
                let (added, removed) = tool.lines();
                let state = match tool.class() {
                    _ if !tool.done && conv.ask.is_some() => State::Waiting,
                    _ if !tool.done => State::Running,
                    _ if tool.failed => State::Failed,
                    Class::Read | Class::Search | Class::Fetch => State::Quiet,
                    _ => State::Done,
                };
                let label = match state {
                    State::Waiting => "waiting".into(),
                    _ => tool.label(),
                };
                (state, added + removed, label)
            }
            _ => return None,
        };
        let ms = match state {
            State::Running | State::Waiting => now().saturating_sub(item.at),
            _ => item.took.unwrap_or_default(),
        };
        Some(Mark {
            at,
            state,
            ms,
            lines,
            label: label.into(),
        })
    }

    fn line(
        &self,
        marks: Vec<Mark>,
        spread: Spread,
        body: Div,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let marks = match spread {
            Spread::Line(_) => marks
                .into_iter()
                .map(|m| Mark {
                    label: SharedString::default(),
                    ..m
                })
                .collect(),
            Spread::Fold => marks,
        };
        div()
            .w_full()
            .flex()
            .child(
                div()
                    .w(px(self.gutter()))
                    .flex_none()
                    .when(!marks.is_empty(), |s| {
                        s.child(ruler(
                            marks,
                            spread,
                            self.narrow,
                            ink,
                            self.spots.clone(),
                            cx.weak_entity(),
                        ))
                    }),
            )
            .child(
                body.flex_1()
                    .min_w_0()
                    .pl(px(self.inset()))
                    .pr(px(if self.narrow { 20. } else { 36. })),
            )
    }

    pub fn icon_button(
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

    fn row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let conv = self.conv();
        let prose = px(self.prefs.width().1);
        let is_step =
            |row: &Row| matches!(row, Row::Item(t, i) if conv.turns[*t].items[*i].is_work());
        let after_step = ix
            .checked_sub(1)
            .and_then(|i| self.rows.get(i))
            .is_some_and(is_step);
        let mut marks = Vec::new();
        let mut spread = Spread::Fold;
        let mut tall = 0.;
        let (gap, body) = match row {
            Row::Head(t) => {
                let folded = conv.turns[t].folded();
                tall = fold_height(folded.len());
                marks = folded.iter().filter_map(|i| self.mark((t, *i))).collect();
                (12., div().into_any_element())
            }
            Row::Foot(t) => (6., self.foot(t, &ink, cx)),
            Row::Queued(q) => {
                let text = conv.queued[q].text.clone();
                let body = div()
                    .max_w(prose)
                    .font_family(self.prefs.prompt_font())
                    .line_height(ink.size(26.))
                    .text_color(ink.mute)
                    .child(text);
                (12., body.into_any_element())
            }
            Row::Item(t, i) => {
                let turn = &conv.turns[t];
                let work = turn.items[i].is_work();
                let user = matches!(turn.items[i].kind, Kind::User { .. });
                let gap = match () {
                    _ if user && ix > 0 => 34.,
                    _ if work && after_step => 0.,
                    _ if work => 10.,
                    _ if user => 4.,
                    _ if i == 1 => 20.,
                    _ => 12.,
                };
                if turn.host() == Some(i) {
                    let folded = turn.folded();
                    if !folded.is_empty() {
                        tall = fold_height(folded.len());
                    }
                    marks = folded.iter().filter_map(|i| self.mark((t, *i))).collect();
                } else if work {
                    marks.extend(self.mark((t, i)));
                    spread = Spread::Line(gap + f32::from(ink.size(28.)) / 2.);
                } else if user {
                    marks.extend(self.mark((t, i)));
                    let first = ix == 0;
                    let (_, line, _) = self.prompt_type(t, i, first);
                    let top = if first { 30. } else { gap };
                    spread = Spread::Line(top + f32::from(ink.size(line)) / 2.);
                }
                (gap, self.item(t, i, ix == 0, &ink, cx))
            }
        };
        let last = ix + 1 == self.rows.len();
        let body = div()
            .min_h(px(tall))
            .pt(px(if ix == 0 { 30. } else { gap }))
            .when(last, |s| s.pb(px(40.)))
            .child(body);
        self.line(marks, spread, body, &ink, cx).into_any_element()
    }

    fn prompt_type(&self, t: usize, i: usize, first: bool) -> (f32, f32, bool) {
        let text = match &self.conv().turns[t].items[i].kind {
            Kind::User { text, .. } => text.as_str(),
            _ => "",
        };
        match (long(text, first), first) {
            (true, _) => (17., 26., true),
            (_, true) => (32., 42., false),
            _ => (23., 32., false),
        }
    }

    fn foot(&self, t: usize, ink: &Ink, cx: &mut Context<Self>) -> AnyElement {
        let turn = &self.conv().turns[t];
        let answer = turn.answer();
        let button = |id: &'static str, icon: GIcon, about: &'static str| {
            Button::new((id, t))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).text_color(ink.mute))
                .tooltip(about)
        };
        h_flex()
            .id(("foot", t))
            .group("foot")
            .h(ink.size(28.))
            .gap(px(8.))
            .text_size(ink.size(14.))
            .text_color(ink.mute)
            .when(turn.interrupted, |s| s.child(turn.headline()))
            .child(
                h_flex()
                    .ml(px(-4.))
                    .gap(px(8.))
                    .when(t + 1 < self.conv().turns.len(), |s| {
                        s.invisible().group_hover("foot", |s| s.visible())
                    })
                    .when(!answer.is_empty(), |s| {
                        s.child(
                            button("copy", GIcon::Copy, "Copy").on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(answer.clone()))
                            }),
                        )
                    })
                    .when(turn.has_work(), |s| {
                        let about = if turn.open {
                            "Hide steps"
                        } else {
                            "Show steps"
                        };
                        s.child(button("steps", GIcon::Steps, about).on_click(
                            cx.listener(move |this, _, _, cx| this.toggle(Row::Head(t), cx)),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn key_of(&self, what: &str, (t, i): At) -> SharedString {
        let session = self.conv().session.as_deref().unwrap_or("new");
        format!("{what}-{session}-{t}-{i}").into()
    }

    fn item(
        &self,
        t: usize,
        i: usize,
        first: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = &self.conv().turns[t].items[i];
        let prose = px(self.prefs.width().1);
        match &item.kind {
            Kind::User { text, files } => {
                let (size, line, cut) = self.prompt_type(t, i, first);
                let mut pictures = h_flex().flex_wrap().gap(px(8.));
                for path in files {
                    pictures = pictures.child(
                        img(path.clone())
                            .max_w(px(220.))
                            .max_h(px(160.))
                            .rounded(px(12.)),
                    );
                }
                v_flex()
                    .gap(px(12.))
                    .max_w(prose)
                    .when(!text.is_empty(), |s| {
                        s.child(
                            div()
                                .id(("prompt", t * 1000 + i))
                                .font_family(self.prefs.prompt_font())
                                .text_size(ink.size(size))
                                .line_height(ink.size(line))
                                .when(!cut, |s| s.font_weight(FontWeight::MEDIUM))
                                .when(cut && !item.open, |s| s.line_clamp(6))
                                .when(cut, |s| {
                                    s.cursor_pointer().on_click(cx.listener(
                                        move |this, _, _, cx| this.toggle(Row::Item(t, i), cx),
                                    ))
                                })
                                .child(text.clone()),
                        )
                    })
                    .when(!files.is_empty(), |s| s.child(pictures))
                    .into_any_element()
            }
            Kind::Text(text) => div()
                .max_w(prose)
                .line_height(ink.size(26.))
                .child(markdown(self.key_of("text", (t, i)), text, cx))
                .into_any_element(),
            Kind::Compacted => div()
                .text_size(ink.size(14.))
                .text_color(ink.mute)
                .child("Earlier messages were shortened")
                .into_any_element(),
            Kind::Notice { level, text } => div()
                .max_w(prose)
                .text_size(ink.size(14.))
                .line_height(ink.size(22.))
                .text_color(match level {
                    Level::Error => ink.del,
                    Level::Warn => ink.warn,
                    Level::Info => ink.text,
                })
                .child(if *level == Level::Info && text.contains('\n') {
                    verbatim(self.key_of("notice", (t, i)), "", text, cx).into_any_element()
                } else {
                    div().child(text.clone()).into_any_element()
                })
                .into_any_element(),
            Kind::Thinking(_) | Kind::Tool(_) => {
                let head = self.step((t, i), ink);
                v_flex()
                    .child(
                        head.id(self.key_of("step", (t, i)))
                            .max_w(prose)
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.toggle(Row::Item(t, i), cx)),
                            ),
                    )
                    .when(item.open, |s| {
                        s.child(div().mt(px(4.)).mb(px(12.)).child(self.detail(
                            (t, i),
                            "row",
                            ink.mono_size * 1.68 * 14. + px(24.),
                            ink,
                            cx,
                        )))
                    })
                    .into_any_element()
            }
        }
    }

    fn step(&self, (t, i): At, ink: &Ink) -> Div {
        let turn = &self.conv().turns[t];
        let item = &turn.items[i];
        let live = turn.running
            && match &item.kind {
                Kind::Tool(tool) => !tool.done,
                _ => i + 1 == turn.items.len(),
            };
        let (verb, subject, mono) = match &item.kind {
            Kind::Tool(tool) => (tool.verb(), first_line(&tool.subject()), true),
            Kind::Thinking(text) => (
                if live { "Thinking" } else { "Thought" }.into(),
                first_line(text),
                false,
            ),
            _ => (String::new(), String::new(), false),
        };
        let lines = match &item.kind {
            Kind::Tool(tool) => tool.lines(),
            _ => (0, 0),
        };
        let exit = match &item.kind {
            Kind::Tool(tool) if tool.failed => Some(match tool.exit {
                Some(code) => format!("exit {code}"),
                None => "failed".into(),
            }),
            _ => None,
        };
        let spent = if live {
            Some(now().saturating_sub(item.at))
        } else {
            item.took
        };
        h_flex()
            .group("step")
            .h(ink.size(28.))
            .gap(px(8.))
            .text_size(ink.size(14.))
            .when(live, |s| s.text_color(ink.accent_text))
            .child(div().flex_none().child(verb))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(!live, |s| s.text_color(ink.mute))
                    .when(mono, |s| {
                        s.font_family(ink.mono.clone()).text_size(ink.mono_size)
                    })
                    .child(subject),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(8.))
                    .font_family(ink.mono.clone())
                    .text_size(ink.mono_size)
                    .children(counts(lines.0, lines.1, ink))
                    .children(exit.map(|e| div().text_color(ink.del).child(e))),
            )
            .child(div().flex_1())
            .children(spent.filter(|ms| live || *ms >= 1000).map(|ms| {
                div()
                    .flex_none()
                    .when(!live, |s| {
                        s.text_color(ink.mute)
                            .invisible()
                            .group_hover("step", |s| s.visible())
                    })
                    .child(took(ms))
            }))
    }

    fn detail(&self, at: At, place: &str, most: Pixels, ink: &Ink, cx: &App) -> AnyElement {
        let item = &self.conv().turns[at.0].items[at.1];
        let id = |what: &str| self.key_of(&format!("{place}-{what}"), at);
        let tool: &Tool = match &item.kind {
            Kind::Tool(tool) => tool,
            Kind::Thinking(text) => {
                return div()
                    .id(id("thought"))
                    .max_h(most.max(px(420.)))
                    .overflow_y_scroll()
                    .max_w(px(self.prefs.width().1))
                    .text_color(ink.mute)
                    .text_size(ink.size(14.))
                    .line_height(ink.size(22.))
                    .child(markdown(id("think"), text, cx))
                    .into_any_element();
            }
            _ => return div().into_any_element(),
        };
        let subject = tool.subject();
        let shell = tool.class() == Class::Command && !subject.is_empty();
        let whole = shell && (subject.trim().contains('\n') || subject.chars().count() > 72);
        let mut text = match &tool.args {
            _ if shell => String::new(),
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
        if !tool.output.trim().is_empty() {
            text = format!("{text}\n\n{}", tool.output.trim_matches('\n'));
        }
        let text = text.trim_matches('\n');
        let blank = text.trim().is_empty();
        div()
            .id(id("detail"))
            .py(px(12.))
            .px(px(16.))
            .max_h(most)
            .overflow_y_scroll()
            .rounded(px(12.))
            .bg(ink.code)
            .when(whole || (shell && blank), |s| {
                s.child(verbatim(id("command"), "bash", &subject, cx))
            })
            .when(whole && !blank, |s| s.child(div().h(px(10.))))
            .when(!blank, |s| {
                s.child(
                    div()
                        .text_color(ink.mute)
                        .child(verbatim(id("output"), "", text, cx)),
                )
            })
            .into_any_element()
    }

    fn choices_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picker.as_ref()?;
        let fonts = matches!(
            picker.kind,
            Kinds::TextFonts | Kinds::PromptFonts | Kinds::CodeFonts
        );
        let mut body = v_flex()
            .id("choices")
            .max_h(px(432.))
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .p(px(6.));
        for (i, choice) in picker.shown.iter().enumerate() {
            let act = choice.act.clone();
            body = body.child(
                h_flex()
                    .id(("choice", i))
                    .h(ink.size(36.))
                    .flex_none()
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .text_size(ink.size(14.))
                    .cursor_pointer()
                    .when(i == picker.at, |s| s.bg(ink.pick))
                    .when(i != picker.at, |s| s.hover(|s| s.bg(ink.hover)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
                    .when(!fonts, |s| {
                        s.child(Icon::new(choice.icon).size(px(14.)).text_color(ink.mute))
                    })
                    .child(div().min_w_0().truncate().child(choice.title.clone()))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.45))
                            .truncate()
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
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
            .flex_none()
            .max_w(px(220.))
            .truncate()
            .text_size(ink.size(14.))
            .line_height(ink.size(28.))
            .text_color(ink.mute)
            .cursor_pointer()
            .hover(|s| s.text_color(ink.text))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
    }

    fn gauge(&self, used: f32, ink: &Ink, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let full = (used * 12.).ceil().clamp(0., 12.) as usize;
        let color = if full >= 10 { ink.warn } else { ink.text };
        h_flex()
            .id("context")
            .flex_none()
            .gap(px(2.))
            .h(px(28.))
            .cursor_pointer()
            .children((0..12).map(|i| {
                div().w(px(2.)).h(px(10.)).bg(if i < full {
                    color
                } else {
                    ink.tick.opacity(0.5)
                })
            }))
            .on_click(
                cx.listener(|this, _, window, cx| {
                    this.act(Act::Slash("context".into()), window, cx)
                }),
            )
    }

    fn sender(&self, ink: &Ink, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let conv = self.conv();
        let empty = self.composer.read(cx).value().trim().is_empty() && conv.files.is_empty();
        let stop = conv.running && empty;
        let (back, front) = match (stop, empty) {
            (true, _) => (ink.text, ink.page),
            (_, true) => (ink.hover, ink.mute),
            _ => (ink.accent, ink.on_accent),
        };
        let icon = if stop { GIcon::Square } else { GIcon::ArrowUp };
        div()
            .id("send")
            .role(accesskit::Role::Button)
            .aria_label(if stop { "Stop" } else { "Send" })
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(9.))
            .bg(back)
            .child(
                Icon::new(icon)
                    .size(px(if stop { 12. } else { 16. }))
                    .text_color(front),
            )
            .when(stop || !empty, |s| {
                s.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if stop {
                            this.act(Act::Stop, window, cx)
                        } else {
                            this.submit(window, cx)
                        }
                    }))
            })
    }

    fn pictures(&self, cx: &mut Context<Self>) -> Div {
        let mut files = h_flex().flex_wrap().gap(px(8.)).pt(px(16.));
        for (i, path) in self.conv().files.iter().enumerate() {
            files = files.child(
                div()
                    .id(("file", i))
                    .group("file")
                    .relative()
                    .child(
                        img(path.clone())
                            .size(px(56.))
                            .rounded(px(10.))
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
        files
    }

    fn field(
        &self,
        size: f32,
        line: f32,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entity = cx.entity();
        div().flex_1().min_w_0().ml(px(-10.)).child(
            Textarea::new(&self.composer)
                .appearance(false)
                .px_0()
                .font_family(self.prefs.prompt_font())
                .text_size(ink.size(size))
                .line_height(ink.size(line))
                .aria_label("Message")
                .on_paste(move |item, window, cx| {
                    entity.update(cx, |this, cx| this.paste(item, window, cx))
                }),
        )
    }

    fn tab(&self, on: bool, top: f32, tall: Pixels, ink: &Ink) -> Div {
        div()
            .w(px(self.gutter()))
            .flex_none()
            .relative()
            .when(on, |s| {
                s.child(
                    div()
                        .absolute()
                        .right_0()
                        .top(px(top))
                        .h(tall)
                        .w(px(if self.narrow { 40. } else { 72. }))
                        .rounded_l(px(8.))
                        .bg(ink.accent),
                )
            })
    }

    fn mentions(&self, below: bool, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        self.picker
            .as_ref()
            .filter(|p| p.kind.inline() && !p.shown.is_empty())?;
        Some(
            div()
                .absolute()
                .left(px(self.gutter() + self.inset() - 16.))
                .w(px(520.))
                .map(|s| {
                    if below {
                        s.top_full().mt(px(8.))
                    } else {
                        s.bottom_full().mb(px(8.))
                    }
                })
                .occlude()
                .rounded(px(18.))
                .border_1()
                .border_color(ink.line)
                .bg(ink.page)
                .shadow(lifted())
                .children(self.choices_list(cx)),
        )
    }

    fn prompt(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let conv = self.conv();
        let asking = self.question(cx);
        let typing = self.composer.read(cx).focus_handle(cx).is_focused(window)
            || self.ask_focus.contains_focused(window, cx);
        let on = typing && self.card.is_none();
        let line = ink.size(28.);
        let body = match asking {
            Some(question) => div().px(px(self.inset())).child(question),
            None => v_flex()
                .pl(px(self.inset()))
                .pr(px(20.))
                .when(!conv.files.is_empty(), |s| s.child(self.pictures(cx)))
                .child(
                    h_flex()
                        .items_end()
                        .py(px(24.))
                        .gap(px(16.))
                        .child(self.field(PROMPT_SIZE, 26., &ink, cx))
                        .when(!self.narrow, |s| {
                            s.children(conv.context.map(|used| self.gauge(used, &ink, cx)))
                                .children(self.chips(&ink, cx))
                        })
                        .child(self.icon_button("attach", GIcon::Clip, "Attach", Act::Attach, cx))
                        .child(self.sender(&ink, cx)),
                ),
        };
        div()
            .relative()
            .flex()
            .flex_none()
            .child(self.tab(on, 24., line, &ink))
            .child(sheet(&ink).flex_1().min_h(px(76.)).child(body))
            .children(self.mentions(false, &ink, cx))
    }

    fn chips(&self, ink: &Ink, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let conv = self.conv();
        let mut out = Vec::new();
        if !conv.model.is_empty() {
            let chip = self.chip("model", self.model_name(), Kinds::Models, ink, cx);
            out.push(chip.into_any_element());
        }
        if !conv.effort.is_empty() && !self.efforts().is_empty() {
            let mut effort = conv.effort.clone();
            if let Some(first) = effort.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            let chip = self.chip("effort", effort, Kinds::Efforts, ink, cx);
            out.push(chip.into_any_element());
        }
        out
    }

    fn trouble(&self, ink: &Ink) -> Option<Div> {
        let conv = self.conv();
        let setup = self.unconfigured && conv.trouble.is_none();
        let (color, text) = match &conv.trouble {
            Some(trouble) => (ink.del, trouble.clone()),
            None if setup => (
                ink.warn,
                "Run gray in a terminal to connect a model.".into(),
            ),
            None => return None,
        };
        Some(
            div()
                .flex()
                .flex_none()
                .pl(px(self.gutter() + self.inset()))
                .pr(px(36.))
                .text_size(ink.size(14.))
                .line_height(ink.size(20.))
                .text_color(color)
                .child(text),
        )
    }

    fn printed(&self, ink: &Ink) -> Option<impl IntoElement + use<>> {
        let text = self.widget.clone()?;
        Some(
            div()
                .id("widget")
                .flex_none()
                .ml(px(self.gutter() + self.inset()))
                .max_h(px(160.))
                .overflow_y_scroll()
                .font_family(ink.mono.clone())
                .text_size(ink.mono_size)
                .line_height(ink.mono_size * 1.6)
                .text_color(ink.mute)
                .children(
                    text.lines()
                        .map(|l| div().whitespace_nowrap().child(l.replace(' ', "\u{a0}"))),
                ),
        )
    }

    fn home(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let conv = self.conv();
        let on = self.composer.read(cx).focus_handle(cx).is_focused(window);
        let top = if self.low { 40. } else { 94. };
        let mut news = v_flex().pt(px(48.)).gap(px(32.));
        let mut told = 0;
        for (i, session) in self.sessions.iter().enumerate() {
            let Some(other) = self.of_session(&session.id) else {
                continue;
            };
            if matches!(other.signal(), Signal::Quiet) || told == 6 {
                continue;
            }
            told += 1;
            let open = session.id.clone();
            news = news.child(
                self.line(
                    self.latest(other),
                    Spread::Fold,
                    div().child(
                        v_flex()
                            .id(("news", i))
                            .max_w(px(self.prefs.width().1))
                            .cursor_pointer()
                            .line_height(ink.size(26.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(session.title.clone()),
                            )
                            .child(div().line_clamp(3).text_color(ink.mute).child(other.told()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(Act::Open(open.clone()), window, cx)
                            })),
                    ),
                    &ink,
                    cx,
                ),
            );
        }
        v_flex()
            .id("home")
            .size_full()
            .overflow_y_scroll()
            .pt(px(top))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .child(self.tab(on, 0., ink.size(46.), &ink))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .pl(px(self.inset()))
                            .pr(px(36.))
                            .when(!conv.files.is_empty(), |s| {
                                s.child(self.pictures(cx).pt_0().pb(px(16.)))
                            })
                            .child(
                                h_flex()
                                    .items_end()
                                    .gap(px(16.))
                                    .child(self.field(32., 46., &ink, cx))
                                    .child(
                                        h_flex()
                                            .h(ink.size(46.))
                                            .gap(px(12.))
                                            .child(self.icon_button(
                                                "attach",
                                                GIcon::Clip,
                                                "Attach",
                                                Act::Attach,
                                                cx,
                                            ))
                                            .child(self.sender(&ink, cx)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .mt(px(4.))
                                    .gap(px(18.))
                                    .child(self.chip(
                                        "folder",
                                        folder_name(&conv.cwd),
                                        Kinds::Folders,
                                        &ink,
                                        cx,
                                    ))
                                    .children(self.chips(&ink, cx)),
                            ),
                    )
                    .children(self.mentions(true, &ink, cx)),
            )
            .when(told > 0, |s| s.child(news))
            .into_any_element()
    }

    fn conversation(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        if self.conv().loading {
            return div()
                .size_full()
                .pl(px(self.gutter()))
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new().small().color(ink.mute))
                .into_any_element();
        }
        let away = !self.list.is_following_tail() && self.list.is_scrolled_to_end() == Some(false);
        let running = self.conv().running;
        div()
            .relative()
            .size_full()
            .child(
                list(
                    self.list.clone(),
                    cx.processor(|this, ix: usize, _, cx| this.row(ix, cx)),
                )
                .size_full(),
            )
            .vertical_scrollbar(&self.list)
            .when(away, |s| {
                let (back, front) = if running {
                    (ink.accent, ink.on_accent)
                } else {
                    (ink.pick, ink.text)
                };
                s.child(
                    div()
                        .id("latest")
                        .role(accesskit::Role::Button)
                        .aria_label("Latest")
                        .absolute()
                        .bottom(px(16.))
                        .right(px(36.))
                        .size(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(back)
                        .cursor_pointer()
                        .occlude()
                        .child(Icon::new(GIcon::ArrowDown).size(px(16.)).text_color(front))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.list.set_follow_mode(FollowMode::Tail);
                            this.list.scroll_to_end();
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        v_flex()
            .track_focus(&self.settings_focus)
            .size_full()
            .child(
                h_flex()
                    .h(px(56.))
                    .flex_none()
                    .pl(px(self.inset()))
                    .pr(px(16.))
                    .gap(px(12.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Changes"))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .font_family(ink.mono.clone())
                            .text_size(ink.mono_size)
                            .children(counts(self.stats.0, self.stats.1, &ink)),
                    )
                    .child(div().flex_1())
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
                    .border_0()
                    .bg(transparent_black())
                    .flex_1()
                    .min_h_0()
                    .into_any_element(),
                None => div()
                    .pl(px(self.inset()))
                    .text_color(ink.mute)
                    .child("Nothing has changed")
                    .into_any_element(),
            })
            .into_any_element()
    }

    fn told(&self, (t, i): At) -> Option<String> {
        let turn = self.conv().turns.get(t)?;
        matches!(turn.items.get(i)?.kind, Kind::User { .. }).then(|| {
            let steps = turn.items.iter().filter(|i| i.is_work()).count();
            match steps {
                0 => turn.headline(),
                1 => format!("{}, 1 step", turn.headline()),
                n => format!("{}, {n} steps", turn.headline()),
            }
        })
    }

    fn popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let at = self.card.or(self.hover)?;
        let item = self.conv().turns.get(at.0)?.items.get(at.1)?;
        if self.settings.is_some() || self.changes_open {
            return None;
        }
        let shown = self.rows.contains(&Row::Item(at.0, at.1));
        let user = self.told(at);
        if self.card.is_none() && shown && user.is_none() {
            return None;
        }
        let y = self.spots.borrow().get(&at).copied().unwrap_or(100.);
        let head = match user {
            Some(told) => h_flex().text_size(ink.size(14.)).child(told),
            None => self.step(at, &ink),
        };
        let open = self.card.is_some();
        let base = div()
            .occlude()
            .bg(ink.page)
            .border_1()
            .border_color(ink.line)
            .shadow(lifted())
            .rounded(px(18.))
            .max_w(px(680.));
        let card = if open && item.is_work() {
            base.w(px(680.))
                .p(px(8.))
                .child(head.h(px(38.)).px(px(12.)))
                .child(self.detail(at, "card", px(420.), &ink, cx))
        } else {
            base.px(px(16.)).child(head.h(px(38.)))
        };
        let card = card.on_mouse_down_out(cx.listener(|this, _, _, cx| {
            if this.card.take().is_some() {
                cx.notify();
            }
        }));
        let left = self.stage_left + self.gutter() + 4.;
        Some(
            deferred(
                anchored()
                    .position(point(px(left), px(y - 20.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element(),
        )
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
            .max_w(px(self.prefs.width().1))
            .py(px(20.))
            .gap(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(ink.size(26.))
                    .child(text_of(question, "question")),
            );
        if !detail.is_empty() {
            body = body.child(
                div()
                    .id("ask-detail")
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .rounded(px(12.))
                    .bg(ink.code)
                    .px(px(16.))
                    .py(px(12.))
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
                    .min_h(ink.size(38.))
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(10.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .text_size(ink.size(14.))
                    .when(i == ask.cursor, |s| s.bg(ink.pick))
                    .hover(|s| s.bg(ink.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_answer(&choice, window, cx)
                    }))
                    .child(
                        div()
                            .w(px(12.))
                            .flex_none()
                            .font_family(ink.mono.clone())
                            .text_size(ink.size(12.))
                            .text_color(ink.mute)
                            .child((i + 1).to_string()),
                    )
                    .when(multi, |s| {
                        s.child(
                            div()
                                .size(px(16.))
                                .flex_none()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(ink.mute)
                                .when(on, |s| s.child(Icon::new(GIcon::Check).size(px(12.)))),
                        )
                    })
                    .child(div().flex_none().child(label))
                    .child(div().min_w_0().text_color(ink.mute).child(about)),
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
                                    div().flex_1().child(
                                        Input::new(&self.reply)
                                            .aria_label("Your answer")
                                            .font_family(self.prefs.prompt_font())
                                            .text_size(ink.size(17.)),
                                    ),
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
                .bg(ink.frame.opacity(0.72))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(680.))
                        .rounded(px(18.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.page)
                        .shadow(lifted())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div().px(px(8.)).py(px(8.)).child(
                                Input::new(&self.search)
                                    .appearance(false)
                                    .h(ink.size(40.))
                                    .font_family(self.prefs.prompt_font())
                                    .text_size(ink.size(22.))
                                    .line_height(ink.size(30.)),
                            ),
                        )
                        .when(!picker.shown.is_empty(), |s| {
                            s.children(self.choices_list(cx))
                        }),
                )
                .into_any_element(),
        )
    }
}

impl Render for Gray {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let view = window.viewport_size();
        let (wide, tall) = (f32::from(view.width), f32::from(view.height));
        self.narrow = wide < RULER_FROM;
        self.low = tall < 640.;
        let docked = self.sidebar && wide >= INDEX_FROM;
        if docked {
            self.peek = false;
        }
        let index = if docked { self.sidebar_width + 16. } else { 0. };
        self.stage_left = 8. + ((wide - 16. - WIDEST - index) / 2.).max(0.);
        let home = self.settings.is_none()
            && !self.changes_open
            && self.rows.is_empty()
            && !self.conv().loading;
        let whole = home || self.settings.is_some() || self.changes_open;
        let asking = self.conv().ask.is_some();
        let content = if self.settings.is_some() {
            div()
                .size_full()
                .pl(px(self.gutter()))
                .child(self.settings(cx))
                .into_any_element()
        } else if self.changes_open {
            div()
                .size_full()
                .pl(px(self.gutter()))
                .child(self.pane(cx))
                .into_any_element()
        } else if home {
            self.home(window, cx)
        } else {
            self.conversation(cx)
        };
        let page = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                sheet(&ink)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .left(px(self.gutter())),
            )
            .child(content);
        let stage = v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .max_w(px(WIDEST))
            .gap(px(8.))
            .when(!docked, |s| s.child(self.bar(&ink, cx)))
            .child(page)
            .children(self.trouble(&ink))
            .when(self.settings.is_none() && !self.changes_open, |s| {
                s.children(self.printed(&ink))
            })
            .when(!whole || (home && asking), |s| {
                s.child(self.prompt(window, cx))
            });
        div()
            .relative()
            .size_full()
            .flex()
            .justify_center()
            .p(px(8.))
            .gap(px(16.))
            .bg(ink.frame)
            .text_color(ink.text)
            .text_size(ink.size(16.))
            .font_family(cx.theme().font_family.clone())
            .on_action(cx.listener(|this, run: &app::Run, window, cx| this.run(&run.0, window, cx)))
            .on_action(cx.listener(|this, _: &app::Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &app::Complete, window, cx| {
                if this.picker.is_some() {
                    this.complete(window, cx);
                } else {
                    window.focus_next(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.move_pick(-1, cx) || this.move_card(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.move_pick(1, cx) || this.move_card(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach(paths.paths(), window, cx)
            }))
            .on_drag_move(
                cx.listener(|this, drag: &DragMoveEvent<IndexEdge>, window, cx| {
                    let right = window.viewport_size().width - drag.event.position.x;
                    this.sidebar_width = sidebar_width(f32::from(right) - 16.);
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(|this, _: &IndexEdge, _, _| this.save_window()))
            .child(stage)
            .when(docked, |s| s.child(self.index(cx)))
            .when(self.peek && !docked, |s| {
                s.child(
                    div()
                        .absolute()
                        .top(px(44.))
                        .right(px(8.))
                        .bottom(px(8.))
                        .p(px(8.))
                        .occlude()
                        .rounded(px(18.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.frame)
                        .shadow(lifted())
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.peek = false;
                            cx.notify();
                        }))
                        .child(self.index(cx)),
                )
            })
            .children(self.popover(cx))
            .children(self.overlay(cx))
    }
}

impl Gray {
    fn bar(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        h_flex()
            .h(px(28.))
            .flex_none()
            .pl(px(self.gutter() + self.inset()))
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ink.size(13.))
                    .text_color(ink.mute)
                    .child(self.title()),
            )
            .child(self.icon_button("new", GIcon::Plus, "New session", Act::New, cx))
            .child(self.icon_button(
                "search",
                GIcon::Search,
                "Search",
                Act::Pick(Kinds::Everything),
                cx,
            ))
            .child(self.icon_button("sidebar", GIcon::PanelLeft, "Sessions", Act::Sidebar, cx))
    }
}

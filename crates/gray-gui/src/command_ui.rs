use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::Gray;
use crate::flash;
use crate::icons::GIcon;
use crate::model::{Kind, Turn};
use crate::theme::{Ink, ink, px};
use crate::view::spinner;

#[derive(Clone, Debug, Deserialize)]
pub struct PickerItem {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub gap_before: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PickerKey {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PickerSpec {
    pub title: String,
    pub items: Vec<PickerItem>,
    #[serde(default)]
    pub selected_id: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
    #[serde(default)]
    pub enter: Option<String>,
    #[serde(default)]
    pub keys: Vec<PickerKey>,
    #[serde(default)]
    pub cursor_only: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PanelStyle {
    #[serde(default)]
    pub fg: Option<String>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub dim: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PanelSpan {
    pub text: String,
    #[serde(default)]
    pub style: Option<PanelStyle>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PanelPage {
    pub tab: String,
    pub title: String,
    pub lines: Vec<Vec<PanelSpan>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PanelSpec {
    pub title: String,
    pub pages: Vec<PanelPage>,
    #[serde(default)]
    pub refreshable: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CardRow {
    #[serde(default)]
    pub mark: Option<String>,
    pub text: String,
    #[serde(default)]
    pub dim: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CardSpec {
    pub title: String,
    #[serde(default)]
    pub meter: Option<(u32, u32)>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub rows: Vec<CardRow>,
}

pub struct CommandPicker {
    pub key: usize,
    pub command: String,
    pub argv: Vec<String>,
    pub spec: PickerSpec,
    filtered: Vec<usize>,
    at: usize,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    pub busy: bool,
    _sub: Subscription,
}

pub struct CommandPanel {
    pub key: usize,
    pub command: String,
    pub argv: Vec<String>,
    pub spec: PanelSpec,
    tab: usize,
    pub busy: bool,
    focus: FocusHandle,
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\'))
    {
        format!("'{}'", arg.replace('\'', "'\\''"))
    } else {
        arg.to_string()
    }
}

fn build_command_line(command: &str, argv: &[String]) -> String {
    let mut line = if command.starts_with('/') {
        command.to_string()
    } else {
        format!("/{command}")
    };
    for arg in argv {
        line.push(' ');
        line.push_str(&quote_arg(arg));
    }
    line
}

fn normalize_desc(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut spaces = 0usize;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            spaces += 1;
        } else {
            if spaces >= 2 {
                out.push_str(" · ");
            } else if spaces == 1 {
                out.push(' ');
            }
            spaces = 0;
            out.push(ch);
        }
    }
    out
}

enum Badge {
    On(&'static str),
    Off(&'static str),
    Muted(&'static str),
}

struct ParsedDesc {
    badge: Option<Badge>,
    text: String,
    chevron: bool,
}

fn parse_desc(raw: Option<&str>) -> ParsedDesc {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return ParsedDesc {
            badge: None,
            text: String::new(),
            chevron: false,
        };
    };
    let normalized = normalize_desc(raw);
    let (body, chevron) = match normalized.strip_suffix(" ›").or_else(|| normalized.strip_suffix('›')) {
        Some(rest) => (rest.trim_end().to_string(), true),
        None => (normalized, false),
    };
    let lower = body.to_lowercase();
    if lower == "✓ on" || lower == "on" {
        return ParsedDesc {
            badge: Some(Badge::On("On")),
            text: String::new(),
            chevron,
        };
    }
    if lower == "off" || lower == "✗ off" || lower == "disabled" || lower == "[disabled]" {
        return ParsedDesc {
            badge: Some(Badge::Off("Off")),
            text: String::new(),
            chevron,
        };
    }
    if let Some(rest) = body.strip_prefix("manual · ") {
        let (clean, off) = strip_disabled(rest);
        return ParsedDesc {
            badge: Some(if off {
                Badge::Off("Off")
            } else {
                Badge::Muted("Manual")
            }),
            text: clean,
            chevron,
        };
    }
    let (clean, off) = strip_disabled(&body);
    ParsedDesc {
        badge: off.then_some(Badge::Off("Off")),
        text: clean,
        chevron,
    }
}

fn strip_disabled(text: &str) -> (String, bool) {
    for suffix in [" [disabled]", "[disabled]", " · disabled", " · off", " (off)"] {
        if let Some(rest) = text.strip_suffix(suffix) {
            return (rest.trim_end().to_string(), true);
        }
    }
    for prefix in ["[disabled] ", "disabled · ", "off · ", "✗ off · "] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return (rest.trim_start().to_string(), true);
        }
    }
    (text.to_string(), false)
}

fn render_badge(badge: &Badge, ink: &Ink) -> Div {
    let (label, fg, bg) = match badge {
        Badge::On(t) => (*t, ink.add, ink.add.opacity(0.14)),
        Badge::Off(t) => (*t, ink.mute, ink.pick),
        Badge::Muted(t) => (*t, ink.mute, ink.code),
    };
    div()
        .flex_none()
        .px(px(7.))
        .py(px(1.))
        .rounded(ink.round)
        .bg(bg)
        .text_size(ink.size(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label)
}

fn keycap_label(key: &str) -> String {
    match key {
        " " => "Space".into(),
        other => other.to_string(),
    }
}

fn row_key_applicable(command: &str, item: &PickerItem, key: &PickerKey) -> bool {
    let cmd = command.trim_start_matches('/');
    match (cmd, key.key.as_str()) {
        ("skills", " ") => item.id != "all",
        ("secrets", "d") => item.id != "new",
        ("secrets", "n") => false,
        ("mcp", "r") => false,
        ("essentials" | "qol", "?") => false,
        ("essentials" | "qol", "d") => {
            item.id == "interrupted" || item.id.starts_with("tool.")
        }
        _ => matches!(key.key.as_str(), " " | "d"),
    }
}

fn row_action_label(item: &PickerItem, key: &PickerKey, parsed: &ParsedDesc) -> String {
    if key.key == " " && key.label == "on/off" {
        if matches!(parsed.badge, Some(Badge::Off(_))) {
            return "Enable".into();
        }
        return "Disable".into();
    }
    let _ = item;
    let mut chars = key.label.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => key.key.clone(),
    }
}

fn filter_items(items: &[PickerItem], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..items.len()).collect();
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let label = item.label.to_lowercase();
        let desc = item.description.as_deref().unwrap_or("").to_lowercase();
        if words.iter().all(|w| label.contains(w)) {
            primary.push(i);
        } else if words
            .iter()
            .all(|w| label.contains(w) || desc.contains(w))
        {
            secondary.push(i);
        }
    }
    primary.extend(secondary);
    primary
}

fn is_bare_slash_turn(turn: &Turn) -> bool {
    matches!(
        turn.items.as_slice(),
        [item] if matches!(&item.kind, Kind::User { text, files } if text.starts_with('/') && files.is_empty())
    )
}

impl CommandPicker {
    pub fn searchable(&self) -> bool {
        self.spec.items.len() > 6
    }

    fn refilter(&mut self, query: &str, preserve_id: Option<&str>) {
        self.filtered = filter_items(&self.spec.items, query);
        if let Some(target) = preserve_id
            && let Some(pos) = self
                .filtered
                .iter()
                .position(|&idx| self.spec.items[idx].id == target)
        {
            self.at = pos;
            return;
        }
        if self.filtered.is_empty() {
            self.at = 0;
        } else {
            self.at = self.at.min(self.filtered.len() - 1);
        }
    }

    fn selected_item(&self) -> Option<&PickerItem> {
        let &idx = self.filtered.get(self.at)?;
        self.spec.items.get(idx)
    }

    fn has_space_key(&self) -> bool {
        self.spec.keys.iter().any(|k| k.key == " ")
    }
}

impl CommandPanel {
    fn page(&self) -> Option<&PanelPage> {
        self.spec.pages.get(self.tab).or_else(|| self.spec.pages.first())
    }

    fn plain_page_text(&self) -> String {
        let Some(page) = self.page() else {
            return String::new();
        };
        page.lines
            .iter()
            .map(|spans| {
                spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Gray {
    pub fn open_command_picker(
        &mut self,
        key: usize,
        row: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(spec) = serde_json::from_value::<PickerSpec>(row["spec"].clone()) else {
            return;
        };
        let command = row["command"].as_str().unwrap_or_default().to_string();
        let argv: Vec<String> = row["argv"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if let Some(conv) = self.by_key(key) {
            conv.spoke = true;
            if conv.turns.last().is_some_and(is_bare_slash_turn) {
                conv.turns.pop();
            }
        }
        self.picker = None;
        self.command_panel = None;
        let same = self.command_picker.as_ref().is_some_and(|p| {
            p.key == key && p.command == command && p.argv == argv && p.spec.title == spec.title
        });
        if same && let Some(picker) = self.command_picker.as_mut() {
            let query = picker.search.read(cx).value().to_string();
            let preserve = spec
                .selected_id
                .clone()
                .or_else(|| picker.selected_item().map(|it| it.id.clone()));
            picker.spec = spec;
            picker.busy = false;
            picker.refilter(&query, preserve.as_deref());
            picker.scroll.scroll_to_item(picker.at);
            self.sync(cx);
            return;
        }
        let hint = format!("Filter {}…", spec.title.to_lowercase());
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, state, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    if let Some(picker) = this.command_picker.as_mut() {
                        picker.refilter(&query, None);
                        picker.at = 0;
                        picker.scroll.scroll_to_item(0);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.command_picker_pick(None, window, cx);
                }
                _ => {}
            },
        );
        let focus = cx.focus_handle();
        let searchable = spec.items.len() > 6;
        let selected_id = spec.selected_id.clone();
        let mut picker = CommandPicker {
            key,
            command,
            argv,
            spec,
            filtered: Vec::new(),
            at: 0,
            search: search.clone(),
            scroll: ScrollHandle::new(),
            focus: focus.clone(),
            busy: false,
            _sub: sub,
        };
        picker.refilter("", selected_id.as_deref());
        let initial_at = picker.at;
        picker.scroll.scroll_to_item(initial_at);
        self.command_picker = Some(picker);
        if searchable {
            search.update(cx, |s, cx| s.focus(window, cx));
        } else {
            focus.focus(window, cx);
        }
        self.sync(cx);
    }

    pub fn open_command_panel(
        &mut self,
        key: usize,
        row: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(spec) = serde_json::from_value::<PanelSpec>(row["spec"].clone()) else {
            return;
        };
        let command = row["command"].as_str().unwrap_or_default().to_string();
        let argv: Vec<String> = row["argv"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if let Some(conv) = self.by_key(key) {
            conv.spoke = true;
            if conv.turns.last().is_some_and(is_bare_slash_turn) {
                conv.turns.pop();
            }
        }
        self.picker = None;
        self.command_picker = None;
        let tab = self
            .command_panel
            .as_ref()
            .filter(|p| p.key == key && p.command == command && p.argv == argv)
            .map(|p| p.tab.min(spec.pages.len().saturating_sub(1)))
            .unwrap_or(0);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.command_panel = Some(CommandPanel {
            key,
            command,
            argv,
            spec,
            tab,
            busy: false,
            focus,
        });
        self.sync(cx);
    }

    pub fn command_modal_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.command_picker.take().is_some() || self.command_panel.take().is_some() {
            self.refocus(window, cx);
            self.sync(cx);
            return true;
        }
        false
    }

    pub fn command_picker_move(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self.command_picker.as_mut() else {
            return false;
        };
        if picker.filtered.is_empty() {
            return true;
        }
        let n = picker.filtered.len() as isize;
        picker.at = (picker.at as isize + by).rem_euclid(n) as usize;
        picker.scroll.scroll_to_item(picker.at);
        cx.notify();
        true
    }

    pub fn command_panel_step_tab(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.command_panel.as_mut() else {
            return false;
        };
        if panel.spec.pages.len() <= 1 {
            return true;
        }
        let n = panel.spec.pages.len() as isize;
        panel.tab = (panel.tab as isize + by).rem_euclid(n) as usize;
        cx.notify();
        true
    }

    pub fn command_picker_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self.command_picker.as_ref() else {
            return false;
        };
        if picker.has_space_key() {
            self.command_picker_pick(Some(" "), window, cx);
            return true;
        }
        false
    }

    pub fn command_picker_pick_id(
        &mut self,
        id: String,
        key_suffix: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .command_picker
            .as_ref()
            .is_some_and(|p| p.command.trim_start_matches('/') == "help")
        {
            self.command_picker = None;
            let cmd = id.trim_start_matches('/').to_string();
            self.act(crate::app::Act::Slash(cmd), window, cx);
            return;
        }
        let Some(picker) = self.command_picker.as_mut() else {
            return;
        };
        if picker.busy {
            return;
        }
        let conv_key = picker.key;
        let line = build_command_line(&picker.command, &picker.argv);
        let pick = match key_suffix {
            Some(k) if !k.is_empty() => format!("{id}:{k}"),
            _ => id,
        };
        picker.busy = true;
        let row = json!({"type": "command", "line": line, "pick": pick});
        self.send(conv_key, "command-pick", row, window, cx);
        cx.notify();
    }

    pub fn command_picker_pick(
        &mut self,
        key_suffix: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self
            .command_picker
            .as_ref()
            .and_then(|p| p.selected_item().map(|it| it.id.clone()))
            .or_else(|| {
                self.command_picker
                    .as_ref()
                    .and_then(|p| p.spec.items.first().map(|it| it.id.clone()))
            });
        let Some(id) = id else {
            return;
        };
        self.command_picker_pick_id(id, key_suffix, window, cx);
    }

    fn command_panel_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.command_panel.as_mut() else {
            return;
        };
        if panel.busy {
            return;
        }
        let conv_key = panel.key;
        let line = build_command_line(&panel.command, &panel.argv);
        panel.busy = true;
        let row = json!({"type": "command", "line": line});
        self.send(conv_key, "command-pick", row, window, cx);
        cx.notify();
    }

    pub fn command_picker_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.command_picker.as_ref()?;
        let ink = ink(cx);
        let total = picker.spec.items.len();
        let shown = picker.filtered.len();
        let searchable = picker.searchable();
        let count_text = if shown == total {
            format!("{total}")
        } else {
            format!("{shown} of {total}")
        };
        let shade = if cx.theme().mode.is_dark() { 0.5 } else { 0.24 };

        let header = h_flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(16.))
            .py(px(12.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(ink.size(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink.text)
                            .truncate()
                            .child(picker.spec.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(7.))
                            .py(px(1.))
                            .rounded(ink.round)
                            .bg(ink.code)
                            .text_size(ink.size(11.5))
                            .text_color(ink.mute)
                            .child(count_text),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .when(picker.busy, |s| s.child(spinner(ink.mute)))
                    .child(
                        Button::new("cmd-picker-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Close).size(px(14.)))
                            .tooltip("Close (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command_modal_dismiss(window, cx);
                            })),
                    ),
            );

        let search_bar = searchable.then(|| {
            h_flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(8.))
                .border_b(ink.edge)
                .border_color(ink.line)
                .child(Icon::new(GIcon::Search).size(px(14.)).text_color(ink.mute))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&picker.search)
                            .appearance(false)
                            .text_size(ink.size(14.)),
                    ),
                )
        });

        let list = if picker.filtered.is_empty() {
            div()
                .px(px(16.))
                .py(px(28.))
                .text_size(ink.size(13.5))
                .text_color(ink.mute)
                .child("Nothing matches")
                .into_any_element()
        } else {
            let mut rows = v_flex()
                .id("cmd-picker-list")
                .max_h(px(430.))
                .overflow_y_scroll()
                .track_scroll(&picker.scroll)
                .p(px(8.))
                .gap(px(2.));

            let mut prev_orig: Option<usize> = None;
            for (vis, &orig) in picker.filtered.iter().enumerate() {
                let item = &picker.spec.items[orig];
                let gap = prev_orig.is_some_and(|prev| {
                    ((prev + 1)..=orig).any(|idx| picker.spec.items[idx].gap_before)
                });
                prev_orig = Some(orig);

                let active = vis == picker.at;
                let selected = !picker.spec.cursor_only
                    && picker.spec.selected_id.as_deref() == Some(item.id.as_str());
                let label = item.label.trim().to_string();
                let parsed = parse_desc(item.description.as_deref());
                let help_list = picker.command.trim_start_matches('/') == "help";
                let stacked = !help_list && parsed.text.chars().count() > 42;
                let id_for_click = item.id.clone();

                let mut row_actions = Vec::new();
                for key in &picker.spec.keys {
                    if row_key_applicable(&picker.command, item, key) {
                        let action_label = row_action_label(item, key, &parsed);
                        let item_id = item.id.clone();
                        let k = key.key.clone();
                        row_actions.push((action_label, item_id, k));
                    }
                }

                let action_buttons = (!row_actions.is_empty()).then(|| {
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .when(!active, |s| {
                            s.invisible().group_hover("cmd-row", |s| s.visible())
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(row_actions.into_iter().enumerate().map(
                            |(ki, (btn_label, item_id, k))| {
                                Button::new(("cmd-row-act", vis * 8 + ki))
                                    .outline()
                                    .xsmall()
                                    .rounded(ink.round)
                                    .label(btn_label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.command_picker_pick_id(
                                            item_id.clone(),
                                            Some(&k),
                                            window,
                                            cx,
                                        );
                                    }))
                            },
                        ))
                });

                let row_inner = if stacked {
                    v_flex()
                        .w_full()
                        .gap(px(3.))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(ink.size(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ink.text)
                                        .truncate()
                                        .child(label),
                                )
                                .children(parsed.badge.as_ref().map(|b| render_badge(b, &ink)))
                                .child(div().flex_1())
                                .children(action_buttons)
                                .when(selected, |s| {
                                    s.child(
                                        Icon::new(GIcon::Check)
                                            .size(px(14.))
                                            .text_color(ink.text),
                                    )
                                }),
                        )
                        .when(!parsed.text.is_empty(), |s| {
                            s.child(
                                div()
                                    .text_size(ink.size(12.5))
                                    .line_height(ink.size(18.))
                                    .text_color(ink.mute)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(parsed.text),
                            )
                        })
                        .into_any_element()
                } else if help_list {
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_none()
                                .w(px(136.))
                                .text_size(ink.size(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink.text)
                                .truncate()
                                .child(label),
                        )
                        .when(!parsed.text.is_empty(), |s| {
                            s.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(ink.size(12.5))
                                    .text_color(ink.mute)
                                    .child(parsed.text),
                            )
                        })
                        .into_any_element()
                } else {
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(ink.size(13.5))
                                .when(selected || item.id == "all", |s| {
                                    s.font_weight(FontWeight::MEDIUM)
                                })
                                .text_color(ink.text)
                                .truncate()
                                .child(label),
                        )
                        .children(action_buttons)
                        .children(parsed.badge.as_ref().map(|b| render_badge(b, &ink)))
                        .when(!parsed.text.is_empty(), |s| {
                            s.child(
                                div()
                                    .flex_none()
                                    .max_w(relative(0.45))
                                    .truncate()
                                    .text_size(ink.size(12.5))
                                    .text_color(ink.mute)
                                    .child(parsed.text),
                            )
                        })
                        .when(parsed.chevron, |s| {
                            s.child(
                                Icon::new(GIcon::ChevronRight)
                                    .size(px(13.))
                                    .text_color(ink.mute),
                            )
                        })
                        .when(selected, |s| {
                            s.child(
                                Icon::new(GIcon::Check)
                                    .size(px(14.))
                                    .text_color(ink.text),
                            )
                        })
                        .into_any_element()
                };

                rows = rows.child(
                    v_flex()
                        .flex_none()
                        .when(gap, |s| {
                            s.child(div().mx(px(10.)).my(px(5.)).h(px(1.)).bg(ink.line))
                        })
                        .child(
                            div()
                                .id(("cmd-picker-row", vis))
                                .group("cmd-row")
                                .w_full()
                                .px(px(12.))
                                .py(px(if stacked { 8. } else { 7. }))
                                .rounded(ink.round)
                                .cursor_pointer()
                                .when(active, |s| s.bg(ink.pick))
                                .when(!active, |s| s.hover(|s| s.bg(ink.hover)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.command_picker_pick_id(
                                        id_for_click.clone(),
                                        None,
                                        window,
                                        cx,
                                    );
                                }))
                                .child(row_inner),
                        ),
                );
            }
            rows.into_any_element()
        };

        let enter_label = picker
            .spec
            .enter
            .clone()
            .unwrap_or_else(|| "select".into());

        let footer = h_flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(14.))
            .py(px(8.))
            .border_t(ink.edge)
            .border_color(ink.line)
            .bg(ink.code)
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        h_flex()
                            .id("cmd-picker-enter")
                            .items_center()
                            .gap(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(ink.text))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command_picker_pick(None, window, cx);
                            }))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(ink.frame)
                                    .border(ink.edge)
                                    .border_color(ink.line)
                                    .text_size(ink.size(11.))
                                    .child("↵"),
                            )
                            .child(enter_label),
                    )
                    .children(picker.spec.keys.iter().enumerate().map(|(ki, k)| {
                        let key_str = k.key.clone();
                        let cap = keycap_label(&k.key);
                        let label = k.label.clone();
                        h_flex()
                            .id(("cmd-picker-key", ki))
                            .items_center()
                            .gap(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(ink.text))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.command_picker_pick(Some(&key_str), window, cx);
                            }))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(ink.frame)
                                    .border(ink.edge)
                                    .border_color(ink.line)
                                    .text_size(ink.size(11.))
                                    .child(cap),
                            )
                            .child(label)
                    }))
                    .when_some(
                        picker
                            .spec
                            .footer
                            .as_deref()
                            .filter(|f| !f.trim().is_empty()),
                        |s, text| s.child(div().truncate().child(text.trim().to_string())),
                    ),
            )
            .child(div().flex_none().child("Esc close"));

        let focus = picker.focus.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .px(px(24.))
                .bg(black().opacity(shade))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.command_modal_dismiss(window, cx);
                    }),
                )
                .child(
                    v_flex()
                        .track_focus(&focus)
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            let Some(p) = this.command_picker.as_ref() else {
                                return;
                            };
                            let key = ev.keystroke.key.as_str();
                            let empty_search = !p.searchable()
                                || p.search.read(cx).value().is_empty();
                            if key == "enter" && !p.searchable() {
                                cx.stop_propagation();
                                this.command_picker_pick(None, window, cx);
                                return;
                            }
                            if key == "space" && empty_search && p.has_space_key() {
                                cx.stop_propagation();
                                this.command_picker_pick(Some(" "), window, cx);
                                return;
                            }
                            if (!p.searchable() || ev.keystroke.modifiers.alt)
                                && let Some(found) = p
                                    .spec
                                    .keys
                                    .iter()
                                    .find(|k| k.key != " " && k.key.eq_ignore_ascii_case(key))
                                    .map(|k| k.key.clone())
                            {
                                cx.stop_propagation();
                                this.command_picker_pick(Some(&found), window, cx);
                            }
                        }))
                        .w_full()
                        .max_w(px(640.))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(header)
                        .children(search_bar)
                        .child(list)
                        .child(footer),
                )
                .into_any_element(),
        )
    }

    pub fn command_panel_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.command_panel.as_ref()?;
        let ink = ink(cx);
        let shade = if cx.theme().mode.is_dark() { 0.5 } else { 0.24 };
        let pages = &panel.spec.pages;
        let current = panel.page();
        let copy_text = panel.plain_page_text();

        let header = h_flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(16.))
            .py(px(12.))
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(ink.size(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink.text)
                            .truncate()
                            .child(panel.spec.title.clone()),
                    )
                    .when(pages.len() > 1, |s| {
                        s.child(
                            div()
                                .flex_none()
                                .px(px(7.))
                                .py(px(1.))
                                .rounded(ink.round)
                                .bg(ink.code)
                                .text_size(ink.size(11.5))
                                .text_color(ink.mute)
                                .child(format!("{} of {}", panel.tab + 1, pages.len())),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .when(panel.busy, |s| s.child(spinner(ink.mute)))
                    .when(panel.spec.refreshable, |s| {
                        s.child(
                            Button::new("cmd-panel-refresh")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(GIcon::Working).size(px(14.)))
                                .tooltip("Refresh")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command_panel_refresh(window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("cmd-panel-copy")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Copy).size(px(14.)))
                            .tooltip("Copy page")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                flash::copy(copy_text.clone(), cx);
                            })),
                    )
                    .child(
                        Button::new("cmd-panel-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(GIcon::Close).size(px(14.)))
                            .tooltip("Close (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command_modal_dismiss(window, cx);
                            })),
                    ),
            );

        let tab_bar = (pages.len() > 1).then(|| {
            h_flex()
                .id("cmd-panel-tabs")
                .flex_none()
                .overflow_x_scroll()
                .gap(px(4.))
                .px(px(12.))
                .py(px(8.))
                .border_b(ink.edge)
                .border_color(ink.line)
                .bg(ink.code)
                .children(pages.iter().enumerate().map(|(i, page)| {
                    let active = i == panel.tab;
                    let label = if page.tab.is_empty() {
                        page.title.clone()
                    } else {
                        page.tab.clone()
                    };
                    div()
                        .id(("cmd-panel-tab", i))
                        .flex_none()
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(ink.round)
                        .cursor_pointer()
                        .text_size(ink.size(12.5))
                        .when(active, |s| {
                            s.bg(ink.pick)
                                .text_color(ink.text)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(!active, |s| {
                            s.text_color(ink.mute).hover(|s| s.bg(ink.hover))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(p) = this.command_panel.as_mut() {
                                p.tab = i;
                                cx.notify();
                            }
                        }))
                        .child(label)
                }))
        });

        let subtitle = current
            .filter(|p| !p.title.is_empty() && p.title != panel.spec.title)
            .map(|p| {
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(7.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .text_size(ink.size(12.5))
                    .text_color(ink.mute)
                    .truncate()
                    .child(p.title.clone())
            });

        let body = if let Some(page) = current {
            let mut lines = v_flex()
                .w_full()
                .py(px(8.))
                .font_family(ink.mono.clone())
                .text_size(ink.mono_size)
                .line_height(ink.mono_size * 1.6);
            for spans in &page.lines {
                let row_bg = panel_line_bg(spans, &ink);
                let (text, highlights) = build_panel_line(spans, &ink);
                lines = lines.child(
                    div()
                        .w_full()
                        .px(px(16.))
                        .whitespace_nowrap()
                        .when_some(row_bg, |s, bg| s.bg(bg))
                        .child(if text.is_empty() {
                            div().h(ink.mono_size * 1.6).into_any_element()
                        } else {
                            StyledText::new(text)
                                .with_highlights(highlights)
                                .into_any_element()
                        }),
                );
            }
            div()
                .id("cmd-panel-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .overflow_x_scroll()
                .bg(ink.page)
                .child(lines)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .px(px(16.))
                .py(px(24.))
                .text_color(ink.mute)
                .child("Nothing to show")
                .into_any_element()
        };

        let footer = h_flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px(px(14.))
            .py(px(8.))
            .border_t(ink.edge)
            .border_color(ink.line)
            .bg(ink.code)
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .child(if pages.len() > 1 {
                "← → switch tabs"
            } else {
                ""
            })
            .child("Esc close");

        let focus = panel.focus.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(56.))
                .px(px(24.))
                .bg(black().opacity(shade))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.command_modal_dismiss(window, cx);
                    }),
                )
                .child(
                    v_flex()
                        .track_focus(&focus)
                        .w_full()
                        .max_w(px(820.))
                        .h(px(580.))
                        .border(ink.edge)
                        .border_color(ink.line)
                        .rounded(ink.round)
                        .bg(ink.frame)
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(header)
                        .children(tab_bar)
                        .children(subtitle)
                        .child(body)
                        .child(footer),
                )
                .into_any_element(),
        )
    }
}

fn panel_fg(role: &str, ink: &Ink) -> Hsla {
    match role {
        "diff_add_fg" | "success" | "cache_hit" => ink.add,
        "diff_del_fg" | "error" | "error_soft" | "rose" => ink.del,
        "accent" | "accent_soft" | "tool_accent" | "info" => ink.warn,
        "text_dim" | "text_muted" | "text_faint" | "tool_dim" | "diff_gutter" => ink.mute,
        _ => ink.text,
    }
}

fn panel_line_bg(spans: &[PanelSpan], ink: &Ink) -> Option<Hsla> {
    for span in spans {
        if let Some(fg) = span.style.as_ref().and_then(|s| s.fg.as_deref()) {
            if fg == "diff_add_fg" {
                return Some(ink.add.opacity(0.08));
            }
            if fg == "diff_del_fg" {
                return Some(ink.del.opacity(0.08));
            }
        }
    }
    None
}

fn build_panel_line(spans: &[PanelSpan], ink: &Ink) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let piece = span.text.replace(' ', "\u{a0}");
        let start = text.len();
        text.push_str(&piece);
        let end = text.len();
        if start == end {
            continue;
        }
        if let Some(style) = &span.style {
            let color = style
                .fg
                .as_deref()
                .map(|r| panel_fg(r, ink))
                .or_else(|| style.dim.then_some(ink.mute));
            let weight = style.bold.then_some(FontWeight::SEMIBOLD);
            let font_style = style.italic.then_some(FontStyle::Italic);
            if color.is_some() || weight.is_some() || font_style.is_some() {
                highlights.push((
                    start..end,
                    HighlightStyle {
                        color,
                        font_weight: weight,
                        font_style,
                        ..Default::default()
                    },
                ));
            }
        }
    }
    (text, highlights)
}

pub fn card_view(spec: &CardSpec, ink: &Ink) -> Div {
    let mut card = v_flex()
        .w_full()
        .rounded(ink.round)
        .bg(ink.frame)
        .border(ink.edge)
        .border_color(ink.line)
        .px(px(14.))
        .py(px(12.))
        .gap(px(8.));

    let mut head = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(
            div()
                .min_w_0()
                .text_size(ink.size(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink.text)
                .truncate()
                .child(spec.title.clone()),
        );

    let mut meta = h_flex().flex_none().items_center().gap(px(8.));
    if let Some((done, total)) = spec.meter.filter(|(_, t)| *t > 0) {
        let pct = (done.min(total) as f32 / total as f32).clamp(0.0, 1.0);
        meta = meta.child(
            h_flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(64.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(ink.pick)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(pct))
                                .rounded_full()
                                .bg(ink.text),
                        ),
                )
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink.text)
                        .child(format!("{done}/{total}")),
                ),
        );
    }
    if let Some(status) = spec.status.as_deref().filter(|s| !s.is_empty()) {
        meta = meta.child(
            div()
                .px(px(7.))
                .py(px(1.))
                .rounded(ink.round)
                .bg(ink.code)
                .text_size(ink.size(11.5))
                .text_color(ink.mute)
                .child(status.to_string()),
        );
    }
    head = head.child(meta);
    card = card.child(head);

    if !spec.rows.is_empty() {
        let mut rows = v_flex().gap(px(4.));
        for row in &spec.rows {
            rows = rows.child(
                h_flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(ink.size(13.5))
                    .line_height(ink.size(20.))
                    .when_some(row.mark.as_deref(), |s, mark| {
                        let color = if mark == "✓" { ink.add } else { ink.mute };
                        s.child(
                            div()
                                .flex_none()
                                .min_w(px(16.))
                                .text_color(color)
                                .child(mark.to_string()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(if row.dim { ink.mute } else { ink.text })
                            .child(row.text.clone()),
                    ),
            );
        }
        card = card.child(rows);
    }
    card
}

fn has_column_padding(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.contains("   ")
}

fn is_tabular_output(lines: &[&str]) -> bool {
    let padded = lines.iter().filter(|l| has_column_padding(l)).count();
    padded >= 2
}

pub fn notice_card(key: SharedString, text: &str, ink: &Ink) -> Div {
    let trimmed = text.trim_end();
    let lines: Vec<&str> = trimmed.lines().collect();
    let tabular = is_tabular_output(&lines);
    let full_copy = trimmed.to_string();

    let (title, body_lines): (Option<&str>, &[&str]) = if lines.len() >= 2 {
        let first = lines[0].trim();
        let first_is_header = !first.is_empty()
            && first.chars().count() <= 80
            && !has_column_padding(lines[0])
            && (tabular
                || first.ends_with(':')
                || lines.get(1).is_some_and(|l| l.trim().is_empty()));
        if first_is_header {
            let rest = &lines[1..];
            let rest = if rest.first().is_some_and(|l| l.trim().is_empty()) {
                &rest[1..]
            } else {
                rest
            };
            (Some(first), rest)
        } else {
            (None, &lines)
        }
    } else {
        (None, &lines)
    };

    let make_copy_btn = || {
        let copy_text = full_copy.clone();
        Button::new(SharedString::from(format!("{key}-copy")))
            .ghost()
            .xsmall()
            .icon(Icon::new(GIcon::Copy).size(px(13.)))
            .tooltip("Copy")
            .on_click(move |_, _, cx| {
                flash::copy(copy_text.clone(), cx);
            })
    };

    let mut card = v_flex()
        .w_full()
        .rounded(ink.round)
        .bg(ink.frame)
        .border(ink.edge)
        .border_color(ink.line)
        .overflow_hidden();

    if let Some(title) = title {
        card = card.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(14.))
                .py(px(8.))
                .border_b(ink.edge)
                .border_color(ink.line)
                .bg(ink.code)
                .child(
                    div()
                        .min_w_0()
                        .text_size(ink.size(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink.text)
                        .truncate()
                        .child(title.to_string()),
                )
                .child(make_copy_btn()),
        );
    }

    if tabular {
        let mut mono = v_flex()
            .px(px(14.))
            .py(px(10.))
            .font_family(ink.mono.clone())
            .text_size(ink.mono_size)
            .line_height(ink.mono_size * 1.55);

        for (i, line) in body_lines.iter().enumerate() {
            let t = line.trim();
            if t.is_empty() {
                mono = mono.child(div().h(ink.mono_size * 0.9));
                continue;
            }
            let is_heading = (i == 0 && title.is_some() && has_column_padding(line))
                || t.starts_with("TOTAL")
                || t.ends_with(':');
            let preserved = line.replace(' ', "\u{a0}");
            mono = mono.child(
                div()
                    .whitespace_nowrap()
                    .text_color(if t.ends_with(':') {
                        ink.mute
                    } else {
                        ink.text
                    })
                    .when(is_heading, |s| s.font_weight(FontWeight::SEMIBOLD))
                    .child(preserved),
            );
        }

        let scroller = div()
            .id(SharedString::from(format!("{key}-tab")))
            .w_full()
            .max_h(px(380.))
            .overflow_y_scroll()
            .overflow_x_scroll()
            .child(mono);

        if title.is_none() {
            card = card.child(
                div()
                    .relative()
                    .w_full()
                    .child(scroller)
                    .child(div().absolute().top(px(6.)).right(px(6.)).child(make_copy_btn())),
            );
        } else {
            card = card.child(scroller);
        }
    } else {
        let mut rows = v_flex()
            .w_full()
            .px(px(14.))
            .py(px(11.))
            .gap(px(4.))
            .text_size(ink.size(13.5))
            .line_height(ink.size(20.));

        for line in body_lines {
            let t = line.trim();
            if t.is_empty() {
                rows = rows.child(div().h(px(6.)));
                continue;
            }
            if t.ends_with(':') && !t.contains(" — ") && t.chars().count() <= 48 {
                rows = rows.child(
                    div()
                        .pt(px(4.))
                        .text_size(ink.size(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink.mute)
                        .child(t.to_string()),
                );
                continue;
            }
            if let Some((left, right)) = t.split_once(" — ") {
                let left = left.trim_start_matches(['·', '-', '•', ' ']).trim();
                rows = rows.child(
                    div()
                        .w_full()
                        .child(
                            StyledText::new(format!("{left} — {right}")).with_highlights([
                                (
                                    0..left.len(),
                                    HighlightStyle {
                                        color: Some(ink.text),
                                        font_weight: Some(FontWeight::MEDIUM),
                                        ..Default::default()
                                    },
                                ),
                                (
                                    left.len()..(left.len() + " — ".len() + right.len()),
                                    HighlightStyle {
                                        color: Some(ink.mute),
                                        ..Default::default()
                                    },
                                ),
                            ]),
                        ),
                );
                continue;
            }
            rows = rows.child(div().text_color(ink.text).child(t.to_string()));
        }

        let scroller = div()
            .id(SharedString::from(format!("{key}-body")))
            .w_full()
            .max_h(px(400.))
            .overflow_y_scroll()
            .child(rows);

        if title.is_none() {
            card = card.child(
                div()
                    .relative()
                    .w_full()
                    .child(scroller)
                    .child(div().absolute().top(px(6.)).right(px(6.)).child(make_copy_btn())),
            );
        } else {
            card = card.child(scroller);
        }
    }

    card
}

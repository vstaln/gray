use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, Kinds, Tab};
use crate::icons::GIcon;
use crate::prefs::{CODE_SIZE, TEXT_SIZE, WIDTHS, label};
use crate::theme::{Ink, Mode, Skin, hex, ink, titled};

const TABS: [(&str, Tab); 3] = [
    ("Appearance", Tab::Appearance),
    ("Shortcuts", Tab::Shortcuts),
    ("Plugins", Tab::Plugins),
];

fn row(title: impl Into<SharedString>, control: impl IntoElement, ink: &Ink) -> Div {
    h_flex()
        .min_h(px(48.))
        .py(px(6.))
        .gap(px(16.))
        .justify_between()
        .border_b_1()
        .border_color(ink.line)
        .child(div().min_w_0().child(title.into()))
        .child(div().flex_none().child(control))
}

fn shown(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), Into::into)
}

impl Gray {
    fn segments(
        &self,
        id: String,
        options: Vec<(String, bool, Act)>,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = h_flex().p(px(3.)).gap(px(2.)).rounded(px(10.)).bg(ink.pick);
        for (name, on, act) in options {
            out = out.child(
                h_flex()
                    .id(SharedString::from(format!("{id}-{name}")))
                    .h(ink.size(26.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(ink.size(12.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.mute })
                    .when(on, |s| s.bg(ink.page).shadow_xs())
                    .when(!on, |s| s.hover(|s| s.text_color(ink.text)))
                    .child(name)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            );
        }
        out
    }

    fn stepper(&self, key: &'static str, default: f32, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let size = self.prefs.size(key, default);
        let step = |sign: &'static str, by: f32| {
            let to = (size + by).round();
            let value = (to != default).then(|| json!(to));
            Button::new(SharedString::from(format!("{key}{sign}")))
                .ghost()
                .small()
                .label(sign)
                .disabled(!(10. ..=22.).contains(&to))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Set(key, value.clone()), window, cx)
                }))
        };
        h_flex()
            .gap(px(4.))
            .child(step("−", -1.))
            .child(
                div()
                    .w(px(28.))
                    .text_center()
                    .text_color(ink.text)
                    .child(format!("{size}")),
            )
            .child(step("+", 1.))
    }

    fn font(
        &self,
        kind: Kinds,
        name: SharedString,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .id(SharedString::from(format!("{kind:?}")))
            .h(ink.size(28.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(8.))
            .cursor_pointer()
            .text_color(ink.text)
            .hover(|s| s.bg(ink.hover))
            .font_family(name.clone())
            .child(name)
            .child(Icon::new(GIcon::ChevronDown).size(px(10.)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(kind, window, cx)))
            .into_any_element()
    }

    fn tile(&self, skin: &Skin, on: bool, ink: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let shade = &skin.shade;
        let bar =
            |color: u32, width: f32| div().h(px(4.)).w(px(width)).rounded_full().bg(hex(color));
        let act = skin.wear();
        v_flex()
            .id(SharedString::from(format!("theme-{}", skin.id)))
            .w(px(126.))
            .gap(px(6.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)))
            .child(
                h_flex()
                    .h(px(72.))
                    .rounded(px(12.))
                    .overflow_hidden()
                    .border_2()
                    .border_color(if on { ink.accent } else { hex(shade.line) })
                    .bg(hex(shade.page))
                    .child(
                        div()
                            .w(px(26.))
                            .h_full()
                            .flex_none()
                            .rounded_l(px(10.))
                            .bg(hex(shade.frame)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .px(px(10.))
                            .gap(px(6.))
                            .child(bar(shade.text, 58.))
                            .child(bar(shade.mute, 40.))
                            .child(
                                h_flex()
                                    .gap(px(4.))
                                    .child(bar(shade.key, 14.))
                                    .child(bar(shade.func, 22.))
                                    .child(bar(shade.str, 16.)),
                            )
                            .child(bar(shade.accent, 24.)),
                    ),
            )
            .child(
                div()
                    .px(px(2.))
                    .truncate()
                    .text_size(ink.size(12.))
                    .text_color(if on { ink.text } else { ink.mute })
                    .child(skin.name.clone()),
            )
    }

    fn appearance(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let dark = cx.theme().mode.is_dark();
        let mode = self.prefs.mode();
        let modes = Mode::ALL
            .into_iter()
            .map(|m| {
                let value = (m != Mode::System).then(|| json!(m.name().to_lowercase()));
                (m.name().to_string(), m == mode, Act::Set("mode", value))
            })
            .collect();
        let width = self.prefs.width().0;
        let widths = WIDTHS
            .into_iter()
            .map(|(name, _)| {
                let value = (name != "Medium").then(|| json!(name.to_lowercase()));
                (name.to_string(), name == width, Act::Set("width", value))
            })
            .collect();
        let chosen = self.skin(dark).map(|s| s.id.clone());
        let mut tiles = h_flex().flex_wrap().items_start().gap(px(14.)).py(px(16.));
        for skin in self.skins.iter().filter(|s| s.dark == dark) {
            let on = chosen.as_ref().is_some_and(|c| *c == skin.id);
            tiles = tiles.child(self.tile(skin, on, ink, cx));
        }
        let mut colors = h_flex().gap(px(18.));
        if !self.colors(cx).is_empty() {
            colors = colors.child(
                Button::new("uncolor")
                    .ghost()
                    .small()
                    .label("Reset")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.act(Act::Uncolor, window, cx)),
                    ),
            );
        }
        for (name, state) in &self.swatches {
            let title = titled(name);
            colors = colors.child(
                h_flex()
                    .gap(px(8.))
                    .text_color(ink.text)
                    .child(
                        div()
                            .p(px(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(ink.mute)
                            .child(
                                ColorPicker::new(state)
                                    .small()
                                    .anchor(Anchor::TopRight)
                                    .accessibility_label(title.clone()),
                            ),
                    )
                    .child(title),
            );
        }
        let steps = self.prefs.open_steps();
        v_flex()
            .child(row(
                "Mode",
                self.segments("mode".into(), modes, ink, cx),
                ink,
            ))
            .child(row("Colors", colors, ink))
            .child(row(
                "Text",
                h_flex()
                    .gap(px(8.))
                    .child(self.font(Kinds::TextFonts, self.prefs.text_font(), ink, cx))
                    .child(self.stepper("text_size", TEXT_SIZE, ink, cx)),
                ink,
            ))
            .child(row(
                "Your words",
                self.font(Kinds::PromptFonts, self.prefs.prompt_font(), ink, cx),
                ink,
            ))
            .child(row(
                "Code",
                h_flex()
                    .gap(px(8.))
                    .child(self.font(Kinds::CodeFonts, self.prefs.code_font(), ink, cx))
                    .child(self.stepper("code_size", CODE_SIZE, ink, cx)),
                ink,
            ))
            .child(row(
                "Conversation width",
                self.segments("width".into(), widths, ink, cx),
                ink,
            ))
            .child(row(
                "Keep steps open",
                Switch::new("open-steps")
                    .checked(steps)
                    .accessibility_label("Keep steps open")
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        this.act(Act::Set("open_steps", on.then(|| json!(true))), window, cx)
                    })),
                ink,
            ))
            .child(tiles)
    }

    fn shortcuts(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex();
        let mut listed = self.prefs.shortcuts();
        if let Some(id) = &self.recording
            && listed.iter().all(|s| s.id != *id)
        {
            listed.push(crate::prefs::Shortcut {
                id: id.clone(),
                title: id.clone(),
                keys: None,
                changed: false,
            });
        }
        for shortcut in listed {
            let live = self.recording.as_ref() == Some(&shortcut.id);
            let keys = shortcut.keys.as_deref().map(label);
            let (record, unset) = (shortcut.id.clone(), shortcut.id.clone());
            let command = shortcut.id.starts_with('/');
            let chip = h_flex()
                .id(SharedString::from(format!("keys-{}", shortcut.id)))
                .h(ink.size(28.))
                .min_w(px(96.))
                .px(px(10.))
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(if live { ink.accent } else { ink.line })
                .text_size(ink.size(12.))
                .text_color(if keys.is_some() && !live {
                    ink.text
                } else {
                    ink.mute
                })
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .child(match keys {
                    _ if live => "Press keys".into(),
                    Some(keys) => keys,
                    None => "None".into(),
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Record(record.clone()), window, cx)
                }));
            let control = h_flex()
                .gap(px(6.))
                .when(shortcut.changed && !live, |s| {
                    s.child(
                        Button::new(SharedString::from(format!("unset-{}", shortcut.id)))
                            .ghost()
                            .small()
                            .label(if command { "Remove" } else { "Reset" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(Act::Unset(unset.clone()), window, cx)
                            })),
                    )
                })
                .child(chip);
            out = out.child(row(shortcut.title, control, ink));
        }
        out.child(
            div().py(px(14.)).ml(px(-8.)).child(
                Button::new("bind")
                    .ghost()
                    .small()
                    .icon(GIcon::Plus)
                    .label("Shortcut for a command")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_picker(Kinds::Bindable, window, cx)
                    })),
            ),
        )
    }

    fn plugins(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex();
        for plugin in &self.plugins {
            let name = plugin.name.clone();
            let busy = self.busy.contains(&plugin.name);
            out = out.child(
                h_flex()
                    .min_h(px(48.))
                    .gap(px(16.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(plugin.title.clone()),
                    )
                    .when(busy, |s| s.child(Spinner::new().xsmall().color(ink.mute)))
                    .child(
                        Switch::new(SharedString::from(format!("plugin-{name}")))
                            .checked(plugin.enabled)
                            .disabled(busy)
                            .accessibility_label(plugin.title.clone())
                            .on_change(cx.listener(move |this, on: &bool, window, cx| {
                                this.act(Act::Toggle(name.clone(), *on), window, cx)
                            })),
                    ),
            );
            if !plugin.enabled {
                continue;
            }
            for option in &plugin.options {
                let id = format!("{}-{}", plugin.name, option.key);
                let act = {
                    let (plugin, key) = (plugin.name.clone(), option.key.clone());
                    move |value: Value| Act::Choose(plugin.clone(), key.clone(), value)
                };
                let control = if let Value::Bool(on) = option.value {
                    Switch::new(SharedString::from(id))
                        .checked(on)
                        .accessibility_label(option.label.clone())
                        .on_change(cx.listener(move |this, on: &bool, window, cx| {
                            this.act(act(json!(on)), window, cx)
                        }))
                        .into_any_element()
                } else {
                    let options = option
                        .choices
                        .iter()
                        .map(|c| (shown(c), *c == option.value, act(c.clone())))
                        .collect();
                    self.segments(id, options, ink, cx).into_any_element()
                };
                out = out.child(
                    row(option.label.clone(), control, ink)
                        .pl(px(20.))
                        .text_color(ink.text),
                );
            }
        }
        out
    }

    pub fn settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let tab = self.settings.unwrap_or(Tab::Appearance);
        let tabs = TABS.map(|(name, t)| {
            div()
                .id(name)
                .cursor_pointer()
                .text_color(if t == tab { ink.text } else { ink.mute })
                .hover(|s| s.text_color(ink.text))
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| this.act(Act::Tab(t), window, cx)))
        });
        let body = match tab {
            Tab::Appearance => self.appearance(&ink, cx),
            Tab::Shortcuts => self.shortcuts(&ink, cx),
            Tab::Plugins => self.plugins(&ink, cx),
        };
        v_flex()
            .track_focus(&self.settings_focus)
            .size_full()
            .text_size(ink.size(14.))
            .child(
                h_flex()
                    .h(px(72.))
                    .flex_none()
                    .pl(px(self.inset()))
                    .pr(px(16.))
                    .child(
                        h_flex()
                            .gap(px(28.))
                            .font_family(self.prefs.prompt_font())
                            .text_size(ink.size(22.))
                            .children(tabs),
                    )
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "close-settings",
                        GIcon::Close,
                        "Close",
                        Act::Settings,
                        cx,
                    )),
            )
            .child(
                div()
                    .id(SharedString::from(format!("settings-{tab:?}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pl(px(self.inset()))
                    .pr(px(24.))
                    .pb(px(32.))
                    .child(body.w_full().max_w(px(686.))),
            )
            .into_any_element()
    }
}

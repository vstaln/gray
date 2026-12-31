use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Choice, Gray, Kinds};
use crate::art::icons::GIcon;
use crate::art::motion;
use crate::extend::plugins::{self, Owner};
use crate::look::hexart;
use crate::look::studio::{Do, WIDE};
use crate::look::theme::{Ink, Skin, find, hex, ink, px};
use crate::look::wallpaper::Source;

const ACROSS: usize = 2;
const AROUND: usize = 7;

fn bar(color: u32, much: f32) -> Div {
    div().h(px(3.)).w(relative(much)).bg(hex(color))
}

pub fn art(place: &str, source: Source) -> AnyElement {
    match source {
        Source::Drawing(path) => img(path)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        source => hexart::picture(hexart::slot(&format!("{place} {}", source.key())), source)
            .into_any_element(),
    }
}

pub fn miniature(skin: &Skin, wall: Option<Source>, high: f32, on: Hsla) -> Div {
    let shade = &skin.shade;
    let page = hex(shade.page);
    let line = || h_flex().w_full().gap(px(3.));
    let side = v_flex()
        .flex_none()
        .w(relative(0.24))
        .h_full()
        .p(px(5.))
        .gap(px(5.))
        .bg(hex(shade.side))
        .child(bar(shade.text, 0.5))
        .child(
            div()
                .mx(px(-2.))
                .p(px(2.))
                .bg(hex(shade.pick))
                .child(bar(shade.text, 0.9)),
        )
        .child(bar(shade.mute, 0.8))
        .child(bar(shade.mute, 0.6))
        .child(bar(shade.mute, 0.75));
    let code = v_flex()
        .p(px(5.))
        .gap(px(4.))
        .bg(hex(shade.code))
        .child(
            line()
                .child(bar(shade.key, 0.16))
                .child(bar(shade.func, 0.3))
                .child(bar(shade.kind, 0.2)),
        )
        .child(
            line()
                .pl(px(6.))
                .child(bar(shade.text, 0.2))
                .child(bar(shade.str, 0.36))
                .child(bar(shade.num, 0.12)),
        );
    let message = h_flex()
        .p(px(4.))
        .justify_between()
        .bg(hex(shade.frame))
        .child(bar(shade.mute, 0.3))
        .child(div().size(px(8.)).bg(hex(shade.accent)));
    let main = v_flex()
        .relative()
        .flex_1()
        .h_full()
        .justify_end()
        .p(px(7.))
        .gap(px(5.))
        .when_some(wall, |s, wall| {
            s.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(if skin.dark { 0.75 } else { 0.35 })
                    .child(art(&format!("theme {high}"), wall)),
            )
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(page.opacity(0.), 0.1),
                linear_color_stop(page, 0.7),
            )))
        })
        .child(line().child(bar(shade.text, 0.7)))
        .child(code)
        .child(message);
    h_flex()
        .w_full()
        .h(px(high))
        .overflow_hidden()
        .border_2()
        .border_color(on)
        .bg(page)
        .child(side)
        .child(main)
}

fn rows(shown: &[Choice]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for (i, choice) in shown.iter().enumerate() {
        let card = matches!(choice.act, Act::Wear(..));
        match out.last_mut() {
            Some(row) if card && row.len() < ACROSS && shown[row[0]].group == choice.group => {
                row.push(i)
            }
            _ => out.push(vec![i]),
        }
    }
    out
}

impl Gray {
    pub fn theme_choices(&self, cx: &App) -> Vec<Choice> {
        let dark = crate::look::theme::worn_dark(cx);
        let card = |s: &Skin| Choice {
            icon: GIcon::Theme,
            title: s.name.clone(),
            detail: if s.dark { "dark" } else { "light" }.into(),
            group: if s.dark { "Dark" } else { "Light" },
            act: Act::Wear(s.id.clone(), s.dark),
        };
        let action = |icon, title: &str, what| Choice {
            icon,
            title: title.into(),
            detail: String::new(),
            group: "More",
            act: Act::Theme(what),
        };
        let edit = match self.skin(dark).is_some_and(|s| s.own) {
            true => "Edit this theme",
            false => "Edit a copy of this theme",
        };
        let first = self.skins.iter().filter(|s| s.dark == dark);
        let rest = self.skins.iter().filter(|s| s.dark != dark);
        let cards: Vec<Choice> = first.chain(rest).map(card).collect();
        if !plugins::owned(Owner::Themes) {
            return cards;
        }
        cards
            .into_iter()
            .chain([
                action(GIcon::Plus, "New theme", Do::New),
                action(GIcon::Compose, edit, Do::Edit),
                action(GIcon::File, "Import a theme", Do::Import),
                action(GIcon::Search, "Find themes online", Do::Find),
            ])
            .collect()
    }

    fn in_use(&self, act: &Act) -> bool {
        let Act::Wear(id, dark) = act else {
            return false;
        };
        self.skin(*dark).is_some_and(|s| s.id == *id)
    }

    pub fn start_gallery(&mut self) {
        let Some(picker) = self
            .picking
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Themes)
        else {
            return;
        };
        let at = picker.shown.iter().position(|c| self.in_use(&c.act));
        if let Some(picker) = &mut self.picking.picker {
            picker.at = at.unwrap_or_default();
        }
        self.show_picked();
    }

    pub fn tried(&self) -> Option<Skin> {
        let picker = self
            .picking
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Themes)?;
        let Act::Wear(id, dark) = &picker.shown.get(picker.at)?.act else {
            return None;
        };
        find(&self.skins, id, *dark).cloned()
    }

    pub fn settle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.tried().map(|s| (s.id, s.dark));
        if self.trying != wanted {
            self.trying = wanted;
            cx.on_next_frame(window, |this, window, cx| {
                this.paint(window, cx);
                this.snapshot(cx);
            });
        }
    }

    pub fn step_gallery(&mut self, across: isize, down: isize, cx: &mut Context<Self>) -> bool {
        let Some(picker) = self
            .picking
            .picker
            .as_mut()
            .filter(|p| p.kind == Kinds::Themes)
        else {
            return false;
        };
        let rows = rows(&picker.shown);
        let Some(row) = rows.iter().position(|r| r.contains(&picker.at)) else {
            return true;
        };
        if down != 0 {
            let next = &rows[(row as isize + down).rem_euclid(rows.len() as isize) as usize];
            let column = picker.at - rows[row][0];
            picker.at = next[column.min(next.len() - 1)];
        } else {
            let count = picker.shown.len() as isize;
            picker.at = (picker.at as isize + across).rem_euclid(count) as usize;
        }
        self.show_picked();
        cx.notify();
        true
    }

    fn show_picked(&self) {
        let Some(picker) = self.picking.picker.as_ref() else {
            return;
        };
        let row = rows(&picker.shown)
            .iter()
            .position(|r| r.contains(&picker.at));
        picker.scroll.scroll_to_item(row.unwrap_or_default());
    }

    fn point(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(picker) = self.picking.picker.as_mut().filter(|p| p.at != at) {
            picker.at = at;
            cx.notify();
        }
    }

    fn card(
        &self,
        at: usize,
        choice: &Choice,
        on: bool,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let act = choice.act.clone();
        let base = div()
            .id(("theme", at))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus(|s| s.border_color(cx.theme().ring))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.point(at, cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)));
        let skin = match &choice.act {
            Act::Wear(id, dark) => find(&self.skins, id, *dark),
            _ => None,
        };
        let Some(skin) = skin else {
            return base
                .w_full()
                .h(ink.row(34.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(ink.round)
                .when(on, |s| s.bg(ink.pick))
                .child(Icon::new(choice.icon).size(px(16.)).text_color(ink.mute))
                .child(choice.title.clone())
                .into_any_element();
        };
        let edge = if on { ink.text } else { hex(skin.shade.line) };
        base.flex_1()
            .min_w_0()
            .child(miniature(skin, self.wall_of(skin), 104., edge))
            .child(
                h_flex()
                    .h(ink.row(26.))
                    .px(px(2.))
                    .gap(px(6.))
                    .text_size(ink.size(12.))
                    .text_color(if on { ink.text } else { ink.mute })
                    .child(div().min_w_0().truncate().child(skin.name.clone()))
                    .when(self.in_use(&choice.act), |s| {
                        s.child(Icon::new(GIcon::Check).size(px(12.)).text_color(ink.text))
                    }),
            )
            .into_any_element()
    }

    pub fn gallery(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let picker = self.picking.picker.as_ref()?;
        let mut list = v_flex()
            .id("gallery")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .px(px(12.))
            .pb(px(12.));
        let mut group = "";
        let rows = rows(&picker.shown);
        let near = rows.iter().position(|r| r.contains(&picker.at));
        let view = picker.scroll.bounds();
        let moved = picker.scroll.offset().y;
        for (i, row) in rows.into_iter().enumerate() {
            let first = &picker.shown[row[0]];
            let heading = (first.group != group).then_some(first.group);
            group = first.group;
            let place = picker.scroll.bounds_for_item(i);
            let away = place.filter(|b| {
                b.bottom() + moved < view.top() - view.size.height
                    || b.top() + moved > view.bottom() + view.size.height
            });
            if let Some(place) = away.filter(|_| near.is_none_or(|n| n.abs_diff(i) > AROUND)) {
                list = list.child(div().flex_none().h(place.size.height));
                continue;
            }
            let single = row.len() < ACROSS && matches!(first.act, Act::Wear(..));
            let cards: Vec<AnyElement> = row
                .iter()
                .map(|i| self.card(*i, &picker.shown[*i], *i == picker.at, &ink, cx))
                .collect();
            list = list.child(
                v_flex()
                    .flex_none()
                    .when_some(heading, |s, heading| {
                        s.child(
                            div()
                                .px(px(2.))
                                .pt(ink.gap(12.))
                                .pb(ink.gap(6.))
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(heading),
                        )
                    })
                    .child(
                        h_flex()
                            .items_start()
                            .gap(px(10.))
                            .children(cards)
                            .when(single, |s| s.child(div().flex_1())),
                    ),
            );
        }
        if picker.shown.is_empty() {
            list = list.child(
                div()
                    .px(px(2.))
                    .py(px(14.))
                    .text_color(ink.mute)
                    .child("Nothing matches"),
            );
        }
        let panel = v_flex()
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .w(px(WIDE))
            .max_w_full()
            .occlude()
            .bg(ink.side)
            .border_l_1()
            .border_color(ink.line)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex().flex_none().h(ink.row(48.)).px(px(4.)).child(
                    Input::new(&self.search)
                        .appearance(false)
                        .text_size(ink.size(14.)),
                ),
            )
            .child(list);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                )
                .child(motion::risen("gallery-in", panel, ink.moves))
                .into_any_element(),
        )
    }
}

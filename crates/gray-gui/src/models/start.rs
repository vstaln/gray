use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Gray, Kinds, complain, home};
use crate::art::brands;
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::extend::plugins;
use crate::look::theme::{Ink, ink, px};
use crate::models::accounts::rows;
use crate::models::connect::OFFERS;
use crate::system::engine::query;
use crate::view::spinner;

const PLANS: [(&str, &str); 6] = [
    ("claude", "Claude"),
    ("codex", "ChatGPT"),
    ("cursor", "Cursor"),
    ("antigravity", "Antigravity"),
    ("devin", "Devin"),
    ("grok", "Grok"),
];

fn from(id: &str, name: &str) -> bool {
    id.split_once(':')
        .is_some_and(|(plugin, _)| plugins::covers(plugin, name))
}

impl Gray {
    pub fn meet(&mut self, unconfigured: bool) {
        let fresh = !self.sign_in.starting
            && self.machines.catalog_of.is_none()
            && self.catalog.is_object()
            && (unconfigured || self.sign_in.unconfigured)
            && self.sessions.is_empty()
            && !self.prefs.flag(&["started"], false)
            && !rows(&self.catalog["providers"]).any(|p| p["connected"] == true);
        if fresh {
            self.sign_in.starting = true;
            self.sign_in.start_more = false;
            self.home = false;
            self.settings = None;
        }
    }

    pub fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.conv().blank() {
            self.act(Act::New, window, cx);
        }
        self.sign_in.starting = true;
        self.sign_in.start_more = false;
        self.home = false;
        self.settings = None;
        self.sync(cx);
    }

    pub fn started(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = std::mem::take(&mut self.sign_in.first_send);
        self.sign_in.starting = false;
        self.sign_in.start_more = false;
        self.save(&["started"], Some(json!(true)), window, cx);
        if first {
            self.refocus(window, cx);
            return cx.notify();
        }
        let linked = rows(&self.catalog["providers"]).any(|p| p["connected"] == true);
        if linked && (self.sign_in.unconfigured || self.catalog["active"].is_null()) {
            return self.open_picker(Kinds::Models, window, cx);
        }
        self.refocus(window, cx);
        cx.notify();
    }

    pub fn need_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picking.picker = None;
        self.sign_in.joining = None;
        self.home = false;
        self.settings = None;
        self.sign_in.starting = true;
        self.sign_in.start_more = false;
        self.sign_in.first_send = true;
        self.refocus(window, cx);
        self.sync(cx);
    }

    fn linked(&self, name: &str) -> bool {
        rows(&self.catalog["providers"])
            .any(|p| p["connected"] == true && from(&text_of(p, "id"), name))
    }

    fn plan_tool(name: &str) -> &'static str {
        match name {
            "claude" => "claude",
            "codex" => "codex",
            "cursor" => "cursor-agent",
            "antigravity" => "agy",
            "devin" => "devin",
            _ => "grok",
        }
    }

    fn signed_in(&self, name: &str) -> bool {
        if self.linked(name) {
            return true;
        }
        self.accounts.signed_in(name)
    }

    fn recommend(&self) -> (&'static str, &'static str, bool, bool) {
        let found: Vec<(&'static str, &'static str)> = PLANS
            .iter()
            .copied()
            .filter(|(name, _)| crate::models::signin::has_tool(Self::plan_tool(name)))
            .collect();
        let pick = found
            .iter()
            .find(|(name, _)| self.signed_in(name))
            .or_else(|| found.iter().find(|(name, _)| *name == "codex"))
            .or_else(|| found.first())
            .copied();
        match pick {
            Some((name, title)) => (name, title, true, self.signed_in(name)),
            None => ("codex", "ChatGPT", false, false),
        }
    }

    fn start_main(&self, ink: &Ink, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, title, detected, signed) = self.recommend();
        let hover = ink.hover;
        let done = self.linked(name);
        let busy = self.plugin_page.busy.contains(name);
        let caption = match (signed, detected) {
            (true, _) => Some("Already signed in on this computer"),
            (false, true) => Some("Already on this computer"),
            (false, false) => Some("Recommended"),
        };
        let end = self.start_end(busy, done.then_some("Connected"), ink, "Connect");
        self.start_tile("start-main".to_string(), ink, cx)
            .min_h(ink.row(64.))
            .gap(px(14.))
            .child(brands::logo(brands::provider(name, title), 26., ink))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(ink.size(15.))
                            .child(title),
                    )
                    .when_some(caption, |s, caption| {
                        s.child(
                            div()
                                .truncate()
                                .text_size(ink.size(12.5))
                                .text_color(ink.mute)
                                .child(caption),
                        )
                    }),
            )
            .child(end)
            .when(!done && !busy, |s| {
                s.cursor_pointer().hover(move |s| s.bg(hover)).on_click(
                    cx.listener(move |this, _, window, cx| this.link(name, title, window, cx)),
                )
            })
    }

    fn start_other(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let open = self.sign_in.start_more;
        let arrow = match open {
            true => GIcon::ChevronUp,
            false => GIcon::ChevronDown,
        };
        v_flex()
            .gap(ink.gap(8.))
            .child(
                Button::new("start-other")
                    .ghost()
                    .small()
                    .icon(arrow)
                    .label("Other options")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sign_in.start_more = !this.sign_in.start_more;
                        cx.notify();
                    })),
            )
            .when(open, |s| s.child(self.start_plans(ink, cx)))
    }

    fn entrance(&self, name: &str) -> Option<String> {
        let ids: Vec<String> = self
            .offers()
            .map(|o| text_of(o, "id"))
            .filter(|id| from(id, name))
            .collect();
        let plan = ids.iter().find(|id| id.ends_with(":chatgpt"));
        plan.or(ids.first()).cloned()
    }

    fn link(
        &mut self,
        name: &'static str,
        title: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.entrance(name) {
            return self.connect(id, window, cx);
        }
        if !self.plugin_page.busy.insert(name.into()) {
            return;
        }
        cx.notify();
        let there = self
            .plugin_page
            .plugins
            .iter()
            .any(|p| plugins::covers(&p.name, name));
        let task = cx.background_executor().spawn(async move {
            if !there {
                plugins::change("install", name)?;
            }
            let (_, mut answers) = query(&home(), &[json!({"type": "list_models", "live": true})])?;
            let catalog = answers.last_mut().map(|a| a["catalog"].take());
            Ok::<Value, String>(catalog.unwrap_or_default())
        });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.plugin_page.busy.remove(name);
                cx.notify();
                match said {
                    Ok(catalog) if catalog.is_object() => {
                        this.catalog = catalog;
                        this.names.take();
                    }
                    Ok(_) => {}
                    Err(e) => return complain(e, window, cx),
                }
                this.renew(window, cx);
                this.renew_look(window, cx);
                if !this.sign_in.starting || this.linked(name) {
                    return;
                }
                match this.entrance(name) {
                    Some(id) => this.connect(id, window, cx),
                    None => complain(
                        format!("{title} is installed but did not offer a sign-in."),
                        window,
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    fn start_tile(&self, id: String, ink: &Ink, cx: &App) -> Stateful<Div> {
        let ring = cx.theme().ring;
        h_flex()
            .id(SharedString::from(id))
            .w_full()
            .min_h(ink.row(52.))
            .px(px(14.))
            .py(ink.gap(8.))
            .gap(px(12.))
            .rounded(ink.round)
            .border_1()
            .border_color(ink.line)
            .bg(ink.frame)
            .tab_index(0)
            .focus_visible(|s| s.border_color(ring))
    }

    fn start_end(&self, busy: bool, done: Option<&str>, ink: &Ink, todo: &str) -> AnyElement {
        if busy {
            return spinner(ink.mute).into_any_element();
        }
        h_flex()
            .flex_none()
            .gap(px(6.))
            .text_size(ink.size(12.5))
            .text_color(ink.mute)
            .when(done.is_some(), |s| {
                s.child(Icon::new(GIcon::Check).size(px(14.)).text_color(ink.add))
            })
            .child(done.unwrap_or(todo).to_string())
            .into_any_element()
    }

    fn start_plans(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let hover = ink.hover;
        let tiles = PLANS.map(|(name, title)| {
            let done = self.linked(name);
            let busy = self.plugin_page.busy.contains(name);
            let end = self.start_end(busy, done.then_some("Connected"), ink, "Connect");
            let tile = self
                .start_tile(format!("plan-{name}"), ink, cx)
                .child(brands::logo(brands::provider(name, title), 22., ink))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(end)
                .when(!done && !busy, |s| {
                    s.cursor_pointer().hover(move |s| s.bg(hover)).on_click(
                        cx.listener(move |this, _, window, cx| this.link(name, title, window, cx)),
                    )
                });
            div().w(relative(0.5)).p(px(5.)).child(tile)
        });
        let other = h_flex()
            .pt(ink.gap(8.))
            .gap(px(4.))
            .ml(px(-8.))
            .flex_wrap()
            .child(
                Button::new("start-plugins")
                    .ghost()
                    .small()
                    .label("Plugins")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(crate::app::Act::Tab(crate::app::Tab::Plugins), window, cx)
                    })),
            )
            .child(
                Button::new("start-key")
                    .ghost()
                    .small()
                    .label("Use an API key")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.picking.picker = None;
                        this.open_picker(Kinds::Models, window, cx);
                        this.show_lane(OFFERS.into(), window, cx);
                    })),
            )
            .child(
                Button::new("start-server")
                    .ghost()
                    .small()
                    .label("Use my own server")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.connect(String::new(), window, cx)),
                    ),
            );
        v_flex()
            .child(div().flex().flex_wrap().mx(px(-5.)).children(tiles))
            .child(other)
    }

    pub fn start_page(&self, _side: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let linked = rows(&self.catalog["providers"]).any(|p| p["connected"] == true);
        let foot = h_flex()
            .pt(ink.gap(16.))
            .gap(px(8.))
            .child(
                Button::new("start-skip")
                    .ghost()
                    .ml(px(-12.))
                    .label("Skip")
                    .on_click(cx.listener(|this, _, window, cx| this.started(window, cx))),
            )
            .child(div().flex_1())
            .when(linked, |s| {
                s.child(
                    Button::new("start-next")
                        .primary()
                        .label("Start")
                        .on_click(cx.listener(|this, _, window, cx| this.started(window, cx))),
                )
            });
        let panel = v_flex()
            .w_full()
            .max_w(px(640.))
            .p(px(24.))
            .rounded(ink.round)
            .border_1()
            .border_color(ink.line)
            .bg(ink.page)
            .child(
                div()
                    .text_size(ink.size(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Connect a model"),
            )
            .child(
                div().pt(ink.gap(4.)).child(
                    "Gray is an agent that works on your computer: it reads your files, runs commands and makes changes for you.",
                ),
            )
            .child(
                div()
                    .pt(ink.gap(4.))
                    .pb(ink.gap(16.))
                    .text_color(ink.mute)
                    .child(match self.sign_in.first_send {
                        true => "Connect a subscription or an API key to send this.",
                        false => "Sign in with a subscription, add an API key, or point Gray at your own server.",
                    }),
            )
            .child(self.start_main(&ink, cx))
            .child(self.start_other(&ink, cx))
            .child(foot);
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("start")
                    .relative()
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .min_h_full()
                            .items_center()
                            .justify_center()
                            .p(px(20.))
                            .child(panel),
                    ),
            )
            .into_any_element()
    }
}

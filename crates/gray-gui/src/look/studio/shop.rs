use std::time::Duration;

use super::*;
use crate::look::openvsx::{self, Found, SORTS};

const PAUSE: Duration = Duration::from_millis(350);

pub struct Shop {
    query: Entity<InputState>,
    asked: String,
    sort: usize,
    found: Vec<Found>,
    ready: bool,
    busy: Option<String>,
    work: Option<Task<()>>,
    chosen: Option<Found>,
    themes: Vec<Recipe>,
    title: String,
}

fn count(downloads: u64) -> String {
    match downloads {
        0..1_000 => downloads.to_string(),
        1_000..1_000_000 => format!("{}k", downloads / 1_000),
        _ => format!("{:.1}m", downloads as f64 / 1_000_000.),
    }
}

impl Shop {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> (Self, Subscription) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search Open VSX"));
        let heard = cx.subscribe_in(&query, window, |this, _, ev: &InputEvent, window, cx| {
            let typed = this.shop.query.read(cx).value().trim().to_string();
            match ev {
                InputEvent::Change if typed != this.shop.asked => {
                    this.shop.asked = typed;
                    this.look_up(PAUSE, window, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.shop.asked = typed;
                    this.look_up(Duration::ZERO, window, cx);
                }
                _ => {}
            }
        });
        let shop = Self {
            query,
            asked: String::new(),
            sort: 0,
            found: Vec::new(),
            ready: false,
            busy: None,
            work: None,
            chosen: None,
            themes: Vec::new(),
            title: String::new(),
        };
        (shop, heard)
    }

    pub fn state(&self) -> Value {
        json!({
            "asked": self.asked,
            "sort": SORTS[self.sort].0,
            "found": self.found.iter().map(|f| json!([f.title, f.downloads])).collect::<Vec<_>>(),
            "busy": self.busy,
            "themes": self.themes.iter().map(|t| json!([t.name, t.dark])).collect::<Vec<_>>(),
        })
    }

    pub fn can_go_back(&self) -> bool {
        self.ready || self.themes.len() > 1
    }
}

impl Studio {
    pub fn enter_shop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Find;
        let query = self.shop.query.clone();
        query.update(cx, |query, cx| query.focus(window, cx));
        self.look_up(Duration::ZERO, window, cx);
    }

    fn look_up(&mut self, pause: Duration, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.shop.busy = Some("Searching".into());
        let (query, sort) = (self.shop.asked.clone(), SORTS[self.shop.sort].0);
        self.shop.work = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let found = cx
                .background_executor()
                .spawn(async move { openvsx::search(&query, sort) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.shop.busy = None;
                this.shop.found.clear();
                match found {
                    Ok(found) => {
                        this.shop.ready = true;
                        this.shop.found = found;
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.emit(Said::Paint);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fetch(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.shop.busy = Some(format!("Getting {}", found.title));
        self.shop.chosen = Some(found.clone());
        self.shop.work = Some(cx.spawn_in(window, async move |this, cx| {
            let title = found.title.clone();
            let themes = cx
                .background_executor()
                .spawn(async move { openvsx::download(&found) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.shop.busy = None;
                match themes {
                    Ok(themes) => this.receive(title, themes, window, cx),
                    Err(e) => this.fail(e, cx),
                }
                cx.emit(Said::Paint);
            });
        }));
        cx.notify();
    }

    pub fn receive(
        &mut self,
        title: String,
        mut themes: Vec<Recipe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        self.shop.title = title;
        let pair = themes.len() == 2 && themes[0].dark != themes[1].dark;
        if themes.len() == 1 || pair {
            if pair && themes[0].dark != cx.theme().mode.is_dark() {
                themes.swap(0, 1);
            }
            self.shop.themes.clear();
            return self.take(themes, window, cx);
        }
        themes.sort_by_key(|t| t.dark != cx.theme().mode.is_dark());
        self.shop.themes = themes;
        self.page = Page::Choose;
        self.focus.focus(window, cx);
        cx.emit(Said::Paint);
        cx.notify();
    }

    fn try_on(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = self.shop.themes.get(at).cloned() else {
            return;
        };
        let name = vscode::bare(&first.name);
        let mate = self
            .shop
            .themes
            .iter()
            .find(|t| t.dark != first.dark && !name.is_empty() && vscode::bare(&t.name) == name)
            .cloned();
        self.take([first].into_iter().chain(mate).collect(), window, cx);
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask = None;
        self.problem = None;
        self.shop.busy = None;
        self.shop.work = None;
        if self.page == Page::Edit && self.shop.themes.len() > 1 {
            self.page = Page::Choose;
        } else {
            self.page = if self.shop.ready {
                Page::Find
            } else {
                Page::Import
            };
            self.shop.themes.clear();
        }
        self.unsaved = false;
        self.focus.focus(window, cx);
        cx.emit(Said::Paint);
        cx.notify();
    }

    fn line(
        &self,
        id: impl Into<ElementId>,
        ink: &Ink,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let (ring, hover) = (cx.theme().ring, ink.hover);
        v_flex()
            .id(id)
            .w_full()
            .px(px(10.))
            .py(ink.gap(7.))
            .tab_index(0)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(|s| s.border_color(ring))
            .rounded(ink.round)
            .cursor_pointer()
            .hover(|s| s.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    pub fn finding(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let ring = cx.theme().ring;
        let mut sorts = h_flex()
            .gap(px(2.))
            .p(px(3.))
            .bg(ink.code)
            .rounded(ink.round);
        for (at, (_, title)) in SORTS.into_iter().enumerate() {
            let on = at == self.shop.sort;
            sorts = sorts.child(
                h_flex()
                    .id(title)
                    .flex_1()
                    .justify_center()
                    .h(ink.row(26.))
                    .rounded(ink.round)
                    .tab_index(0)
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(ring))
                    .text_size(ink.size(12.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.mute })
                    .when(on, |s| s.bg(ink.pick))
                    .when(!on, |s| s.hover(|s| s.text_color(ink.text)))
                    .child(title)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.shop.sort = at;
                        this.look_up(Duration::ZERO, window, cx);
                    })),
            );
        }
        let rows: Vec<_> = self
            .shop
            .found
            .iter()
            .enumerate()
            .map(|(at, found)| {
                let get = found.clone();
                self.line(("found", at), ink, cx, move |this, window, cx| {
                    this.fetch(get.clone(), window, cx)
                })
                .when(self.shop.busy.is_some(), |s| s.opacity(0.6))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(found.title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(count(found.downloads)),
                        ),
                )
                .child(
                    div()
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .truncate()
                        .child(if found.about.is_empty() {
                            format!("By {}", found.space)
                        } else {
                            found.about.clone()
                        }),
                )
            })
            .collect();
        let empty = self.shop.ready && rows.is_empty() && self.shop.busy.is_none();
        v_flex()
            .gap(ink.gap(8.))
            .child(
                div()
                    .bg(ink.frame)
                    .rounded(ink.round)
                    .child(Input::new(&self.shop.query).appearance(false)),
            )
            .child(sorts)
            .when(empty && self.problem.is_none(), |s| {
                s.child(
                    div()
                        .py(ink.gap(14.))
                        .text_color(ink.mute)
                        .child("Nothing matches"),
                )
            })
            .child(v_flex().mx(px(-10.)).children(rows))
    }

    pub fn choosing(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let rows: Vec<_> = self
            .shop
            .themes
            .iter()
            .enumerate()
            .map(|(at, theme)| {
                let shade = theme.shade();
                let patch = h_flex()
                    .flex_none()
                    .p(px(4.))
                    .gap(px(3.))
                    .bg(hex(shade.page))
                    .children(
                        [shade.accent, shade.key, shade.str, shade.func]
                            .map(|c| div().size(px(8.)).bg(hex(c))),
                    );
                self.line(("theme", at), ink, cx, move |this, window, cx| {
                    this.try_on(at, window, cx)
                })
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(theme.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(ink.size(12.))
                                .text_color(ink.mute)
                                .child(if theme.dark { "Dark" } else { "Light" }),
                        )
                        .child(patch),
                )
            })
            .collect();
        v_flex()
            .gap(ink.gap(8.))
            .child(
                div()
                    .text_color(ink.mute)
                    .child("Choose one to see it in the window. Nothing is saved yet."),
            )
            .children(self.shop.themes.first().and_then(|t| origin(t, ink)))
            .child(v_flex().mx(px(-10.)).children(rows))
    }

    pub fn again(&self, cx: &mut Context<Self>) -> Button {
        Button::new("again")
            .label("Try again")
            .on_click(cx.listener(|this, _, window, cx| this.look_up(Duration::ZERO, window, cx)))
    }

    pub fn shop_title(&self) -> String {
        self.shop.title.clone()
    }

    pub fn waiting(&self) -> Option<String> {
        self.shop.busy.clone()
    }
}

pub fn origin(recipe: &Recipe, ink: &Ink) -> Option<Div> {
    let get = |key: &str| recipe.about.get(key).and_then(Value::as_str);
    let from = match (get("title"), get("from")?) {
        (Some(title), from) => format!("{title}, from {from}."),
        (None, from) => format!("From a {from}."),
    };
    let license = match (get("license"), get("title")) {
        (Some(license), _) => format!(" License: {license}."),
        (None, Some(_)) => " No license is given.".into(),
        _ => String::new(),
    };
    Some(
        div()
            .pb(ink.gap(6.))
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .child(format!("{from}{license}")),
    )
}

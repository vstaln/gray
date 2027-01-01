use super::*;

struct Popped {
    gray: Entity<Gray>,
    pub(super) id: String,
    _seen: Subscription,
}

impl Render for Popped {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.gray
            .update(cx, |gray, cx| gray.page_popped(&self.id, cx))
    }
}

impl Gray {
    pub fn watch_pages(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let alive = this.update_in(cx, |this, window, cx| {
                    this.run_pending(window, cx);
                    this.keep_popped(cx);
                    this.ask_pages(window, cx);
                    this.keep_live(window, cx);
                    this.ask_strips(cx);
                });
                if alive.is_err() {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
        })
        .detach();
    }

    fn keep_popped(&mut self, cx: &mut Context<Self>) {
        let live = cx.windows();
        for window in self.pages.popped.values_mut() {
            window.take_if(|w| !live.contains(w));
        }
        let wanted = self.parts("window");
        for page in every().into_iter().filter(|p| p.place == "window") {
            if !wanted.contains(&page) {
                self.pages.asked.remove(&page.id);
            }
        }
        let gone = |id: &&String| wanted.iter().all(|p| p.id != **id);
        let gone: Vec<String> = self.pages.popped.keys().filter(gone).cloned().collect();
        for id in gone {
            self.pop_page(&id, "", false, cx);
        }
    }

    pub(super) fn pop_page(&mut self, id: &str, title: &str, show: bool, cx: &mut Context<Self>) {
        if !show {
            if let Some(Some(window)) = self.pages.popped.remove(id) {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                });
            }
            return;
        }
        if self.pages.popped.contains_key(id) {
            return;
        }
        self.pages.popped.insert(id.to_string(), None);
        let (gray, id, title) = (cx.entity(), id.to_string(), title.to_string());
        cx.defer(move |cx| {
            let small = size(px(380.), px(440.));
            let bounds = cx.primary_display().map_or_else(
                || Bounds::centered(None, small, cx),
                |screen| {
                    let gap = point(px(24.), px(64.));
                    let corner = screen.bounds().bottom_right();
                    Bounds::new(corner - point(small.width, small.height) - gap, small)
                },
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(260.), px(160.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                focus: false,
                app_id: Some("gray-gui".into()),
                ..Default::default()
            };
            let made = gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|cx| Popped {
                    gray: gray.clone(),
                    id: id.clone(),
                    _seen: cx.observe(&gray, |_, _, cx| cx.notify()),
                })
            });
            if let Ok((window, _)) = made {
                gray.update(cx, |gray, _| gray.pages.popped.insert(id, Some(window)));
            }
        });
    }

    fn page_popped(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let page = self.parts("window").into_iter().find(|p| p.id == id);
        let said = self.pages.said.get(id).and_then(|s| s.as_ref().ok());
        let about = said.and_then(|s| s["about"].as_str().map(|a| (a, tone(&s["tone"], &ink))));
        let about = about.map(|(text, color)| div().text_color(color).child(text.to_string()));
        div()
            .id("popped")
            .size_full()
            .overflow_y_scroll()
            .bg(ink.page)
            .text_color(ink.text)
            .font_family(cx.theme().font_family.clone())
            .text_size(ink.size(14.))
            .p(ink.gap(16.))
            .children(about)
            .children(said.and_then(|s| meter(format!("{id}-meter"), &s["meter"])))
            .children(page.map(|page| self.page_inside(&page, &ink, cx)))
            .into_any_element()
    }
}

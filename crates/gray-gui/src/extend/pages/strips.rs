use super::*;

impl Gray {
    fn strips_due(&mut self) -> Vec<(Page, String)> {
        let mut due = Vec::new();
        let pages: Vec<Page> = every().into_iter().filter(|p| !p.chat.is_empty()).collect();
        for side in 0..self.talks.len() {
            let Some(session) = self.conv_at(side).session.clone() else {
                continue;
            };
            for page in &pages {
                if page.general && self.main.as_ref() != Some(&session) {
                    continue;
                }
                let key = (page.id.clone(), session.clone());
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    self.pages.strips.entry(key.clone())
                {
                    slot.insert(Value::Null);
                } else if !self.pages.stale.remove(&key) {
                    continue;
                }
                due.push((page.clone(), session.clone()));
            }
        }
        due
    }

    fn strips_of(&self, side: usize) -> impl Iterator<Item = (&str, &str, &Value)> {
        let session = self.conv_at(side).session.as_deref();
        self.pages
            .strips
            .iter()
            .filter(move |((_, of), said)| Some(of.as_str()) == session && said.is_object())
            .map(|((page, of), said)| (page.as_str(), of.as_str(), said))
    }

    pub fn stripped(&self, side: usize, status: &str) -> bool {
        self.strips_of(side)
            .any(|(page, ..)| every().iter().any(|p| p.id == page && p.key == status))
    }

    pub fn page_strips(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        self.strips_of(side)
            .map(|(page, session, strip)| self.page_strip(side, page, session, strip, ink, cx))
            .collect()
    }

    fn page_strip(
        &self,
        side: usize,
        page: &str,
        session: &str,
        strip: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = |key: &str| strip[key].as_str().unwrap_or_default().to_string();
        let place = format!("strip-{side}-{page}-{session}");
        let fold = format!("strip-{page}-{session}");
        let open = self.pages.unfolded.contains(&fold);
        let act = Act::PageFold(fold);
        let icon = strip["icon"]
            .as_str()
            .and_then(GIcon::named)
            .unwrap_or(GIcon::Plug);
        let ring = cx.theme().ring;
        let mut bar = h_flex()
            .min_h(ink.row(36.))
            .pl(px(14.))
            .pr(px(8.))
            .gap(px(8.))
            .text_size(ink.size(14.))
            .child(
                h_flex()
                    .id(SharedString::from(format!("{place}-fold")))
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|s| s.border_color(ring))
                    .child(Icon::new(icon).size(px(14.)).text_color(ink.mute))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(240.))
                            .truncate()
                            .child(text("title")),
                    )
                    .child(div().flex_none().text_color(ink.mute).child(text("count")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ink.mute)
                            .child(text("step")),
                    )
                    .child(
                        Icon::new(if open {
                            GIcon::ChevronDown
                        } else {
                            GIcon::ChevronRight
                        })
                        .size(px(13.))
                        .text_color(ink.mute),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            );
        let actions = strip["actions"].as_array().map_or(&[][..], Vec::as_slice);
        for action in actions.iter().filter(|a| a["page"].is_null()) {
            bar = bar.children(self.page_button(page, &place, action, cx));
        }
        let mut out = v_flex()
            .flex_none()
            .border_b_1()
            .border_color(ink.line)
            .child(bar);
        if open {
            let mut list = v_flex()
                .id(SharedString::from(format!("{place}-rows")))
                .max_h(px(240.))
                .overflow_y_scroll()
                .px(px(14.));
            list = list.children(meter(format!("{place}-meter"), &strip["meter"]));
            let rows = strip["rows"].as_array().into_iter().flatten();
            for (r, row) in rows.enumerate() {
                list = list.child(self.page_row(page, format!("{place}-{r}"), row, ink, cx));
            }
            let mut foot = h_flex().py(px(4.)).ml(px(-8.));
            for action in actions.iter().filter(|a| !a["page"].is_null()) {
                foot = foot.children(self.page_button(page, &place, action, cx));
            }
            out = out.child(list.child(foot));
        }
        out
    }

    pub fn page_badge(&self, id: &str) -> Option<(String, bool)> {
        let said = self.pages.said.get(id)?.as_ref().ok()?;
        let count = said["badge"].as_u64().filter(|n| *n > 0)?;
        let words = said["badge_text"].as_str().filter(|t| !t.is_empty());
        Some(words.map_or((count.to_string(), false), |words| (words.into(), true)))
    }

    pub(super) fn ask_strips(&mut self, cx: &mut Context<Self>) {
        if self.pages.stripping {
            return;
        }
        let strips = self.strips_due();
        if strips.is_empty() {
            return;
        }
        self.pages.stripping = true;
        cx.spawn(async move |this, cx| {
            for (page, session) in strips {
                let (name, argv) = (page.plugin.clone(), page.chat.clone());
                let of = session.clone();
                let said = cx
                    .background_spawn(async move {
                        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
                        let said = plugins::ask(&name, &home(), Some(&of), &words).ok()?;
                        let said: Value = serde_json::from_str(&said).ok()?;
                        (said["version"] == 1).then(|| said["strip"].clone())
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let said = said.unwrap_or(Value::Null);
                    let key = (page.id, session);
                    if this.pages.strips.get(&key) != Some(&said) {
                        this.pages.strips.insert(key, said);
                        cx.notify();
                    }
                });
            }
            let _ = this.update(cx, |this, _| this.pages.stripping = false);
        })
        .detach();
    }
}

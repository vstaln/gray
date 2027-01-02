use super::*;
use crate::models::accounts::Level;

fn heading_sign(section: &Value, ink: &Ink) -> Option<AnyElement> {
    let name = section["logo"].as_str();
    let drawn = name.filter(|name| brands::drawn(name));
    let brand = drawn.or_else(|| brands::provider("", name?));
    let icon = section["icon"].as_str().and_then(GIcon::named);
    match icon.filter(|_| brand.is_none()) {
        Some(icon) => Some(brands::mark(icon.path(), 18., ink).into_any_element()),
        None => name.map(|_| brands::logo(brand, 18., ink)),
    }
}

impl Gray {
    pub(super) fn page_loading(&self, page: &Page, ink: &Ink) -> Div {
        h_flex()
            .py(ink.gap(10.))
            .gap(px(8.))
            .text_color(ink.mute)
            .child(spinner(ink.mute))
            .child(format!("Loading {}", page.title))
    }

    pub(super) fn page_failed(
        &self,
        page: &Page,
        why: &str,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let plugin = &page.plugin;
        let why = if plugin.is_empty() {
            why.to_string()
        } else if why.ends_with("did not answer") {
            format!("The {plugin} plugin did not answer.")
        } else if why.ends_with("needs a newer Gray") {
            "It needs a newer version of Gray.".into()
        } else {
            format!("The {plugin} plugin reported an error.")
        };
        let act = Act::PageAgain(page.id.clone());
        v_flex()
            .py(ink.gap(10.))
            .gap(ink.gap(8.))
            .items_start()
            .child(format!("{} could not be loaded.", page.title))
            .child(div().text_color(ink.mute).child(why))
            .child(
                Button::new(SharedString::from(format!("again-{}", page.id)))
                    .small()
                    .label("Try again")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    ),
            )
    }

    pub fn page_fold(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.pages.unfolded.remove(&id) {
            self.pages.unfolded.insert(id);
        }
        cx.notify();
    }

    pub(super) fn page_editor(
        &self,
        page: &str,
        at: &str,
        actions: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let edit = self.pages.edit.as_ref().filter(|e| e.page == page)?;
        let mut actions = actions.as_array()?.iter();
        let action = actions.find(|a| {
            a["edit"].is_string() && actions::texts(&a["argv"]) == edit.argv
                || a["command"].is_string() && actions::texts(&a["command"]) == edit.argv
        })?;
        let label = action["label"].as_str().unwrap_or_default().to_string();
        let save = action["save"].as_str().unwrap_or("Save").to_string();
        let start = edit.argv.join(" ");
        let busy = self.pages.busy.iter().any(|key| key.starts_with(&start));
        let empty = edit.input.read(cx).value().trim().is_empty();
        let press = |name: String, keep: bool, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("{at}-{name}")))
                .small()
                .label(name)
                .disabled(busy || keep && empty)
                .on_click(cx.listener(move |this, _, window, cx| this.page_keep(keep, window, cx)))
        };
        Some(
            v_flex()
                .w_full()
                .gap(ink.gap(8.))
                .child(
                    div().rounded(ink.round).bg(ink.frame).child(
                        Textarea::new(&edit.input)
                            .appearance(false)
                            .aria_label(label),
                    ),
                )
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(press(save, true, cx).primary())
                        .child(press("Cancel".into(), false, cx).ghost()),
                ),
        )
    }

    pub(super) fn page_button(
        &self,
        page: &str,
        at: &str,
        action: &Value,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let label = action["label"].as_str()?;
        let archive = action["archive"].is_array();
        let argv = actions::texts(&action[if archive { "archive" } else { "argv" }]);
        let key = argv.join(" ");
        let field = |argv: &[String]| {
            let key = (page.to_string(), argv.to_vec());
            self.pages.fields.contains_key(&key)
        };
        let clears = argv
            .split_last()
            .is_some_and(|(l, a)| l.is_empty() && field(a));
        if clears || action["open"] == true && field(&argv) {
            return None;
        }
        let asks = action["confirm"].as_str();
        let asking = asks.filter(|_| self.pages.sure.as_ref() == Some(&key));
        let hint = action["hint"].as_str().unwrap_or_default().to_string();
        let run = &action["run"];
        let act = if let Some(command) = action["command"].as_str() {
            Act::PageEdit(page.into(), vec![command.into()], String::new(), hint)
        } else if let Some(text) = action["edit"].as_str() {
            Act::PageEdit(page.into(), argv, text.into(), hint)
        } else if let (Some(chat), Some(line)) = (run["chat"].as_str(), run["line"].as_str()) {
            Act::PageRun(chat.into(), line.into())
        } else if archive {
            Act::PageArchive(argv, asks.is_none())
        } else if let Some(line) = action["terminal"].as_str() {
            if line.contains(char::is_control) {
                return None;
            }
            Act::PageTerminal(line.into())
        } else if let Some(folder) = action["folder"].as_str() {
            Act::Folder(folder.into())
        } else if let Some(pick) = action["pick"].as_str() {
            Act::PagePick(page.into(), argv, pick == "folder")
        } else if let Some(n) = action["message"].as_u64() {
            Act::PageJump(n as usize)
        } else if !action["page"].is_null() {
            Act::PageSub(page.into(), actions::texts(&action["page"]))
        } else {
            match (action["draft"].as_str(), action["session"].as_str()) {
                (Some(draft), _) => Act::Draft(draft.into()),
                (None, Some(session)) => Act::Open(session.into()),
                _ if argv.is_empty() => return None,
                _ => Act::PageDo(page.into(), argv, asks.is_none()),
            }
        };
        if let Act::PageEdit(_, argv, ..) = &act
            && let Some(edit) = &self.pages.edit
            && edit.page == page
            && edit.argv == *argv
        {
            return None;
        }
        let off = action["disabled"] == true || self.pages.busy.contains(&key) && !key.is_empty();
        let button = Button::new(SharedString::from(format!("{at}-{label}")))
            .small()
            .disabled(off)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.act(act.clone(), window, cx)
            }));
        let icon = action["icon"].as_str().and_then(GIcon::named);
        let button = match icon.filter(|_| asking.is_none()) {
            Some(icon) => button
                .child(Icon::new(icon).size(px(14.)))
                .tooltip(label.to_string()),
            None => button.label(asking.unwrap_or(label).to_string()),
        };
        Some(match action["primary"] == true {
            true => button.primary(),
            false => button.ghost(),
        })
    }

    pub(super) fn page_buttons(
        &self,
        page: &str,
        at: &str,
        actions: &Value,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut out = h_flex().flex_wrap().gap(px(2.));
        let mut ends = None;
        for action in actions.as_array()? {
            let Some(button) = self.page_button(page, at, action, cx) else {
                continue;
            };
            let ghost = action["primary"] != true;
            ends = Some((ends.map_or(ghost, |(first, _)| first), ghost));
            out = out.child(button);
        }
        let (first, last) = ends?;
        Some(
            out.when(first, |s| s.ml(px(-8.)))
                .when(last, |s| s.mr(px(-8.))),
        )
    }

    pub(super) fn page_row(
        &self,
        page: &str,
        at: String,
        said: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = |key: &str| said[key].as_str().unwrap_or_default().to_string();
        let (title, mut detail, body) = (text("title"), text("detail"), text("text"));
        if let (Some(amount), Some(share)) = (said["amount"].as_str(), filled(&said["meter"])) {
            let level = Level {
                id: format!("{at}-level").into(),
                title,
                share,
                amount: amount.into(),
                low: said["tone"] == "warn",
                note: Some(detail).filter(|note| !note.is_empty()),
            };
            return self.level(level, 96., ink, cx).flex_wrap().gap_y_0();
        }
        let chat = text("chat");
        if let Some(found) = self.sessions.iter().find(|s| s.id == chat) {
            detail = format!("{detail}, in \u{201c}{}\u{201d}", found.title);
        }
        let checked = said["checked"].as_bool();
        let tick = checked.map(|checked| {
            let argv = actions::texts(&said["toggle"]);
            let fixed = argv.is_empty();
            let act = Act::PageDo(page.into(), argv, true);
            let empty = div()
                .absolute()
                .top_0()
                .left_0()
                .size_4()
                .border_1()
                .rounded(px(4.))
                .border_color(ink.mute);
            let tick =
                Checkbox::new(SharedString::from(format!("{at}-tick")))
                    .checked(checked)
                    .disabled(fixed)
                    .accessibility_label(title.clone())
                    .on_change(cx.listener(move |this, _: &bool, window, cx| {
                        this.act(act.clone(), window, cx)
                    }));
            div()
                .relative()
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(tick)
                .when(!checked, |s| s.child(empty))
        });
        let brand = said["logo"].as_str().filter(|name| brands::drawn(name));
        let icon = said["icon"].as_str().and_then(GIcon::named);
        let sign = match (brand, icon) {
            (Some(name), _) => Some(brands::logo(Some(name), 26.4, ink)),
            (None, Some(icon)) => Some(brands::mark(icon.path(), 28.8, ink).into_any_element()),
            (None, None) => None,
        };
        let tile = sign.map(|sign| {
            h_flex()
                .flex_none()
                .size(px(38.4))
                .justify_center()
                .rounded(px(8.))
                .bg(ink.text.opacity(0.06))
                .child(sign)
        });
        let open = actions::texts(&said["open"]);
        let jump = said["message"].as_u64().map(|n| Act::PageJump(n as usize));
        let opens = match open.is_empty() {
            true => jump,
            false => Some(Act::PageSub(page.into(), open)),
        };
        let ring = cx.theme().ring;
        let editor = self.page_editor(page, &at, &said["actions"], ink, cx);
        let detail = if editor.is_some() {
            String::new()
        } else {
            detail
        };
        let mut controls = h_flex()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.page_buttons(page, &at, &said["actions"], cx));
        if let Some(on) = said["on"].as_bool() {
            let act = Act::PageDo(page.into(), actions::texts(&said["toggle"]), true);
            controls = controls.child(
                div().pl(px(16.)).child(
                    Switch::new(SharedString::from(format!("{at}-on")))
                        .checked(on)
                        .accessibility_label(title.clone())
                        .on_change(cx.listener(move |this, _: &bool, window, cx| {
                            this.act(act.clone(), window, cx)
                        })),
                ),
            );
        }
        let more = editor.is_some() || !body.is_empty();
        v_flex()
            .border_b(ink.edge)
            .border_color(ink.line)
            .child(
                h_flex()
                    .id(SharedString::from(format!("{at}-head")))
                    .mx(px(-8.))
                    .px(px(7.))
                    .py(ink.gap(11.))
                    .border_1()
                    .border_color(transparent_black())
                    .rounded(ink.round)
                    .gap(px(16.))
                    .items_center()
                    .when_some(opens, |s, act| {
                        s.tab_index(0)
                            .cursor_pointer()
                            .hover(|s| s.bg(ink.hover))
                            .focus_visible(|s| s.border_color(ring))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(act.clone(), window, cx)
                            }))
                    })
                    .children(tick)
                    .children(tile)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(ink.size(15.))
                                    .when(said["on"] == false || checked == Some(true), |s| {
                                        s.text_color(ink.mute)
                                    })
                                    .child(title),
                            )
                            .when(!detail.is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(ink.size(13.))
                                        .text_color(tone(&said["tone"], ink))
                                        .child(detail),
                                )
                            })
                            .children(meter(format!("{at}-meter"), &said["meter"])),
                    )
                    .when(editor.is_none(), |s| s.child(controls)),
            )
            .when(more, |s| {
                s.child(
                    v_flex()
                        .pb(ink.gap(12.))
                        .gap(ink.gap(8.))
                        .children(editor)
                        .when(!body.is_empty(), |s| {
                            s.child(
                                div()
                                    .text_size(ink.size(14.))
                                    .line_height(ink.size(22.))
                                    .child(markdown(
                                        SharedString::from(format!("{at}-text")),
                                        &body,
                                        cx,
                                    )),
                            )
                        }),
                )
            })
    }

    pub(super) fn page_sections(
        &self,
        id: &str,
        said: &Value,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut out = v_flex();
        let sections = said["sections"].as_array().into_iter().flatten();
        for (s, section) in sections.enumerate() {
            let rows = section["rows"].as_array().map_or(&[][..], Vec::as_slice);
            let empty = section["empty"].as_str().filter(|t| !t.is_empty());
            let body = section["text"].as_str().filter(|t| !t.is_empty());
            let adds = section["actions"].as_array().is_some_and(|a| !a.is_empty());
            if rows.is_empty() && empty.is_none() && body.is_none() && !adds {
                continue;
            }
            let title = section["title"].as_str().unwrap_or_default().to_string();
            let name = section["id"].as_str().map_or(s.to_string(), String::from);
            let place = format!("{id}-{name}");
            let folds = section["fold"] == true && !title.is_empty();
            let open = !folds || self.pages.unfolded.contains(&place);
            let editor = self.page_editor(id, &place, &section["actions"], ink, cx);
            let fields = self.page_fields(id, &section["actions"], ink, cx);
            let mut buttons = match editor {
                Some(_) => None,
                None => self.page_buttons(id, &place, &section["actions"], cx),
            };
            if folds {
                let (chevron, ring) = (
                    if open {
                        GIcon::ChevronDown
                    } else {
                        GIcon::ChevronRight
                    },
                    cx.theme().ring,
                );
                let act = Act::PageFold(place.clone());
                out = out.child(
                    h_flex()
                        .id(SharedString::from(format!("fold-{place}")))
                        .min_h(ink.row(44.))
                        .mx(px(-8.))
                        .px(px(7.))
                        .gap(px(8.))
                        .border_1()
                        .border_color(transparent_black())
                        .rounded(ink.round)
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(|s| s.bg(ink.hover))
                        .focus_visible(|s| s.border_color(ring))
                        .child(div().min_w_0().truncate().child(title))
                        .child(
                            div()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(rows.len().to_string()),
                        )
                        .child(Icon::new(chevron).size(px(15.)).text_color(ink.mute))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(act.clone(), window, cx)
                        })),
                );
            } else if let Some(sign) = heading_sign(section, ink) {
                let detail = section["detail"].as_str().unwrap_or_default().to_string();
                out = out.child(
                    h_flex()
                        .pt(ink.gap(24.))
                        .pb(ink.gap(4.))
                        .gap(px(10.))
                        .child(sign)
                        .child(
                            div()
                                .text_size(ink.size(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(detail),
                        )
                        .children(buttons.take()),
                );
            } else if !title.is_empty() {
                out = out.child(
                    h_flex()
                        .pt(ink.gap(32.))
                        .pb(ink.gap(4.))
                        .gap(px(16.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .min_h_6()
                                .text_size(ink.size(13.))
                                .text_color(ink.mute)
                                .child(title),
                        )
                        .children(buttons.take()),
                );
            } else if s > 0 {
                out = out.child(div().h(ink.gap(16.)));
            }
            if !open {
                continue;
            }
            out = out.children(fields);
            if let Some(empty) = empty.filter(|_| rows.is_empty()) {
                out = out.child(
                    div()
                        .pt(ink.gap(6.))
                        .text_size(ink.size(14.))
                        .text_color(ink.mute)
                        .child(empty.to_string()),
                );
            }
            if let Some(body) = body {
                out = out.child(
                    div()
                        .text_size(ink.size(14.))
                        .line_height(ink.size(22.))
                        .child(markdown(
                            SharedString::from(format!("{place}-body")),
                            body,
                            cx,
                        )),
                );
            }
            out = out.children(editor.map(|editor| editor.py(ink.gap(10.))));
            for (r, row) in rows.iter().enumerate() {
                let at = row["id"].as_str().map_or(r.to_string(), String::from);
                out = out.child(self.page_row(id, format!("{place}-{at}"), row, ink, cx));
            }
            out = out.children(buttons.map(|b| b.pt(ink.gap(8.))));
        }
        out
    }

    pub fn page_inside(&self, page: &Page, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let id = page.id.as_str();
        let said = match self.pages.said.get(id) {
            None => return self.page_loading(page, ink),
            Some(Err(e)) => return self.page_failed(page, e, ink, cx),
            Some(Ok(said)) => said,
        };
        let out = v_flex()
            .children(self.page_fields(id, &said["actions"], ink, cx))
            .children(self.page_live(id, ink))
            .child(self.page_sections(id, said, ink, cx));
        match self.page_editor(id, "page", &said["actions"], ink, cx) {
            Some(editor) => out.child(editor.py(ink.gap(10.))),
            None => out.children(self.page_buttons(id, "page", &said["actions"], cx)),
        }
    }

    pub(super) fn page_quiet(&self, page: &Page, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let said = self.pages.said.get(&page.id)?;
        said.is_ok().then(|| self.page_inside(page, ink, cx))
    }

    pub fn page_settings(&self, tab: Tab, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let pages = tab.area().into_iter().flat_map(|area| self.parts(area));
        pages
            .filter_map(|page| {
                let body = self.page_quiet(&page, ink, cx)?;
                let plugin = self
                    .plugin_page
                    .plugins
                    .iter()
                    .find(|p| p.name == page.plugin);
                let title = plugin.map_or(page.title, |p| p.title.clone());
                Some(v_flex().child(section(title, ink)).child(body))
            })
            .collect()
    }

    pub fn page_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let page = self.pane_page();
        div()
            .id("plugin-pane")
            .flex_1()
            .min_h_0()
            .px(px(20.))
            .pb(px(20.))
            .overflow_y_scroll()
            .children(page.map(|p| self.page_inside(&p, &ink, cx)))
            .into_any_element()
    }

    pub fn page_beside(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let mut out = v_flex().flex_none().px(px(8.));
        for page in self.parts("sidebar") {
            let open = self.pages.unfolded.contains(&page.id);
            let chevron = match open {
                true => GIcon::ChevronDown,
                false => GIcon::ChevronRight,
            };
            let act = Act::PageFold(page.id.clone());
            let body = open.then(|| self.page_quiet(&page, &ink, cx)).flatten();
            let head = self.nav(page.title, page.icon, false, act, cx).child(
                Icon::new(chevron)
                    .ml_auto()
                    .size(px(12.))
                    .text_color(ink.mute),
            );
            out = out.child(head).children(body.map(|body| {
                div()
                    .id(SharedString::from(format!("beside-{}", page.id)))
                    .max_h(px(240.))
                    .px(px(10.))
                    .pb(ink.gap(8.))
                    .overflow_y_scroll()
                    .child(body)
            }));
        }
        out
    }
}

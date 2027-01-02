use std::collections::HashSet;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;

use super::*;

pub struct Shelf {
    pub id: String,
    page: String,
    said: Value,
    pub chats: Vec<usize>,
}

fn holds(group: &Value, session: &str) -> bool {
    let mut chats = group["chats"].as_array().into_iter().flatten();
    chats.any(|id| id == session)
}

impl Gray {
    fn chat_pages(&self) -> Vec<(Page, &Value)> {
        let view = &self.sidebar_view;
        if view.show_archived || view.show_snoozed {
            return Vec::new();
        }
        let pages = self.parts("chats").into_iter();
        let said = |page: Page| {
            let said = self.pages.said.get(&page.id)?.as_ref().ok()?;
            Some((page, said))
        };
        pages.filter_map(said).collect()
    }

    fn at_rest(&self, session: &str) -> bool {
        let asks = self
            .of_session(session)
            .is_some_and(|conv| conv.ask.is_some());
        !asks && !self.working(session) && !self.sidebar_view.pinned.iter().any(|id| id == session)
    }

    pub fn chat_shelves(&self) -> Vec<Shelf> {
        let mut taken = HashSet::new();
        let mut out = Vec::new();
        for (page, said) in self.chat_pages() {
            for group in said["groups"].as_array().into_iter().flatten() {
                let held = |i: &usize| {
                    let id = &self.sessions[*i].id;
                    holds(group, id) && self.in_list(*i) && self.at_rest(id) && taken.insert(*i)
                };
                let chats: Vec<usize> = (0..self.sessions.len()).filter(held).collect();
                if !chats.is_empty() {
                    let name = group["id"].as_str().unwrap_or_default();
                    out.push(Shelf {
                        id: format!("{}/{name}", page.id),
                        page: page.id.clone(),
                        said: group.clone(),
                        chats,
                    });
                }
            }
        }
        out
    }

    pub fn shelf_open(&self, shelf: &Shelf) -> bool {
        self.pages.unfolded.contains(&shelf.id)
    }

    pub fn chat_buttons(&self, session: &str, cx: &mut Context<Self>) -> Vec<Button> {
        let pages = match self.at_rest(session) {
            true => self.chat_pages(),
            false => Vec::new(),
        };
        let mute = ink(cx).mute;
        let mut out = Vec::new();
        for (page, said) in pages {
            let mut groups = said["groups"].as_array().into_iter().flatten();
            let group = groups.find(|group| holds(group, session)).unwrap_or(said);
            for action in group["buttons"].as_array().into_iter().flatten() {
                let mut action = action.clone();
                if let Some(argv) = action.get_mut("argv").and_then(Value::as_array_mut) {
                    argv.push(session.into());
                    let button = self.page_button(&page.id, session, &action, cx);
                    out.extend(button.map(|b| b.size(px(22.)).p_0().text_color(mute)));
                }
            }
        }
        out
    }

    pub fn chat_rows(&self, session: &str) -> Vec<Value> {
        if self.conv_at(0).session.as_deref() != Some(session) {
            return Vec::new();
        }
        let pages = self.chat_pages().into_iter();
        let rows = pages.filter_map(|(_, said)| said["rows"][session].as_array());
        rows.flatten().cloned().collect()
    }

    pub fn under_row(&self, ix: usize, said: &Value, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let ring = cx.theme().ring;
        let text = |key: &str| said[key].as_str().map(String::from);
        let session = text("session");
        let open = session
            .as_deref()
            .is_some_and(|id| self.session_side(id).is_some());
        let act = match text("subagent") {
            Some(run) => Some(Act::Subagent(run)),
            None => session.map(Act::Open),
        };
        let works = said["working"] == true;
        let color = match said["tone"].as_str() {
            _ if works => ink.mute,
            Some("warn") => ink.warn,
            _ => ink.text,
        };
        let title = div().flex_1().min_w_0().truncate().text_color(color);
        let row = h_flex()
            .id(("under", ix))
            .h(ink.row(28.))
            .pl(px(27.))
            .pr(px(9.))
            .rounded(ink.round)
            .border_1()
            .border_color(transparent_black())
            .text_size(ink.size(13.))
            .when(open, |s| s.bg(ink.hover))
            .child(title.child(text("title").unwrap_or_default()))
            .when(works, |s| s.child(spinner(ink.mute)))
            .when_some(act, |s, act| {
                s.tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.bg(ink.hover))
                    .focus_visible(|s| s.border_color(ring))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)),
                    )
            });
        div().w_full().px(px(8.)).child(row).into_any_element()
    }

    pub fn shelf_row(&self, shelf: &Shelf, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let ring = cx.theme().ring;
        let chevron = match self.shelf_open(shelf) {
            true => GIcon::ChevronDown,
            false => GIcon::ChevronRight,
        };
        let title = shelf.said["title"].as_str().unwrap_or_default().to_string();
        let act = Act::PageFold(shelf.id.clone());
        let buttons = self.page_buttons(&shelf.page, &shelf.id, &shelf.said["actions"], cx);
        let head = h_flex()
            .id(SharedString::from(shelf.id.clone()))
            .h(ink.row(30.))
            .px(px(9.))
            .gap(px(6.))
            .rounded(ink.round)
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .tab_index(0)
            .hover(|s| s.bg(ink.hover))
            .focus_visible(|s| s.border_color(ring))
            .text_size(ink.size(12.))
            .text_color(ink.mute)
            .child(div().min_w_0().truncate().child(title))
            .child(shelf.chats.len().to_string())
            .child(Icon::new(chevron).size(px(12.)))
            .children(buttons.map(|buttons| {
                let buttons = buttons.ml_auto();
                buttons.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx)));
        let row = div().w_full().px(px(8.)).pt(ink.gap(12.)).pb(ink.gap(2.));
        row.child(head).into_any_element()
    }

    pub fn page_archive(
        &mut self,
        mut ids: Vec<String>,
        sure: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = ids.join(" ");
        if !sure && self.pages.sure.as_ref() != Some(&key) {
            self.pages.sure = Some(key);
            return cx.notify();
        }
        self.pages.sure = None;
        ids.retain(|id| {
            self.sessions.iter().any(|s| s.id == *id)
                && self.at_rest(id)
                && !self.archived.contains(id)
                && !self.snoozed.contains_key(id)
        });
        self.archived.extend(ids.iter().cloned());
        self.save_window(cx);
        let said = match ids.len() {
            1 => "1 chat archived".into(),
            n => format!("{n} chats archived"),
        };
        let me = cx.weak_entity();
        let said = Notification::new().message(said).action(move |_, _, cx| {
            let (me, ids) = (me.clone(), ids.clone());
            Button::new("unarchive").label("Undo").on_click(cx.listener(
                move |said, _, window, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.archived.retain(|id| !ids.contains(id));
                        this.save_window(cx);
                        this.sync(cx);
                    });
                    said.dismiss(window, cx);
                },
            ))
        });
        window.push_notification(said.autohide(true), cx);
        self.sync(cx);
    }
}

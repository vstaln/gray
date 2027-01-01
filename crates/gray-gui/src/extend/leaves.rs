use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::app::{Act, Gray, Kinds, Tab};
use crate::art::icons::GIcon;
use crate::extend::pages;
use crate::look::theme::{ink, px};

pub const SEARCH: &str = "gray:search";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Leaf {
    Settings,
    Plugins,
    Activity,
    Page(String),
}

impl Leaf {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "settings" => Some(Self::Settings),
            "plugins" => Some(Self::Plugins),
            _ => Some(Self::Page(name.strip_prefix("page:")?.into())),
        }
    }

    pub fn name(&self) -> Option<String> {
        match self {
            Self::Settings => Some("settings".into()),
            Self::Plugins => Some("plugins".into()),
            Self::Page(id) => Some(format!("page:{id}")),
            Self::Activity => None,
        }
    }

    pub fn shown(&self) -> Option<(String, GIcon)> {
        match self {
            Self::Settings => Some(("Settings".into(), GIcon::Settings)),
            Self::Plugins => Some(("Plugins".into(), GIcon::Plug)),
            Self::Activity => Some(("Activity".into(), GIcon::Inbox)),
            Self::Page(id) if id == SEARCH => Some(("Search".into(), GIcon::Search)),
            Self::Page(id) => pages::find(id).map(|p| (p.title, p.icon)),
        }
    }
}

impl Gray {
    fn beneath(&self) -> Option<Leaf> {
        if let Some(page) = self.host_page() {
            return Some(Leaf::Page(page.into()));
        }
        match &self.pages.open {
            _ if !self.home => None,
            Some(id) => Some(Leaf::Page(id.clone())),
            None if self.boxed => None,
            None => Some(Leaf::Activity),
        }
    }

    pub fn leaf(&self) -> Option<Leaf> {
        match self.settings {
            Some(Tab::Plugins) => Some(Leaf::Plugins),
            Some(_) => Some(Leaf::Settings),
            None => self.beneath(),
        }
    }

    pub fn leaf_of(&self, key: usize) -> Option<&Leaf> {
        self.leaves.iter().find(|l| l.0 == key).map(|l| &l.1)
    }

    pub fn front(&self) -> usize {
        let leaf = self.leaf();
        let found = self.leaves.iter().find(|l| Some(&l.1) == leaf.as_ref());
        let at = self.talks[self.at].key;
        let chat = match self.tabs.contains(&at) {
            true => at,
            false => self.talks[0].key,
        };
        found.map_or(chat, |l| l.0)
    }

    pub fn tabs_shown(&self) -> Vec<usize> {
        let shown = |key: &usize| match self.leaf_of(*key) {
            Some(leaf) => leaf.shown().is_some(),
            None => self.known(*key).is_some(),
        };
        self.tabs.iter().copied().filter(shown).collect()
    }

    pub fn show_leaf(&mut self, leaf: Leaf, window: &mut Window, cx: &mut Context<Self>) {
        let act = match leaf {
            Leaf::Settings => Act::Tab(self.settled),
            Leaf::Plugins => Act::Tab(Tab::Plugins),
            Leaf::Activity => Act::Home,
            Leaf::Page(id) => Act::Page(id),
        };
        self.act(act, window, cx)
    }

    pub fn drop_leaf(&mut self, leaf: &Leaf) {
        let gone = self.leaves.iter().find(|l| l.1 == *leaf).map(|l| l.0);
        self.tabs.retain(|k| Some(*k) != gone);
        self.leaves.retain(|l| l.1 != *leaf);
        match (leaf, self.settings) {
            (Leaf::Plugins, Some(Tab::Plugins)) => self.settings = None,
            (Leaf::Settings, Some(tab)) if tab != Tab::Plugins => self.settings = None,
            _ => {}
        }
        if *leaf == Leaf::Settings {
            self.settled = Tab::General;
        }
        if let Leaf::Page(page) = leaf {
            self.part_hosted(page);
        }
        if self.beneath().as_ref() == Some(leaf) {
            self.home = false;
            self.pages.open = None;
        }
        if *leaf == Leaf::Page(SEARCH.into()) {
            self.sought.clear();
        }
    }

    pub fn shut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(leaf) = self.leaf() {
            self.picking.picker = None;
            self.drop_leaf(&leaf);
            self.save_window(cx);
        }
        self.refocus(window, cx);
        self.sync(cx);
    }

    pub fn settle_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.settings.filter(|t| *t != Tab::Plugins) {
            self.settled = tab;
        }
        let mut moved = false;
        let leaf = self.leaf();
        if leaf.is_none() {
            self.leave_aside(window, cx);
        }
        if leaf != Some(Leaf::Activity)
            && self.leaves.iter().any(|l| l.1 == Leaf::Activity)
            && self.inbox().is_empty()
        {
            self.drop_leaf(&Leaf::Activity);
            moved = true;
        }
        match leaf {
            Some(leaf) if self.leaves.iter().all(|l| l.1 != leaf) => {
                let key = self.new_key();
                self.leaves.push((key, leaf));
                self.tabs.push(key);
                moved = true;
            }
            None if !self.tabs.contains(&self.talks[0].key) => {
                self.tabs.push(self.talks[0].key);
                moved = true;
            }
            _ => {}
        }
        let front = self.front();
        if self.fronted != front {
            self.fronted = front;
            moved = true;
            if let Some(at) = self.tabs_shown().iter().position(|k| *k == front) {
                self.tab_scroll.scroll_to_item(at);
            }
        }
        if moved {
            self.save_window(cx);
            self.snapshot(cx);
        }
        if !self.searching() {
            return;
        }
        match &self.picking.picker {
            Some(picker) if picker.kind == Kinds::Everything => {
                self.sought = self.search.read(cx).value().to_string();
            }
            None if self.sidebar_view.renaming.is_none() => {
                cx.on_next_frame(window, |this, window, cx| {
                    if this.searching()
                        && this.picking.picker.is_none()
                        && this.sidebar_view.renaming.is_none()
                    {
                        this.reopen_search(window, cx);
                    }
                })
            }
            _ => {}
        }
    }

    pub fn searching(&self) -> bool {
        self.page_open(SEARCH)
    }

    pub fn search_inside(&self) -> bool {
        self.searching()
            && self
                .picking
                .picker
                .as_ref()
                .is_some_and(|p| p.kind == Kinds::Everything)
    }

    pub fn reopen_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sought = self.sought.clone();
        self.picking.picker = None;
        self.open_picker(Kinds::Everything, window, cx);
        if !sought.is_empty() {
            self.search
                .update(cx, |s, cx| s.set_value(sought, window, cx));
            self.filter(cx);
        }
    }

    pub fn search_view(&self, hidden: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let column = v_flex()
            .size_full()
            .max_w(px(760.))
            .child(
                div()
                    .flex_none()
                    .py(px(8.))
                    .border_b(ink.edge)
                    .border_color(ink.line)
                    .child(self.search_row(Kinds::Everything, &ink, cx)),
            )
            .children(
                self.search_inside()
                    .then(|| self.choices_list(cx))
                    .flatten(),
            );
        v_flex()
            .size_full()
            .track_focus(&self.home_focus)
            .child(self.topbar(None, hidden, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .justify_center()
                    .px(px(36.))
                    .child(column),
            )
            .into_any_element()
    }
}

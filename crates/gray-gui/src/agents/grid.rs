use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, WindowExt, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray, Kinds};
use crate::art::icons::GIcon;
use crate::look::theme::{ink, px, scale};
use crate::view::{Carried, lift, pane_width};

pub const SLOTS: usize = 8;
const PICK: usize = SLOTS;
const WIDTH: f32 = 280.;
const HEIGHT: f32 = 180.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

impl Way {
    fn back(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }
}

#[derive(Clone)]
pub struct Cell {
    pub slot: usize,
    pub share: f32,
}

#[derive(Clone)]
pub struct Lane {
    pub share: f32,
    pub cells: Vec<Cell>,
}

#[derive(Clone)]
pub struct Grid {
    pub lanes: Vec<Lane>,
}

#[derive(Clone)]
pub struct Parked {
    grid: Grid,
    keys: [usize; SLOTS],
}

impl Parked {
    pub fn holds(&self, key: usize) -> bool {
        self.grid.slots().any(|slot| self.keys[slot] == key)
    }

    fn drop(&mut self, key: usize, tabs: &[usize]) {
        let Some(mut slot) = self.grid.slots().find(|s| self.keys[*s] == key) else {
            return;
        };
        if slot == 0 {
            let heir = |s: &usize| *s != 0 && tabs.contains(&self.keys[*s]);
            let Some(heir) = self.grid.slots().find(heir) else {
                self.grid = Grid::of(0);
                return;
            };
            self.grid.swap(0, heir);
            self.keys.swap(0, heir);
            slot = heir;
        }
        self.grid.remove(slot);
    }
}

#[derive(Clone)]
struct Edge {
    lane: Option<usize>,
    at: usize,
}

fn split(shares: &mut Vec<f32>, from: usize, to: usize) {
    let even = shares.iter().all(|s| (s - shares[0]).abs() < 0.01);
    let half = shares[from] / 2.;
    shares[from] = half;
    shares.insert(to, half);
    if even {
        level(shares);
    }
}

fn level(shares: &mut [f32]) {
    let each = 1. / shares.len() as f32;
    shares.fill(each);
}

fn fill(shares: &mut [f32]) {
    let all: f32 = shares.iter().sum();
    for share in shares {
        *share /= all;
    }
}

fn pull(shares: &mut [f32], at: usize, to: f32, least: f32) {
    let before: f32 = shares[..at].iter().sum();
    let both = shares[at] + shares[at + 1];
    let least = least.min(both / 2.);
    shares[at] = (to - before).clamp(least, both - least);
    shares[at + 1] = both - shares[at];
}

impl Lane {
    fn of(slot: usize) -> Self {
        Self {
            share: 1.,
            cells: vec![Cell { slot, share: 1. }],
        }
    }

    fn reshare(&mut self, change: impl FnOnce(&mut [f32])) {
        let mut shares: Vec<f32> = self.cells.iter().map(|c| c.share).collect();
        change(&mut shares);
        for (cell, share) in self.cells.iter_mut().zip(shares) {
            cell.share = share;
        }
    }
}

impl Grid {
    pub fn of(slot: usize) -> Self {
        Self {
            lanes: vec![Lane::of(slot)],
        }
    }

    pub fn slots(&self) -> impl Iterator<Item = usize> {
        self.lanes.iter().flat_map(|l| &l.cells).map(|c| c.slot)
    }

    pub fn across(&self) -> usize {
        self.lanes.len()
    }

    pub fn many(&self) -> bool {
        self.slots().nth(1).is_some()
    }

    fn find(&self, slot: usize) -> Option<(usize, usize)> {
        self.lanes.iter().enumerate().find_map(|(l, lane)| {
            let cell = lane.cells.iter().position(|c| c.slot == slot)?;
            Some((l, cell))
        })
    }

    fn reshare(&mut self, change: impl FnOnce(&mut [f32])) {
        let mut shares: Vec<f32> = self.lanes.iter().map(|l| l.share).collect();
        change(&mut shares);
        for (lane, share) in self.lanes.iter_mut().zip(shares) {
            lane.share = share;
        }
    }

    fn add(&mut self, from: usize, slot: usize, way: Way) {
        let (l, c) = self.find(from).unwrap_or((0, 0));
        let after = usize::from(matches!(way, Way::Right | Way::Down));
        if matches!(way, Way::Left | Way::Right) {
            let mut shares: Vec<f32> = self.lanes.iter().map(|l| l.share).collect();
            split(&mut shares, l, l + after);
            self.lanes.insert(l + after, Lane::of(slot));
            self.reshare(|all| all.copy_from_slice(&shares));
        } else {
            let lane = &mut self.lanes[l];
            let mut shares: Vec<f32> = lane.cells.iter().map(|c| c.share).collect();
            split(&mut shares, c, c + after);
            lane.cells.insert(c + after, Cell { slot, share: 0. });
            lane.reshare(|all| all.copy_from_slice(&shares));
        }
    }

    pub fn remove(&mut self, slot: usize) {
        let Some((l, c)) = self.find(slot).filter(|_| self.many()) else {
            return;
        };
        self.lanes[l].cells.remove(c);
        if self.lanes[l].cells.is_empty() {
            self.lanes.remove(l);
            self.reshare(fill);
        } else {
            self.lanes[l].reshare(fill);
        }
    }

    fn swap(&mut self, a: usize, b: usize) {
        for cell in self.lanes.iter_mut().flat_map(|l| &mut l.cells) {
            if cell.slot == a {
                cell.slot = b;
            } else if cell.slot == b {
                cell.slot = a;
            }
        }
    }
}

impl Gray {
    pub fn choosing(&self) -> bool {
        self.picking
            .picker
            .as_ref()
            .is_some_and(|p| p.kind == Kinds::Split)
    }

    pub fn paired(&self) -> bool {
        self.grid.many() || self.choosing()
    }

    pub fn session_side(&self, id: &str) -> Option<usize> {
        self.of_session(id).and_then(|c| self.side_of(c.key))
    }

    pub fn widen(
        &mut self,
        from: usize,
        way: Way,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        let taken: Vec<usize> = self.grid.slots().collect();
        let Some(slot) = (0..SLOTS).find(|s| !taken.contains(s)) else {
            let said = format!("{SLOTS} chats is the most that can be open at once.");
            window.push_notification(Notification::new().message(said), cx);
            return None;
        };
        self.grid.add(from, slot, way);
        self.painted = (0., 0., false);
        Some(slot)
    }

    pub fn vacate(&mut self, slot: usize) {
        self.leave(slot);
        self.grid.remove(slot);
        self.talks[slot].key = 0;
        self.painted = (0., 0., false);
        if self.at == slot {
            self.at = 0;
        }
        if self.detail == Some(slot) {
            self.detail = None;
        }
        if self.waking.as_ref().is_some_and(|w| w.side == slot) {
            self.waking = None;
        }
        if self.limits == Some(slot) {
            self.limits = None;
        }
    }

    pub fn unpark(&mut self, key: usize) {
        for parked in &mut self.parked {
            parked.drop(key, &self.tabs);
        }
        self.parked.retain(|p| p.grid.many());
    }

    pub fn regroup(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let before = self.talks[0].key;
        if before == key {
            return false;
        }
        let gone = |k: &usize| self.known(*k).is_none();
        let lost: Vec<usize> = self.parked.iter().flat_map(|p| p.keys).collect();
        for key in lost.into_iter().filter(gone).collect::<Vec<_>>() {
            self.unpark(key);
        }
        let found = self.parked.iter().find(|p| p.holds(key)).cloned();
        let spare = self.spare(before);
        let replaced = !self.apart && (spare || self.swap) && !self.tabs.contains(&key);
        if found.is_none() && replaced {
            return false;
        }
        if self.grid.many() {
            let mut left = Parked {
                grid: self.grid.clone(),
                keys: self.talks.each_ref().map(|t| t.key),
            };
            if spare {
                left.drop(before, &self.tabs);
            }
            for slot in self.grid.slots().filter(|s| *s != 0).collect::<Vec<_>>() {
                self.vacate(slot);
            }
            if left.grid.many() {
                self.parked.push(left);
            }
        }
        let Some(Parked { grid, keys }) = found else {
            return false;
        };
        let rest: Vec<usize> = grid.slots().filter(|s| *s != 0).collect();
        for slot in &rest {
            self.talks[*slot].key = keys[*slot];
            self.talks[*slot].rows.clear();
        }
        self.staying = true;
        self.show(0, keys[0], window, cx);
        self.grid = grid;
        for slot in &rest {
            self.show(*slot, keys[*slot], window, cx);
        }
        for slot in rest.into_iter().chain([0]).filter(|s| keys[*s] != key) {
            self.reread(keys[slot], cx);
        }
        self.at = self.side_of(key).unwrap_or(0);
        self.painted = (0., 0., false);
        self.refocus(window, cx);
        self.sync(cx);
        true
    }

    pub fn close_side(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(heir) = self.grid.slots().find(|s| *s != slot) else {
            return;
        };
        if slot != 0 {
            self.vacate(slot);
            self.refocus(window, cx);
            return self.sync(cx);
        }
        let key = self.talks[heir].key;
        self.leave(0);
        self.grid.swap(0, heir);
        self.vacate(heir);
        self.apart = true;
        self.staying = true;
        self.show(0, key, window, cx);
    }

    fn put(&mut self, slot: usize, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.known(key).map(|c| c.session.clone()) {
            Some(Some(id)) => self.show_session(slot, &id, window, cx),
            Some(None) => self.show(slot, key, window, cx),
            None => {}
        }
    }

    pub fn land(
        &mut self,
        carried: &Carried,
        slot: usize,
        way: Option<Way>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.carrying = false;
        if carried.key.is_some_and(|k| self.leaf_of(k).is_some()) {
            return;
        }
        self.settings = None;
        self.home = false;
        let id = carried.session.clone();
        let open = id.as_ref().and_then(|id| self.of_session(id));
        let key = carried.key.or(open.map(|c| c.key));
        let from = key.and_then(|k| self.side_of(k));
        match (from, way) {
            (Some(from), None) if from != slot => {
                self.grid.swap(from, slot);
                self.at = from;
            }
            (Some(from), Some(way)) if from != slot => {
                self.grid.remove(from);
                self.grid.add(slot, from, way);
                self.at = from;
            }
            (Some(from), Some(way)) if !self.grid.many() => {
                let chat = |k: &usize| Some(*k) != key && self.known(*k).is_some();
                let next = self.tabs.iter().rev().copied().find(chat);
                let cwd = self.conv_at(from).cwd.clone();
                if let Some(free) = self.widen(from, way.back(), window, cx) {
                    match next {
                        Some(next) => self.put(free, next, window, cx),
                        None => self.show_new(free, cwd, window, cx),
                    }
                    self.at = from;
                }
            }
            (Some(_), _) => {}
            (None, way) => {
                let into = match way {
                    Some(way) => self.widen(slot, way, window, cx),
                    None => Some(slot),
                };
                if let Some(into) = into {
                    self.staying = into == 0;
                    match (key, id) {
                        (Some(key), _) => self.put(into, key, window, cx),
                        (None, Some(id)) if into == 0 => self.act(Act::Open(id), window, cx),
                        (None, Some(id)) => self.show_session(into, &id, window, cx),
                        (None, None) => {}
                    }
                    self.staying = false;
                    if self.talks[into].key == 0 {
                        self.vacate(into);
                    }
                }
            }
        }
        self.painted = (0., 0., false);
        self.refocus(window, cx);
        self.save_window(cx);
        cx.notify();
    }

    pub fn landing(&self, slot: usize, cx: &mut Context<Self>) -> Option<Div> {
        if !self.carrying || !cx.has_active_drag() {
            return None;
        }
        let glow = cx.theme().primary.opacity(0.18);
        let zone = |name: &'static str, way: Option<Way>, cx: &mut Context<Self>| {
            div()
                .id((name, slot))
                .drag_over::<Carried>(move |s, _, _, _| s.bg(glow))
                .on_drop(cx.listener(move |this, carried: &Carried, window, cx| {
                    this.land(carried, slot, way, window, cx)
                }))
        };
        let side = |s: Stateful<Div>| s.h_full().w(relative(0.25));
        let end = |s: Stateful<Div>| s.w_full().h(relative(0.3));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .child(side(zone("land-left", Some(Way::Left), cx)))
                .child(
                    v_flex()
                        .h_full()
                        .w(relative(0.5))
                        .child(end(zone("land-up", Some(Way::Up), cx)))
                        .child(zone("land-here", None, cx).w_full().h(relative(0.4)))
                        .child(end(zone("land-down", Some(Way::Down), cx))),
                )
                .child(side(zone("land-right", Some(Way::Right), cx))),
        )
    }

    fn edge(
        &self,
        lane: Option<usize>,
        at: usize,
        along: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let (name, tall) = match lane {
            None => (("lane-edge", at), true),
            Some(lane) => (("cell-edge", lane * SLOTS + at), false),
        };
        let line = ink.mute.opacity(0.28);
        let fade = |angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(line.opacity(0.), 0.),
                linear_color_stop(line, 1.),
            )
        };
        let grip = div()
            .absolute()
            .rounded_full()
            .bg(ink.mute)
            .invisible()
            .group_hover("edge", |s| s.visible());
        div()
            .id(name)
            .group("edge")
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .map(|s| match tall {
                true => s
                    .top_0()
                    .h_full()
                    .w(px(9.))
                    .left(relative(along))
                    .ml(px(-4.5))
                    .py(px(20.))
                    .flex_col()
                    .cursor_col_resize()
                    .child(div().w(px(1.)).flex_1().bg(fade(180.)))
                    .child(div().w(px(1.)).flex_1().bg(fade(0.)))
                    .child(grip.w(px(3.)).h(px(44.)).top(relative(0.5)).mt(px(-22.))),
                false => s
                    .left_0()
                    .w_full()
                    .h(px(9.))
                    .top(relative(along))
                    .mt(px(-4.5))
                    .px(px(20.))
                    .cursor_row_resize()
                    .child(div().h(px(1.)).flex_1().bg(fade(90.)))
                    .child(div().h(px(1.)).flex_1().bg(fade(270.)))
                    .child(grip.h(px(3.)).w(px(44.)).left(relative(0.5)).ml(px(-22.))),
            })
            .on_drag(Edge { lane, at }, |_, _, _, cx| cx.new(|_| gpui_kit::Empty))
            .on_click(cx.listener(move |this, click: &ClickEvent, _, cx| {
                if click.click_count() == 2 {
                    match lane {
                        None => this.grid.reshare(level),
                        Some(lane) => {
                            if let Some(lane) = this.grid.lanes.get_mut(lane) {
                                lane.reshare(level);
                            }
                        }
                    }
                    this.painted = (0., 0., false);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn tug(&mut self, edge: &Edge, bounds: Bounds<Pixels>, to: Point<Pixels>) {
        let (from, long, least) = match edge.lane {
            None => (to.x - bounds.left(), bounds.size.width, WIDTH),
            Some(_) => (to.y - bounds.top(), bounds.size.height, HEIGHT),
        };
        let long = f32::from(long).max(1.);
        let (to, least) = (f32::from(from) / long, least * scale() / long);
        let at = edge.at;
        let change = |all: &mut [f32]| {
            if at + 1 < all.len() {
                pull(all, at, to, least);
            }
        };
        match edge.lane {
            None => self.grid.reshare(change),
            Some(lane) => {
                if let Some(lane) = self.grid.lanes.get_mut(lane) {
                    lane.reshare(change);
                }
            }
        }
        self.painted = (0., 0., false);
    }

    fn cramped(&self, grid: &Grid, room: f32) -> bool {
        let narrow = grid.lanes.len() > 1 && room < WIDTH * grid.lanes.len() as f32;
        let short = grid
            .lanes
            .iter()
            .any(|lane| lane.cells.len() > 1 && self.tall < HEIGHT * lane.cells.len() as f32);
        narrow || short
    }

    pub fn span(&self, slot: usize) -> f32 {
        let (room, _, paned) = self.painted;
        if self.home {
            return room;
        }
        let room = match paned {
            true => room - pane_width(self.pane_view.pane_width, room),
            false => room,
        };
        if self.cramped(&self.grid, room) {
            return room;
        }
        let lanes = &self.grid.lanes;
        let at = self.grid.find(slot).and_then(|(l, _)| lanes.get(l));
        at.map_or(room, |lane| room * lane.share)
    }

    pub fn grid_view(&mut self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let mut grid = self.grid.clone();
        if self.choosing() {
            let (from, way) = self.split.unwrap_or((self.at, Way::Right));
            grid.add(from, PICK, way);
        }
        let titled = grid.many();
        if self.cramped(&grid, room) {
            grid = Grid::of(if self.choosing() { PICK } else { self.at });
        }
        let mut lanes = Vec::new();
        let mut edges = Vec::new();
        let mut along = 0.;
        for (l, lane) in grid.lanes.iter().enumerate() {
            if l > 0 {
                edges.push(self.edge(None, l - 1, along, cx));
            }
            along += lane.share;
            let mut cells = Vec::new();
            let mut down = 0.;
            let mut rules = Vec::new();
            for (c, cell) in lane.cells.iter().enumerate() {
                if c > 0 {
                    rules.push(self.edge(Some(l), c - 1, down, cx));
                }
                down += cell.share;
                let slot = cell.slot;
                let frame = v_flex()
                    .id(("cell", slot))
                    .relative()
                    .w_full()
                    .h(relative(cell.share))
                    .min_h_0()
                    .overflow_hidden();
                cells.push(if slot == PICK {
                    frame.child(self.chooser(false, cx))
                } else {
                    let bar = titled.then(|| {
                        let held = Carried {
                            key: Some(self.talks[slot].key),
                            session: None,
                            title: self.title_of(self.conv_at(slot)),
                        };
                        let title = self.chat_title(slot, &ink);
                        let close = Act::Leave(slot);
                        self.topbar(Some(title), false, cx)
                            .id(("bar", slot))
                            .on_drag(held, lift(cx.weak_entity()))
                            .when(self.grid.many(), |s| {
                                s.child(self.icon_button(
                                    ("close-chat", slot),
                                    GIcon::Close,
                                    "Close",
                                    close,
                                    cx,
                                ))
                            })
                    });
                    frame
                        .children(bar)
                        .child(self.side_of_stage(slot, cx))
                        .children(self.landing(slot, cx))
                });
            }
            lanes.push(
                v_flex()
                    .relative()
                    .h_full()
                    .w(relative(lane.share))
                    .min_w_0()
                    .on_drag_move(cx.listener(move |this, drag: &DragMoveEvent<Edge>, _, cx| {
                        let edge = drag.drag(cx).clone();
                        if edge.lane == Some(l) {
                            this.tug(&edge, drag.bounds, drag.event.position);
                            cx.notify();
                        }
                    }))
                    .children(cells)
                    .children(rules),
            );
        }
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .on_drag_move(cx.listener(|this, drag: &DragMoveEvent<Edge>, _, cx| {
                let edge = drag.drag(cx).clone();
                if edge.lane.is_none() {
                    this.tug(&edge, drag.bounds, drag.event.position);
                    cx.notify();
                }
            }))
            .children(lanes)
            .children(edges)
            .into_any_element()
    }
}

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use gpui_kit::base::TextView;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::text::{RangeHighlight, RenderedText, TextViewState};
use gpui_kit::component::{Disableable, Icon, h_flex};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::Gray;
use crate::icons::GIcon;
use crate::model::{Fold, Item, Kind, Row, Steps, Tool, Turn};
use crate::theme::{Ink, ink, px};
use crate::view::TITLED;

type Place = (usize, usize);

struct Held {
    source: String,
    state: Entity<TextViewState>,
    seen: Option<RenderedText>,
    strong: bool,
    _sub: Subscription,
}

#[derive(Default)]
struct Marks {
    query: String,
    held: BTreeMap<String, Held>,
    wanted: RefCell<BTreeMap<String, String>>,
    missed: RefCell<HashSet<u64>>,
}

impl Global for Marks {}

impl Marks {
    fn holds(&self, source: &str) -> bool {
        if self.query.is_empty() {
            return false;
        }
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        let key = hasher.finish();
        if self.missed.borrow().contains(&key) {
            return false;
        }
        let holds = tally(source, &self.query) > 0;
        if !holds {
            let mut missed = self.missed.borrow_mut();
            if missed.len() > 4096 {
                missed.clear();
            }
            missed.insert(key);
        }
        holds
    }
}

#[derive(Clone, Copy)]
struct Was {
    turn: Option<bool>,
    item: Option<bool>,
    whole: bool,
}

pub struct Find {
    key: usize,
    side: usize,
    pub input: Entity<InputState>,
    query: String,
    known: HashMap<(u64, usize), (usize, usize)>,
    found: Vec<(Place, usize)>,
    at: usize,
    reveal: bool,
    opened: Option<(Place, Was)>,
    _sub: Subscription,
}

fn needle(query: &str) -> Option<(bool, String)> {
    let plain = !query.contains(['*', '`']);
    let query: String = query.chars().flat_map(char::to_lowercase).collect();
    (!query.trim().is_empty()).then_some((plain, query))
}

fn letters(text: &str, plain: bool) -> impl Iterator<Item = (usize, char)> + '_ {
    let chars = text.char_indices();
    let kept = chars.filter(move |(_, c)| !plain || !matches!(c, '*' | '`'));
    kept.flat_map(|(at, c)| c.to_lowercase().map(move |c| (at, c)))
}

fn tally(text: &str, query: &str) -> usize {
    let Some((plain, query)) = needle(query) else {
        return 0;
    };
    let mut flat = String::with_capacity(text.len());
    flat.extend(letters(text, plain).map(|(_, c)| c));
    flat.match_indices(&query).count()
}

fn spans(text: &str, query: &str) -> Vec<Range<usize>> {
    let Some((plain, query)) = needle(query) else {
        return Vec::new();
    };
    let mut flat = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    for (at, c) in letters(text, plain) {
        flat.push(c);
        from.resize(flat.len(), at);
    }
    let found = flat.match_indices(&query);
    let found = found.filter_map(|(at, hit)| {
        let last = from[at + hit.len() - 1];
        let wide = text[last..].chars().next()?.len_utf8();
        Some(from[at]..last + wide)
    });
    found.collect()
}

fn told(tool: &Tool) -> String {
    let subject = match tool.shell() {
        true => crate::shell::without_kit(&tool.subject()),
        false => tool.subject(),
    };
    let shell = tool.shell();
    match &tool.args {
        Value::Object(map) if !shell && map.len() > 1 => {
            let lines = map.iter().map(|(k, v)| match v {
                Value::String(s) if s.contains('\n') => format!("{k}:\n{s}"),
                Value::String(s) => format!("{k}: {s}"),
                _ => format!("{k}: {v}"),
            });
            lines.collect::<Vec<_>>().join("\n")
        }
        _ => subject,
    }
}

fn titled(tool: &Tool) -> bool {
    let input = told(tool);
    tool.verb().is_none()
        && !input.contains('\n')
        && input.chars().count() <= TITLED
        && !tool.output.trim().is_empty()
}

fn within(name: &str, source: &str, query: &str) -> usize {
    let fenced = !["text-", "think-", "report-"]
        .iter()
        .any(|p| name.starts_with(p));
    let inner = match (source.find('\n'), source.rfind('\n')) {
        (Some(from), Some(to)) if fenced && from < to => &source[from + 1..to],
        _ => source,
    };
    tally(inner, query)
}

fn size(item: &Item) -> usize {
    match &item.kind {
        Kind::User { text, .. }
        | Kind::Thinking(text)
        | Kind::Text(text)
        | Kind::Relay { text, .. }
        | Kind::Notice { text, .. } => text.len(),
        Kind::Tool(tool) => tool.output.len() + tool.args.to_string().len(),
        Kind::Report(report) => report.text.len(),
        Kind::Card(card) => {
            card.title.len() + card.rows.iter().map(|r| r.text.len()).sum::<usize>()
        }
        Kind::Compacted(_) | Kind::Fresh | Kind::Goal(_) => 0,
    }
}

fn count(item: &Item, query: &str) -> usize {
    match &item.kind {
        Kind::User { text, .. }
        | Kind::Thinking(text)
        | Kind::Text(text)
        | Kind::Relay { text, .. }
        | Kind::Notice { text, .. } => tally(text, query),
        Kind::Tool(tool) => tally(&told(tool), query) + tally(&tool.output, query),
        Kind::Report(report) => tally(&report.text, query),
        Kind::Card(card) => {
            tally(&card.title, query)
                + card
                    .rows
                    .iter()
                    .map(|r| tally(&r.text, query))
                    .sum::<usize>()
        }
        Kind::Compacted(_) | Kind::Fresh | Kind::Goal(_) => 0,
    }
}

fn reachable(item: &Item, steps: Steps) -> bool {
    let failed = matches!(&item.kind, Kind::Tool(tool) if tool.failed);
    failed || steps.of(item) != Some(Fold::Hidden)
}

fn shades(ink: &Ink) -> (Hsla, Hsla) {
    (ink.warn.opacity(0.22), ink.warn.opacity(0.6))
}

pub fn text(id: &ElementId, piece: usize, source: String, cx: &App) -> TextView {
    if let Some(marks) = cx.try_global::<Marks>().filter(|m| !m.query.is_empty()) {
        let name = format!("{id}/{piece}");
        let held = marks.held.get(&name);
        if held.is_none_or(|h| h.source != source) && (held.is_some() || marks.holds(&source)) {
            marks
                .wanted
                .borrow_mut()
                .insert(name.clone(), source.clone());
        }
        if let Some(held) = held {
            return TextView::new(&held.state);
        }
    }
    TextView::markdown(("piece", piece), source)
}

pub fn sought(source: &str, cx: &App) -> bool {
    cx.try_global::<Marks>()
        .is_some_and(|marks| marks.holds(source))
}

pub fn filler(cx: &mut Context<Gray>) -> impl IntoElement + use<> {
    let me = cx.weak_entity();
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let marks = cx.try_global::<Marks>();
            if marks.is_some_and(|m| !m.wanted.borrow().is_empty()) {
                window.on_next_frame(move |_, cx| {
                    let _ = me.update(cx, |this, cx| this.find_fill(cx));
                });
            }
        },
    )
    .absolute()
    .size_0()
}

fn was(turn: &Turn, i: usize) -> Was {
    Was {
        turn: turn.open,
        item: turn.items[i].open,
        whole: turn.items[i].whole,
    }
}

impl Find {
    fn total(&self) -> usize {
        self.found.iter().map(|(_, count)| count).sum()
    }

    fn here(&self) -> Option<(Place, usize)> {
        let mut left = self.at;
        for (place, count) in &self.found {
            if left < *count {
                return Some((*place, left));
            }
            left -= count;
        }
        None
    }

    pub fn state(&self) -> Value {
        json!({
            "query": self.query,
            "at": self.at,
            "total": self.total(),
            "here": self.here(),
        })
    }
}

impl Gray {
    pub fn find_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.talks[self.at].key;
        if let Some(find) = self.find.as_ref().filter(|f| f.key == key) {
            return find.input.clone().update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        if self.talks[self.at].rows.is_empty() {
            return;
        }
        self.find_drop(cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::PressEnter { shift, .. } => this.find_step(if *shift { -1 } else { 1 }, cx),
            InputEvent::Change => this.find_typed(cx),
            _ => {}
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.find = Some(Find {
            key,
            side: self.at,
            input,
            query: String::new(),
            known: HashMap::new(),
            found: Vec::new(),
            at: 0,
            reveal: false,
            opened: None,
            _sub: sub,
        });
        self.sync(cx);
        let last = self.last_find.clone();
        if let Some(input) = self.find.as_ref().map(|f| f.input.clone()) {
            input.update(cx, |input, cx| {
                input.set_value(last, window, cx);
                input.select_all(window, cx);
            });
        }
        self.find_typed(cx);
    }

    pub fn find_move(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.talks[self.at].key;
        match self.find.as_ref().is_some_and(|f| f.key == key) {
            true => self.find_step(by, cx),
            false => self.find_open(window, cx),
        }
    }

    fn find_drop(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        cx.set_global(Marks::default());
    }

    pub fn find_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.find.is_none() || self.home || self.settings.is_some() {
            return false;
        }
        self.find_drop(cx);
        self.refocus(window, cx);
        self.sync(cx);
        true
    }

    pub fn find_arrow(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) -> bool {
        let focused = self
            .find
            .as_ref()
            .is_some_and(|f| f.input.read(cx).focus_handle(cx).is_focused(window));
        if focused {
            self.find_step(by, cx);
        }
        focused
    }

    fn find_typed(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let query = find.input.read(cx).value().to_string();
        if query == find.query {
            return;
        }
        find.query = query.clone();
        find.known.clear();
        self.last_find = query.clone();
        cx.set_global(Marks {
            query: match query.trim().is_empty() {
                true => String::new(),
                false => query,
            },
            ..Marks::default()
        });
        self.find_again(cx);
        let Some(find) = &self.find else { return };
        let talk = &self.talks[find.side];
        let top = talk.list.logical_scroll_top().item_ix;
        let from = talk.rows.iter().skip(top).find_map(|row| match row {
            Row::Item(t, i) | Row::Group(t, i) => Some((*t, *i)),
            Row::Head(t) => Some((*t, 0)),
            _ => None,
        });
        let before = find
            .found
            .iter()
            .filter(|(place, _)| from.is_some_and(|from| *place < from));
        let at = before.map(|(_, count)| count).sum::<usize>();
        let at = if at < find.total() { at } else { 0 };
        self.find_go(at, cx);
    }

    pub fn find_again(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &self.find else { return };
        if self.talks[find.side].key != find.key {
            return self.find_drop(cx);
        }
        let steps = self.prefs.steps();
        let mut known = HashMap::new();
        let mut found = Vec::new();
        if let Some(conv) = self
            .known(find.key)
            .filter(|_| !find.query.trim().is_empty())
        {
            for (t, turn) in conv.turns.iter().enumerate() {
                for (i, item) in turn.items.iter().enumerate() {
                    if !reachable(item, steps) {
                        continue;
                    }
                    let (id, size) = ((turn.started + t as u64, i), size(item));
                    let hits = match find.known.get(&id) {
                        Some((old, hits)) if *old == size => *hits,
                        _ => count(item, &find.query),
                    };
                    known.insert(id, (size, hits));
                    if hits > 0 {
                        found.push(((t, i), hits));
                    }
                }
            }
        }
        if let Some(find) = &mut self.find {
            find.known = known;
            find.found = found;
            find.at = find.at.min(find.total().saturating_sub(1));
        }
    }

    pub fn find_step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(find) = &self.find else { return };
        let total = find.total();
        if total > 0 {
            let at = (find.at as isize + by).rem_euclid(total as isize) as usize;
            self.find_go(at, cx);
        }
    }

    fn find_go(&mut self, at: usize, cx: &mut Context<Self>) {
        let steps = self.prefs.steps();
        let Some(find) = &mut self.find else { return };
        find.at = at;
        find.reveal = true;
        let (key, side) = (find.key, find.side);
        let here = find.here().map(|(place, _)| place);
        let before = find.opened.take_if(|(place, ..)| Some(*place) != here);
        let mut opened = find.opened.take();
        let mut moved = before.is_some();
        let Some(conv) = self.by_key(key) else { return };
        if let Some(((t, i), was)) = before
            && let Some(old) = conv.turns.get_mut(t)
        {
            old.open = was.turn;
            if let Some(old) = old.items.get_mut(i) {
                old.open = was.item;
                old.whole = was.whole;
            }
        }
        if let Some((t, i)) = here
            && let Some(turn) = conv.turns.get_mut(t)
            && !matches!(turn.items[i].kind, Kind::User { .. } | Kind::Text(_))
        {
            moved |= opened.is_none();
            opened.get_or_insert(((t, i), was(turn, i)));
            turn.open = Some(true);
            turn.items[i].open = Some(true);
            turn.items[i].whole = true;
            let groups = turn.groups(steps);
            if let Some(group) = groups.iter().find(|g| g.contains(&i)) {
                turn.items[group[0]].spread = None;
            }
        } else if let Some((t, i)) = here {
            let row = Row::Item(t, i);
            self.sync(cx);
            if !self.talks[side].rows.contains(&row)
                && let Some(turn) = self.by_key(key).and_then(|c| c.turns.get_mut(t))
            {
                opened.get_or_insert(((t, i), was(turn, i)));
                turn.open = Some(true);
            }
        }
        if let Some(find) = &mut self.find {
            find.opened = opened;
        }
        self.sync(cx);
        if let Some((t, i)) = here {
            let talk = &self.talks[side];
            if let Some(ix) = talk.rows.iter().position(|r| *r == Row::Item(t, i)) {
                talk.list.pause_following_tail();
                let top = talk.list.logical_scroll_top().item_ix;
                let measured = (top..=ix).all(|n| talk.list.bounds_for_item(n).is_some());
                if moved || !measured {
                    talk.list.scroll_to(ListOffset {
                        item_ix: ix,
                        offset_in_item: gpui_kit::px(0.),
                    });
                } else {
                    talk.list.scroll_to_reveal_item(ix);
                }
            }
        }
        let marks = cx.global::<Marks>();
        let names: Vec<String> = marks
            .held
            .iter()
            .filter(|(name, held)| held.strong || self.find_nth(name, cx).is_some())
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.find_paint(&name, cx);
        }
        self.snapshot(cx);
        cx.notify();
    }

    pub fn find_fill(&mut self, cx: &mut Context<Self>) {
        if self.find.is_none() {
            return;
        }
        let wanted = cx.global::<Marks>().wanted.take();
        let names: Vec<String> = wanted.keys().cloned().collect();
        for (name, source) in wanted {
            let held = cx.global::<Marks>().held.get(&name);
            if let Some(state) = held.map(|h| h.state.clone()) {
                state.update(cx, |state, cx| state.set_text(&source, cx));
                if let Some(held) = cx.global_mut::<Marks>().held.get_mut(&name) {
                    held.source = source;
                }
            } else {
                let state = cx.new(|cx| TextViewState::markdown(&source, cx));
                let of = name.clone();
                let sub = cx.observe(&state, move |this, state, cx| {
                    let now = state.read(cx).rendered_text();
                    let held = cx.global::<Marks>().held.get(&of);
                    if held.is_some_and(|h| h.seen.as_ref() != Some(&now)) {
                        this.find_paint(&of, cx);
                    }
                });
                let held = Held {
                    source,
                    state,
                    seen: None,
                    strong: false,
                    _sub: sub,
                };
                cx.global_mut::<Marks>().held.insert(name.clone(), held);
            }
        }
        for name in &names {
            self.find_paint(name, cx);
        }
        if !names.is_empty() {
            cx.notify();
        }
    }

    fn find_nth(&self, name: &str, cx: &App) -> Option<usize> {
        let find = self.find.as_ref()?;
        let ((t, i), mut nth) = find.here()?;
        let conv = self.known(find.key)?;
        let session = conv.session.as_deref().unwrap_or("new");
        let (base, piece) = name.rsplit_once('/')?;
        let what = base.strip_suffix(&format!("-{session}-{t}-{i}"))?;
        if what == "output"
            && let Kind::Tool(tool) = &conv.turns.get(t)?.items.get(i)?.kind
        {
            nth = nth.checked_sub(tally(&told(tool), &find.query))?;
        }
        let marks = cx.global::<Marks>();
        for n in 0..piece.parse().ok()? {
            if let Some(held) = marks.held.get(&format!("{base}/{n}")) {
                nth = nth.checked_sub(within(base, &held.source, &find.query))?;
            }
        }
        Some(nth)
    }

    fn find_paint(&mut self, name: &str, cx: &mut Context<Self>) {
        let (rest, strong) = shades(&ink(cx));
        let now = self.find_nth(name, cx);
        let reveal = self.find.as_ref().is_some_and(|f| f.reveal);
        let marks = cx.global::<Marks>();
        let query = marks.query.clone();
        let Some(state) = marks.held.get(name).map(|h| h.state.clone()) else {
            return;
        };
        let (seen, shown, lit_here) = state.update(cx, |state, cx| {
            let text = state.rendered_text();
            let source = text.source().to_string();
            let mut found: Vec<_> = spans(&source, &query)
                .into_iter()
                .map(|span| text.range_for_source(span))
                .collect();
            if ["command-", "output-", "notice-"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                found.retain(Option::is_some);
            }
            let here = now.and_then(|nth| found.get(nth)?.clone());
            let lit = found.iter().flatten().map(|range| {
                let shade = if here.as_ref() == Some(range) {
                    strong
                } else {
                    rest
                };
                RangeHighlight::new(range.clone(), shade)
            });
            let _ = state.set_range_highlights(lit.collect::<Vec<_>>(), cx);
            let lit_here = here.is_some();
            let mut shown = false;
            if let Some(range) = here
                && reveal
            {
                shown = state.reveal_range(range, cx).is_ok();
            }
            (text, shown, lit_here)
        });
        if let Some(held) = cx.global_mut::<Marks>().held.get_mut(name) {
            held.seen = Some(seen);
            held.strong = lit_here;
        }
        if shown && let Some(find) = &mut self.find {
            find.reveal = false;
        }
    }

    pub fn find_lit(
        &self,
        side: usize,
        place: Place,
        text: &str,
        ink: &Ink,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(find) = self.find.as_ref().filter(|f| f.side == side) else {
            return Vec::new();
        };
        let (rest, strong) = shades(ink);
        let here = find.here().filter(|(at, _)| *at == place).map(|(_, n)| n);
        let lit = spans(text, &find.query).into_iter().enumerate();
        lit.map(|(n, span)| {
            let shade = if here == Some(n) { strong } else { rest };
            (span, shade_of(shade))
        })
        .collect()
    }

    pub fn find_title(
        &self,
        side: usize,
        (t, i): Place,
        text: &str,
        ink: &Ink,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let item = || {
            let conv = self.known(self.find.as_ref()?.key)?;
            conv.turns.get(t)?.items.get(i)
        };
        match item().map(|item| &item.kind) {
            Some(Kind::Tool(tool)) if titled(tool) => self.find_lit(side, (t, i), text, ink),
            _ => Vec::new(),
        }
    }

    pub fn finds(&self, side: usize) -> bool {
        self.find.as_ref().is_some_and(|f| f.side == side)
    }

    pub fn find_bar(&self, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.find.as_ref().filter(|f| f.side == side)?;
        let ink = ink(cx);
        let total = find.total();
        let said = match total {
            _ if find.query.trim().is_empty() => String::new(),
            0 => "No results".into(),
            _ => format!("{} of {total}", find.at + 1),
        };
        let button = |id: &'static str, icon, about: &'static str| {
            Button::new(id)
                .ghost()
                .size(px(26.))
                .p_0()
                .child(Icon::new(icon).size(px(15.)))
                .tooltip(about)
        };
        Some(
            h_flex()
                .absolute()
                .top(px(8.))
                .right(px(16.))
                .w(ink.size(340.))
                .max_w(relative(0.9))
                .h(ink.row(36.))
                .pr(px(5.))
                .gap(px(2.))
                .occlude()
                .rounded(ink.round)
                .border_1()
                .border_color(ink.line)
                .bg(ink.frame)
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&find.input)
                            .appearance(false)
                            .text_size(ink.size(14.))
                            .aria_label("Find"),
                    ),
                )
                .child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(said),
                )
                .child(
                    button("find-previous", GIcon::ArrowUp, "Previous")
                        .disabled(total == 0)
                        .on_click(cx.listener(|this, _, _, cx| this.find_step(-1, cx))),
                )
                .child(
                    button("find-next", GIcon::ArrowDown, "Next")
                        .disabled(total == 0)
                        .on_click(cx.listener(|this, _, _, cx| this.find_step(1, cx))),
                )
                .child(
                    button("find-close", GIcon::Close, "Close").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.find_close(window, cx);
                        },
                    )),
                )
                .into_any_element(),
        )
    }
}

fn shade_of(color: Hsla) -> HighlightStyle {
    HighlightStyle {
        background_color: Some(color),
        ..HighlightStyle::default()
    }
}

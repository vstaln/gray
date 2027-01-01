use super::*;
use crate::chat::model::{Level, Turn};

const LEAST: f32 = 160.;
const PATIENCE: Duration = Duration::from_secs(1);

fn day(at: u64) -> Option<chrono::NaiveDate> {
    let at = chrono::DateTime::from_timestamp_millis(at as i64).filter(|_| at > 0)?;
    Some(at.with_timezone(&chrono::Local).date_naive())
}

fn alone(turn: &Turn) -> Option<Vec<&str>> {
    let mut said = Vec::new();
    for item in &turn.items {
        match &item.kind {
            Kind::Text(text) => said.push(text.trim()),
            Kind::User { .. } | Kind::Relay { .. } | Kind::Card(_) | Kind::Fresh => return None,
            Kind::Notice { level, .. } if *level != Level::Info => return None,
            _ => {}
        }
    }
    (!said.is_empty() && !turn.running && !turn.broke()).then_some(said)
}

fn said_again(turns: &[Turn], t: usize) -> bool {
    let said = alone(&turns[t]);
    said.is_some() && turns.get(t + 1).is_some_and(|next| alone(next) == said)
}

pub(super) struct Hosted {
    page: String,
    chat: String,
    wide: f32,
}

impl Gray {
    fn hosted(&self) -> Option<&Hosted> {
        let hosted = self.pages.hosted.as_ref()?;
        let front = !self.home && self.settings.is_none();
        let shown = self.conv_at(0).session.as_deref() == Some(hosted.chat.as_str());
        (front && shown).then_some(hosted)
    }

    pub fn host_page(&self) -> Option<&str> {
        self.hosted().map(|hosted| hosted.page.as_str())
    }

    pub(super) fn hosted_chat(&self, page: &str) -> Option<SharedString> {
        let hosted = self.hosted().filter(|hosted| hosted.page == page)?;
        Some(hosted.chat.clone().into())
    }

    pub fn plain(&self, side: usize) -> bool {
        side == 0 && self.hosted().is_some()
    }

    pub fn trimmed(&self, side: usize, conv: &Conv, mut rows: Vec<Row>) -> Vec<Row> {
        if self.plain(side) {
            rows.retain(|row| match *row {
                Row::Head(t) | Row::Foot(t) => {
                    let turn = &conv.turns[t];
                    let broke = turn.failed || turn.interrupted;
                    matches!(row, Row::Head(_)) && (turn.running || broke)
                        || matches!(row, Row::Foot(_)) && turn.broke()
                }
                Row::Group(..) => false,
                Row::Item(t, i) => match &conv.turns[t].items[i].kind {
                    Kind::User { .. }
                    | Kind::Relay { .. }
                    | Kind::Text(_)
                    | Kind::Card(_)
                    | Kind::Fresh => true,
                    Kind::Notice { level, .. } => *level != Level::Info,
                    _ => false,
                },
            });
            rows.retain(|row| match *row {
                Row::Head(t) | Row::Group(t, _) | Row::Item(t, _) | Row::Foot(t) => {
                    !said_again(&conv.turns, t)
                }
            });
        }
        rows
    }

    pub fn dated(&self, side: usize, ix: usize) -> Option<String> {
        let of = |row: &Row| match *row {
            Row::Head(t) | Row::Group(t, _) | Row::Item(t, _) | Row::Foot(t) => t,
        };
        let rows = self.plain(side).then_some(&self.talks[side].rows)?;
        let turns = &self.conv_at(side).turns;
        let at = |ix: usize| day(turns[of(rows.get(ix)?)].started);
        let day = at(ix)?;
        let before = ix.checked_sub(1).and_then(at);
        (before != Some(day)).then(|| {
            let today = chrono::Local::now().date_naive();
            match (today - day).num_days() {
                0 => "Today".into(),
                1 => "Yesterday".into(),
                _ => day.format("%-d %B").to_string(),
            }
        })
    }

    pub fn timed(&self, side: usize, t: usize, i: usize) -> Option<String> {
        let turn = self.plain(side).then(|| &self.conv_at(side).turns[t])?;
        let first = turn
            .items
            .iter()
            .position(|item| matches!(item.kind, Kind::Text(_)));
        let at = chrono::DateTime::from_timestamp_millis(turn.started as i64)?;
        let at = at.with_timezone(&chrono::Local).format("%H:%M");
        let turns = &self.conv_at(side).turns;
        let times = 1 + (0..t).rev().take_while(|t| said_again(turns, *t)).count();
        (first == Some(i) && turn.started > 0).then(|| match times {
            1 => at.to_string(),
            _ => format!("{times} times, last {at}"),
        })
    }

    pub fn part_hosted(&mut self, page: &str) {
        if self.host_page() == Some(page) {
            self.pages.hosted = None;
        }
    }

    pub(super) fn open_beside(
        &mut self,
        page: String,
        chat: String,
        wide: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if chat.is_empty() {
            self.act(Act::Page(page.clone()), window, cx);
            return self.place_page(&page, cx);
        }
        if self.grid.many() {
            self.act(Act::Open(chat), window, cx);
            return self.place_page(&page, cx);
        }
        let beside = self.host_page() == Some(page.as_str());
        let folder = self.folder_here();
        self.pages.hosted = Some(Hosted {
            page: page.clone(),
            chat: chat.clone(),
            wide: wide.max(LEAST),
        });
        self.apart = true;
        self.act(Act::Open(chat), window, cx);
        self.apart = false;
        if self.hosted().is_some() {
            let key = self.conv_at(0).key;
            self.tabs.retain(|tab| *tab != key);
            self.pages.tucked = Some((key, folder));
            self.save_window(cx);
            self.sync(cx);
        }
        if beside || self.hosted().is_none() || !self.conv_at(0).loading {
            return self.place_page(&page, cx);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            this.update(cx, |this, cx| this.place_page(&page, cx)).ok();
        })
        .detach();
    }

    fn place_page(&mut self, page: &str, cx: &mut Context<Self>) {
        let chat = self.hosted_chat(page);
        if let Some(live) = self.pages.live.get(page) {
            let left = live.update(cx, |live, cx| live.settle(chat, cx));
            self.pages
                .left
                .extend(left.map(|left| (page.to_string(), left)));
            cx.notify();
        }
    }

    fn tucked(&self, side: usize) -> Option<&PathBuf> {
        let (key, folder) = self.pages.tucked.as_ref()?;
        let here = side == 0 && self.talks[0].key == *key && !self.tabs.contains(key);
        here.then_some(folder)
    }

    pub fn folder_here(&self) -> PathBuf {
        let folder = self.tucked(0).unwrap_or(&self.conv_at(0).cwd);
        folder.clone()
    }

    pub fn session_kept(&self, side: usize) -> Option<&str> {
        let session = self.conv_at(side).session.as_deref();
        session.filter(|_| self.tucked(side).is_none())
    }

    pub fn leave_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.tucked(0).cloned() {
            self.apart = true;
            self.show_new(0, folder, window, cx);
        }
    }

    pub fn page_hosting(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hosted = self.hosted()?;
        let (wide, page) = (gpui_kit::px(hosted.wide), hosted.page.clone());
        let live = self.page_filled(&page)?;
        if live.read(cx).waits() {
            if self.conv_at(0).loading {
                return Some(div().size_full().child(live).into_any_element());
            }
            self.place_page(&page, cx);
        }
        let chat = self.side_of_stage(0, cx);
        Some(
            div()
                .size_full()
                .flex()
                .child(div().flex_none().w(wide).h_full().child(live))
                .child(v_flex().flex_1().min_w_0().h_full().child(chat))
                .into_any_element(),
        )
    }
}

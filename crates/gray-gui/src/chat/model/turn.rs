use super::*;

impl Turn {
    pub fn new(started: u64) -> Self {
        Self {
            started,
            ..Self::default()
        }
    }

    pub fn push(&mut self, kind: Kind) {
        self.items.push(Item::new(kind));
    }

    pub fn woke(&mut self, prompt: &str) -> bool {
        let mut lines = prompt.lines().rev();
        let said = lines
            .find_map(|l| l.strip_prefix("[Wake] ").and_then(woken))
            .or_else(|| (prompt.trim() == LIMIT_PROMPT).then(|| RESET.into()));
        let Some(said) = said else {
            return false;
        };
        self.push(Kind::Notice {
            level: Level::Info,
            text: said,
        });
        true
    }

    pub fn ask(&mut self, item: &Value) {
        if item["kind"] == "user" && self.woke(&text_of(item, "text")) {
            return;
        }
        let files = files_of(&item["attachments"]);
        let text = text_of(item, "text");
        self.push(match item["kind"].as_str() {
            Some("relay") => Kind::Relay {
                from: text_of(item, "from"),
                name: crate::chat::live::name(&text_of(item, "from")),
                text,
                files,
            },
            Some("report") => Kind::Report(Report {
                name: text_of(item, "name"),
                text,
                files,
                failed: item["failed"] == true,
                event: item["event"] == true,
                summary: text_of(item, "summary"),
                took: item["elapsed_ms"].as_u64().unwrap_or_default(),
            }),
            _ => {
                let (text, listed) = unlisted(text);
                let files = if files.is_empty() { listed } else { files };
                Kind::User {
                    text: unmarked(text, files.len()),
                    files,
                }
            }
        });
    }

    fn before_calls(&self) -> usize {
        let waiting = |i: &&Item| matches!(&i.kind, Kind::Tool(t) if !t.done);
        self.items.len() - self.items.iter().rev().take_while(waiting).count()
    }

    pub fn active_sidekick(&self) -> Option<bool> {
        if !self.running || !self.confirmed {
            return None;
        }
        let mut lead_tool = false;
        for item in &self.items {
            let Kind::Tool(tool) = &item.kind else {
                continue;
            };
            if tool.done || tool.draft {
                continue;
            }
            if tool.id.starts_with("call_sk::") || tool.handoff().is_some() {
                return Some(true);
            }
            lead_tool = true;
        }
        if lead_tool {
            return Some(false);
        }
        let at = self.before_calls();
        match self.items[..at].last().map(|item| &item.kind) {
            Some(Kind::Text(_)) if !self.text_sealed => Some(false),
            Some(Kind::Thinking(_)) => Some(false),
            _ => None,
        }
    }

    pub fn seal_text(&mut self) {
        self.text_sealed = true;
    }

    pub fn say(&mut self, delta: &str) {
        let at = if self.text_sealed {
            self.items.len()
        } else {
            self.before_calls()
        };
        if !self.text_sealed
            && let Some(Kind::Text(text)) = self.items[..at].last_mut().map(|i| &mut i.kind)
        {
            text.push_str(delta);
            return;
        }
        if delta.trim().is_empty() {
            return;
        }
        self.text_sealed = false;
        let said = Kind::Text(delta.trim_start().to_string());
        self.items.insert(at, Item::new(said));
    }

    pub fn think(&mut self, delta: &str) {
        let at = self.before_calls();
        match self.items[..at].last_mut().map(|i| &mut i.kind) {
            Some(Kind::Thinking(text)) => text.push_str(delta),
            _ if delta.trim().is_empty() => {}
            _ => {
                self.text_sealed = true;
                let thought = Kind::Thinking(delta.trim_start().to_string());
                self.items.insert(at, Item::new(thought));
            }
        }
    }

    pub fn tool(&mut self, row: &Value) {
        let incoming = Tool::read(row);
        let elapsed_ms = incoming.elapsed_ms;
        let done = row["type"] == "tool_result" || row["kind"] == "tool";
        if done
            || (matches!(row["type"].as_str(), Some("tool_start" | "tool_call"))
                && matches!(self.items.last().map(|i| &i.kind), Some(Kind::Text(_))))
        {
            self.text_sealed = true;
        }
        let known = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(t) if t.id == incoming.id && !t.done => Some(t),
            _ => None,
        });
        let tool = match known {
            Some(tool) => tool,
            None => {
                self.push(Kind::Tool(incoming));
                match self.items.last_mut().map(|i| &mut i.kind) {
                    Some(Kind::Tool(tool)) => tool,
                    _ => return,
                }
            }
        };
        if !row["args"].is_null() {
            if std::mem::take(&mut tool.draft) {
                tool.tail.clear();
            }
            tool.args = args_of(&row["args"]);
            tool.deeds = tool.done_by();
        }
        if row["type"] == "tool_call" {
            tool.began = now();
        }
        if done {
            tool.tail.clear();
            tool.output = text_of(row, "output");
            tool.tidy();
            tool.images = pictures_of(&row["images"]);
            tool.exit = exit_of(&row["exit"]);
            tool.failed = (row["is_error"] == true || tool.exit.is_some())
                && !tool.output.starts_with(CANCELLED);
            let live = row["type"] == "tool_result";
            tool.seen = (live && !tool.images.is_empty()).then(Instant::now);
            tool.elapsed_ms = elapsed_ms.or_else(|| live.then(|| now().saturating_sub(tool.began)));
            tool.done = true;
        }
    }

    pub fn drafting(&mut self, row: &Value) {
        let id = text_of(row, "id");
        let tool = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(tool) if tool.id == id && !tool.done => Some(tool),
            _ => None,
        });
        let Some(tool) = tool else { return };
        let so_far = text_of(row, "args_so_far");
        if tool.name == "invoke_subagent" {
            tool.draft = true;
            tool.args = serde_json::from_str(&so_far).unwrap_or_default();
            return;
        }
        let written = [
            "command",
            "CommandLine",
            "content",
            "Content",
            "new_string",
            "new_str",
            "Replacement",
            "patch",
        ]
        .iter()
        .find_map(|key| Some((*key, partial(&so_far, key)?)));
        let mut args = serde_json::Map::new();
        for key in [
            "path",
            "Path",
            "file_path",
            "Target",
            "old_string",
            "old_str",
        ] {
            if let Some(val) = partial(&so_far, key) {
                args.insert(key.into(), val.into());
            }
        }
        tool.draft = true;
        tool.tail.clear();
        if let Some((key, text)) = written {
            let mut last: Vec<String> = text
                .lines()
                .rev()
                .take(DRAFT)
                .map(|l| l.replace('\t', "    ").chars().take(200).collect())
                .collect();
            last.reverse();
            tool.tail = last;
            args.insert(key.into(), text.into());
        }
        tool.args = args.into();
        tool.deeds = tool.done_by();
    }

    pub fn printed(&mut self, row: &Value) {
        let id = text_of(row, "id");
        let tool = self.items.iter_mut().rev().find_map(|i| match &mut i.kind {
            Kind::Tool(tool) if tool.id == id && !tool.done => Some(tool),
            _ => None,
        });
        if let Some(tool) = tool {
            if std::mem::take(&mut tool.draft) {
                tool.began = now();
            }
            let lines = row["lines"].as_array().into_iter().flatten();
            tool.tail = lines
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect();
        }
    }

    pub fn invoked_subagents(&self) -> impl Iterator<Item = &Tool> {
        self.items
            .iter()
            .rev()
            .filter_map(|item| match &item.kind {
                Kind::Tool(tool) if !tool.failed && !tool.stopped() => Some(tool),
                _ => None,
            })
            .take_while(|tool| {
                !(tool.done && tool.name == "manage_subagents" && tool.args["Action"] == "kill_all")
            })
            .filter(|tool| tool.name == "invoke_subagent" && tool.args.is_object())
    }

    pub fn busy(&self) -> impl Iterator<Item = &Tool> {
        self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) if !tool.done => Some(tool),
            _ => None,
        })
    }

    pub fn silent(&self) -> Option<u64> {
        const QUIET_MS: u64 = 10_000;
        if !self.running || self.compacting || self.busy().next().is_some() {
            return None;
        }
        let since = self.heard.max(self.started);
        let quiet = now().saturating_sub(since);
        (since > 0 && quiet >= QUIET_MS).then_some(quiet)
    }

    fn drop_drafts(&mut self) {
        self.items
            .retain(|item| !matches!(&item.kind, Kind::Tool(tool) if tool.draft && !tool.done));
    }

    pub fn finish(&mut self, ok: bool, interrupted: bool, duration: Option<u64>) {
        if !interrupted {
            self.drop_drafts();
        }
        self.running = false;
        self.interrupted = interrupted;
        self.failed = !ok && !interrupted;
        self.duration = duration;
        for item in &mut self.items {
            if let Kind::Tool(tool) = &mut item.kind {
                tool.done = true;
            }
        }
    }

    pub fn broke(&self) -> bool {
        matches!(
            self.items.last().map(|i| &i.kind),
            Some(Kind::Notice {
                level: Level::Error,
                ..
            })
        )
    }

    pub fn answer(&self) -> String {
        let after = self.work_end();
        let parts: Vec<&str> = self.items[after..]
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::Text(text) => Some(text.trim()),
                _ => None,
            })
            .collect();
        parts.join("\n\n")
    }

    fn work_end(&self) -> usize {
        self.items
            .iter()
            .rposition(Item::is_work)
            .map_or(0, |i| i + 1)
    }

    pub fn headline(&self) -> String {
        if self.running {
            let (verb, subject) = self.doing();
            return format!("{verb} {subject}").trim_end().to_string();
        }
        let verb = if self.interrupted {
            "Stopped"
        } else if self.failed {
            "Failed"
        } else if self.only_thought() {
            "Thought"
        } else {
            "Worked"
        };
        match (self.duration, verb) {
            (Some(ms), "Worked" | "Thought") => format!("{verb} for {}", took(ms)),
            (Some(ms), _) => format!("{verb} after {}", took(ms)),
            (None, _) => verb.into(),
        }
    }

    /// What the turn is doing, each step shown for at least a second.
    pub fn doing(&self) -> (String, String) {
        let now = Instant::now();
        self.steady.borrow_mut().show(self.current(), now)
    }

    /// When the line from `doing` last changed.
    pub fn relabeled(&self) -> Option<Instant> {
        self.steady.borrow().since().filter(|_| self.running)
    }

    pub fn current(&self) -> (String, String) {
        if self.compacting {
            return ("Compacting context".into(), String::new());
        }
        let mut busy = self.busy();
        if let Some(tool) = busy.next() {
            let (verb, what) = tool.doing();
            return match busy.count() {
                _ if what.is_empty() => (verb, what),
                0 => (verb, what),
                more => (verb, format!("{what} and {more} more")),
            };
        }
        match self.items.last().map(|i| &i.kind) {
            Some(Kind::Thinking(_)) => ("Thinking".into(), String::new()),
            Some(Kind::Text(_)) => ("Writing".into(), String::new()),
            _ => ("Working".into(), String::new()),
        }
    }

    pub fn last_step(&self) -> Option<&Tool> {
        self.items.iter().rev().find_map(|i| match &i.kind {
            Kind::Tool(tool) => Some(tool),
            _ => None,
        })
    }

    pub fn has_steps(&self) -> bool {
        self.items.iter().any(Item::is_work)
    }

    pub fn called(&self) -> impl Iterator<Item = String> + '_ {
        self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) => Some(tool.args.to_string()),
            _ => None,
        })
    }

    pub fn worked_in(&self, cwd: &Path) -> Vec<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let place = |path: &str| {
            let path = path.trim_matches(['"', '\'', ';', ')', '(']);
            match (path.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => cwd.join(path),
            }
        };
        let tools = self.items.iter().filter_map(|i| match &i.kind {
            Kind::Tool(tool) if !tool.failed => Some(tool),
            _ => None,
        });
        let mut found = Vec::new();
        for tool in tools {
            let name = tool.name.to_lowercase();
            if ["edit", "write", "patch"].iter().any(|w| name.contains(w)) {
                let path = tool.args["path"].as_str();
                found.extend(path.or(tool.args["file_path"].as_str()).map(place));
            }
            let Some(command) = tool.args["command"].as_str() else {
                continue;
            };
            let words: Vec<&str> = command.split_whitespace().collect();
            found.extend(
                words
                    .windows(2)
                    .filter(|w| matches!(w[0].trim_start_matches('('), "cd" | "-C" | "--cwd"))
                    .map(|w| place(w[1])),
            );
        }
        found
    }

    pub fn edits(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::Tool(tool) if !tool.failed => Some(tool),
                _ => None,
            })
            .filter(|t| {
                let name = t.name.to_lowercase();
                ["edit", "write", "patch"].iter().any(|w| name.contains(w))
            })
            .filter_map(|t| {
                t.args["path"]
                    .as_str()
                    .or_else(|| t.args["file_path"].as_str())
            })
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn changed(&self) -> usize {
        self.changed.unwrap_or_else(|| self.edits().len())
    }

    pub fn answered(&self) -> bool {
        !self.running
            && self.items[self.work_end()..]
                .iter()
                .any(|i| matches!(&i.kind, Kind::Text(text) if !text.trim().is_empty()))
    }

    pub fn prompt(&self) -> Option<String> {
        self.items.iter().find_map(|item| match &item.kind {
            Kind::User { text, files } => {
                let line = crate::view::first_line(text);
                Some(match files.len() {
                    1 if line.is_empty() => "1 file".into(),
                    n if line.is_empty() && n > 0 => format!("{n} files"),
                    _ => line,
                })
            }
            _ => None,
        })
    }

    pub fn offer(&self) -> Option<Offer> {
        let aside = |kind: &&Kind| match kind {
            Kind::Compacted(_) => true,
            Kind::Notice { level, .. } => !matches!(level, Level::Error),
            _ => false,
        };
        let mut kinds = self.items.iter().map(|item| &item.kind).enumerate().rev();
        match kinds.find(|(_, kind)| !aside(kind))? {
            (at, Kind::Text(text)) if !(self.running || self.interrupted || self.failed) => {
                offered(at, text)
            }
            _ => None,
        }
    }

    pub fn took(&self, offer: &Offer) -> bool {
        let Some(Kind::User { text, .. }) = self.items.first().map(|item| &item.kind) else {
            return false;
        };
        if let [one] = offer.questions.as_slice() {
            let said = text.trim().split("\n\n").next().unwrap_or_default();
            let picked = |choice: &String| choice == said || option_parts(choice).0 == said;
            return one.choices.iter().any(picked);
        }
        let said = format!("{text}\n");
        offer.questions.iter().enumerate().all(|(i, asked)| {
            asked.choices.iter().any(|choice| {
                let choice = option_parts(choice).0;
                said.contains(&format!("{}. {}\n{choice}\n", i + 1, asked.prompt))
            })
        })
    }

    pub fn only_thought(&self) -> bool {
        let tool = |i: &Item| matches!(i.kind, Kind::Tool(_));
        self.has_steps() && !self.items.iter().any(tool)
    }

    fn steered(&self) -> bool {
        self.items
            .iter()
            .skip_while(|i| i.asks())
            .any(|i| matches!(i.kind, Kind::User { .. }))
    }

    pub fn foldable(&self, steps: Steps) -> bool {
        !self.interrupted && self.modes(steps).any(|m| m != Fold::Hidden)
    }

    pub fn opened(&self, steps: Steps) -> bool {
        let usual = || self.failed || self.steered() || usual(&self.items, steps);
        self.foldable(steps) && self.open.unwrap_or_else(usual)
    }

    fn modes(&self, steps: Steps) -> impl Iterator<Item = Fold> + '_ {
        self.items.iter().filter_map(move |i| steps.of(i))
    }

    pub fn groups(&self, steps: Steps) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut next = true;
        for (i, item) in self.items.iter().enumerate() {
            let Some(mode) = steps.of(item) else {
                next = true;
                continue;
            };
            if mode == Fold::Hidden && !matches!(&item.kind, Kind::Tool(tool) if tool.failed) {
                continue;
            }
            match out.last_mut().filter(|_| !next) {
                Some(group) => group.push(i),
                None => out.push(vec![i]),
            }
            next = false;
        }
        out
    }

    pub fn reports(&self, i: usize) -> Vec<usize> {
        let start = i > 0 && self.items[i - 1].report().is_some();
        let run = self.items[i..].iter().take_while(|i| i.report().is_some());
        match run.count() {
            n if n > 1 && !start => (i..i + n).collect(),
            _ => Vec::new(),
        }
    }

    pub fn reported(&self, i: usize) -> bool {
        let there = |i: usize| self.items.get(i).is_some_and(|i| i.report().is_some());
        there(i) && (there(i + 1) || i > 0 && there(i - 1))
    }

    pub fn all_like(&self, i: usize, like: impl Fn(&Report) -> bool) -> bool {
        if !self.reported(i) {
            return false;
        }
        let before = (0..=i).rev();
        let first = before
            .take_while(|j| self.items[*j].report().is_some())
            .last()
            .unwrap_or(i);
        let mut run = self.reports(first).into_iter();
        run.all(|j| self.items[j].report().is_some_and(&like))
    }

    pub fn reports_said(&self, group: &[usize]) -> String {
        let all = || group.iter().filter_map(|i| self.items[*i].report());
        let stopped = all().filter(|r| r.stopped()).count();
        let failed = all().filter(|r| r.failed && !r.stopped()).count();
        let counts = [
            (group.len() - stopped - failed, "finished"),
            (failed, "failed"),
            (stopped, "stopped"),
        ];
        let said: Vec<String> = counts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, word)| match *n == group.len() {
                true => word.to_string(),
                false => format!("{n} {word}"),
            })
            .collect();
        format!("{} subagents {}", group.len(), said.join(", "))
    }

    pub fn spread(&self, group: &[usize], steps: Steps) -> bool {
        if self.items[group[0]].report().is_some() {
            let known = |i: &usize| self.items[*i].report().is_some_and(Report::stopped);
            return self.items[group[0]]
                .spread
                .unwrap_or_else(|| !group.iter().all(known));
        }
        let items = || group.iter().map(|i| &self.items[*i]);
        self.items[group[0]]
            .spread
            .unwrap_or_else(|| items().any(|i| i.open == Some(true)) || usual(items(), steps))
    }

    pub fn group(&self, i: usize, steps: Steps) -> Vec<usize> {
        let reports = self.reports(i);
        if !reports.is_empty() {
            return reports;
        }
        let groups = self.groups(steps).into_iter();
        groups.into_iter().find(|g| g[0] == i).unwrap_or_default()
    }

    /// How large the pictures of a step stand under it: 1 while the agent looks
    /// at them, then down to nothing once it has moved on.
    pub fn looking(&self, i: usize, moves: bool) -> Option<f32> {
        const AT_LEAST: Duration = Duration::from_millis(1600);
        let Kind::Tool(tool) = &self.items.get(i)?.kind else {
            return None;
        };
        let least = tool.seen? + AT_LEAST;
        let until = match self.items.get(i + 1) {
            Some(next) => next.born.map_or(least, |born| born.max(least)),
            None if self.running => return Some(1.),
            None => least,
        };
        match until.checked_duration_since(Instant::now()) {
            Some(_) => Some(1.),
            None => motion::eased(Some(until), motion::SOFT, moves).map(|along| 1. - along),
        }
    }

    /// The pictures of these steps, and those the agent looks at right now.
    pub fn pictured(
        &self,
        steps: &[usize],
        moves: bool,
    ) -> (Vec<Picture>, Option<(&[Picture], f32)>) {
        let of = |i: &usize| match &self.items[*i].kind {
            Kind::Tool(tool) => &tool.images[..],
            _ => &[],
        };
        let all = steps.iter().flat_map(of).cloned().collect();
        let looked = steps.iter().rev().filter(|i| !of(i).is_empty());
        let looked = looked
            .take(1)
            .find_map(|i| Some((of(i), self.looking(*i, moves)?)));
        (all, looked)
    }

    pub fn finished(&self, i: usize) -> bool {
        match &self.items[i].kind {
            Kind::Tool(tool) => tool.done,
            _ => !self.running || i + 1 < self.items.len(),
        }
    }

    pub fn spent(&self, group: &[usize]) -> Option<String> {
        let mut spans: Vec<(u64, u64)> = group
            .iter()
            .filter_map(|i| match &self.items[*i].kind {
                Kind::Tool(tool) if tool.done => Some((tool.began, tool.elapsed_ms?)),
                Kind::Tool(tool) if self.running && !tool.draft => {
                    Some((tool.began, now().saturating_sub(tool.began)))
                }
                _ => None,
            })
            .map(|(began, ms)| (began, began + ms))
            .collect();
        spans.sort_unstable();
        let (mut total, mut reached) = (0, 0);
        for (from, to) in spans {
            total += to.saturating_sub(from.max(reached));
            reached = reached.max(to);
        }
        (total >= 1000).then(|| took(total))
    }

    pub fn tally(&self, group: &[usize]) -> Tally {
        let mut tally = Tally::default();
        for i in group.iter().filter(|i| self.finished(**i)) {
            match &self.items[*i].kind {
                Kind::Thinking(_) => tally.thoughts += 1,
                Kind::Tool(tool) => tally.add(tool),
                _ => {}
            }
        }
        tally
    }

    pub(super) fn rows(&self, t: usize, steps: Steps, out: &mut Vec<Row>) {
        let end = self.work_end();
        let foldable = self.foldable(steps);
        let headed = !self.running && !self.interrupted && (self.failed || foldable);
        let told = self.running || !foldable || self.opened(steps);
        let groups = match told {
            true => self.groups(steps),
            false => Vec::new(),
        };
        let single = !self.running && !self.interrupted && groups.len() == 1;
        let mut groups = groups.into_iter().peekable();
        let mut head = !headed;
        let mut past = 0;
        for (i, item) in self.items.iter().enumerate() {
            let user = item.asks() || matches!(item.kind, Kind::Goal(_)) || item.resumed();
            if i < past {
                continue;
            }
            if !head && (!user || i > 0) {
                out.push(Row::Head(t));
                head = true;
            }
            if steps.of(item).is_some() {
                let Some(group) = groups.next_if(|g| g[0] == i).filter(|_| told) else {
                    continue;
                };
                let open = single || self.spread(&group, steps);
                let mut shown = group;
                shown.retain(|i| open || self.finished(*i));
                if shown.len() > 1 && !single {
                    out.push(Row::Group(t, i));
                }
                if open || shown.len() == 1 {
                    out.extend(shown.into_iter().map(|i| Row::Item(t, i)));
                }
                continue;
            }
            let reports = self.reports(i);
            if !reports.is_empty() {
                out.push(Row::Group(t, i));
                past = i + reports.len();
                if self.spread(&reports, steps) {
                    out.extend(reports.into_iter().map(|i| Row::Item(t, i)));
                }
                continue;
            }
            let shown = match &item.kind {
                Kind::User { .. }
                | Kind::Report(_)
                | Kind::Relay { .. }
                | Kind::Goal(_)
                | Kind::Card(_) => true,
                Kind::Notice { text, .. } if is_resume(text) => true,
                Kind::Notice { level, .. } if *level != Level::Info => true,
                _ => told || i >= end,
            };
            let again = item.resumed()
                && matches!(out.last(), Some(Row::Item(of, at))
                    if *of == t && self.items[*at].same_notice(item));
            if shown && !again {
                out.push(Row::Item(t, i));
            }
        }
        let noted = !self.running
            && self
                .items
                .iter()
                .all(|i| matches!(i.kind, Kind::Goal(_)) || i.resumed());
        if !noted && (!head || self.running || self.interrupted) || self.items.is_empty() {
            out.push(Row::Head(t));
        }
        if self.answered() || !self.running && (self.changed() > 0 || self.broke()) {
            out.push(Row::Foot(t));
        }
    }
}

fn usual<'a>(items: impl IntoIterator<Item = &'a Item>, steps: Steps) -> bool {
    let listed = |mode| matches!(mode, Fold::Listed | Fold::Open);
    let (mut thoughts, mut tools) = (false, false);
    for item in items {
        thoughts |= matches!(item.kind, Kind::Thinking(_));
        tools |= matches!(item.kind, Kind::Tool(_));
    }
    match tools && steps.tools != Fold::Hidden {
        true => listed(steps.tools),
        false => thoughts && listed(steps.thinking),
    }
}

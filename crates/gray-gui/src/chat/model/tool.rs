use super::*;

impl Tool {
    pub fn read(v: &Value) -> Self {
        let mut tool = Self {
            id: text_of(v, "id"),
            name: text_of(v, "name"),
            args: args_of(&v["args"]),
            output: text_of(v, "output"),
            exit: exit_of(&v["exit"]),
            failed: v["is_error"] == true && !text_of(v, "output").starts_with(CANCELLED),
            done: false,
            elapsed_ms: v["elapsed_ms"].as_u64(),
            began: v["at"].as_u64().unwrap_or_else(now),
            tail: Vec::new(),
            images: pictures_of(&v["images"]),
            seen: None,
            deeds: None,
            draft: false,
        };
        tool.deeds = tool.done_by();
        tool.tidy();
        tool
    }

    pub(super) fn tidy(&mut self) {
        let wrote = self.deeds.iter().flatten();
        let mut wrote = wrote.filter(|(verb, _)| matches!(verb, Verb::Edit | Verb::Write));
        if !self.shell()
            && self.output.starts_with("@@ -")
            && wrote.next().is_some()
            && let Some(tidy) = tidied(&self.output)
        {
            self.output = tidy;
        }
    }

    pub fn title(&self) -> String {
        let name = self.name.rsplit("__").next().unwrap_or(&self.name);
        match name {
            "bash" | "shell" => return "Run".into(),
            _ => {}
        }
        if name.is_empty() {
            return "Tool".into();
        }
        crate::chat::shell::title(name)
    }

    pub(super) fn stopped(&self) -> bool {
        self.done && self.output.starts_with(CANCELLED)
    }

    pub fn said(&self) -> &str {
        let mut output = self.output.trim_matches('\n').trim_end();
        if self.stopped() {
            output = output[CANCELLED.len()..].trim_start_matches('\n');
            if output.starts_with("exit ") {
                output = output.split_once('\n').map_or("", |(_, rest)| rest);
            }
        }
        let (first, rest) = output.split_once('\n').unwrap_or((output, ""));
        let plain = !first.contains("; skipped:") && !first.contains("(showing first");
        match !self.images.is_empty() && first.starts_with("Shown: ") && plain {
            true => rest.trim_start_matches('\n'),
            false => output,
        }
    }

    pub fn shell(&self) -> bool {
        self.title() == "Run" && !self.subject().is_empty()
    }

    pub fn handoff(&self) -> Option<shell::Handoff> {
        shell::handoff(&self.subject()).filter(|_| self.shell())
    }

    pub(super) fn done_by(&self) -> Option<Deeds> {
        let subject = self.subject();
        if subject.is_empty() {
            return None;
        }
        if self.shell() {
            return shell::deeds(&subject);
        }
        let name = self.name.rsplit("__").next().unwrap_or(&self.name);
        let line = subject.lines().next().unwrap_or_default().trim();
        let (verb, what) = match name.to_lowercase().as_str() {
            "edit" | "edit_file" | "multiedit" | "multi_edit" | "str_replace" | "apply_patch" => {
                (Verb::Edit, base(line))
            }
            "write" | "write_file" => (Verb::Write, base(line)),
            "read" | "read_file" | "view" => (Verb::View, base(line)),
            "ls" | "list" => (Verb::List, base(line)),
            "grep" | "glob" | "search" | "web_search" | "websearch" => {
                (Verb::Search, line.to_string())
            }
            "web_fetch" | "webfetch" | "fetch" => (Verb::Fetch, line.to_string()),
            _ => return None,
        };
        Some(vec![(verb, vec![what])])
    }

    pub fn code(&self) -> Option<shell::Code> {
        if self.shell() {
            return shell::code(&self.subject());
        }
        let deeds = self.done_by()?;
        let (verb, what) = deeds.into_iter().next()?;
        if !matches!(verb, Verb::Edit | Verb::Write) {
            return None;
        }
        let written = |args: &Value| {
            let mut keys = [
                "content",
                "Content",
                "new_string",
                "new_str",
                "Replacement",
                "patch",
            ]
            .iter();
            keys.find_map(|key| args[*key].as_str().map(str::to_string))
        };
        let text = written(&self.args).or_else(|| {
            let edits = self.args["edits"]
                .as_array()
                .or_else(|| self.args["Edits"].as_array())?;
            let all: Vec<String> = edits.iter().filter_map(written).collect();
            Some(all.join("\n\n"))
        });
        let name = what.concat();
        Some(shell::Code {
            language: shell::language(&name),
            name,
            text: text.filter(|text| !text.trim().is_empty())?,
        })
    }

    pub fn files(&self) -> Vec<String> {
        let deeds = self.deeds.iter().flatten();
        let kept = deeds.filter(|(verb, _)| matches!(verb, Verb::Edit | Verb::Write | Verb::View));
        kept.flat_map(|(_, what)| what.iter().cloned()).collect()
    }

    pub fn verb(&self) -> Option<Verb> {
        if self.stopped() {
            return None;
        }
        self.deeds.as_ref().map(|d| d[0].0)
    }

    pub(super) fn kinds(&self) -> u8 {
        match &self.deeds {
            Some(deeds) => deeds.iter().fold(0, |all, (verb, _)| all | verb.kind()),
            None if self.shell() => COMMANDS,
            None => OTHERS,
        }
    }

    pub fn fault(&self) -> Option<String> {
        if self.stopped() {
            return None;
        }
        let failed = self.failed.then(|| "failed".to_string());
        self.exit.clone().or(failed)
    }

    pub fn lines(&self, hidden: u8) -> Vec<(Option<Verb>, String, String)> {
        if self.stopped() {
            return vec![(None, "Stopped".into(), first_line(&self.subject()))];
        }
        let Some(deeds) = &self.deeds else {
            let about = first_line(&self.subject());
            let title = match self.title() {
                run if run == "Run" && self.done && !self.failed && self.exit.is_none() => {
                    "Ran".into()
                }
                title => title,
            };
            return vec![(None, title, about)];
        };
        let bad = self.failed || self.exit.is_some();
        let seen = deeds.iter().filter(|(verb, _)| verb.kind() & hidden == 0);
        let seen: Vec<_> = match seen.clone().next() {
            Some(_) => seen.collect(),
            None => deeds.iter().collect(),
        };
        let lines = seen.into_iter().map(|(verb, what)| {
            let named = matches!(verb, Verb::Named(_));
            let said = match (self.done, bad) {
                _ if named => what[0].as_str(),
                (false, _) => verb.now(),
                (true, true) => verb.plain(),
                (true, false) => verb.past(),
            };
            let about = shell::listed(&what[named as usize..]);
            (Some(*verb), said.to_string(), about)
        });
        lines.collect()
    }

    pub fn glimpse(&self) -> Vec<String> {
        let looked = |verb: Verb| match verb {
            Verb::View | Verb::Search | Verb::Fetch => true,
            Verb::Named(kind) => kind != OTHERS,
            _ => false,
        };
        let looks = self.deeds.iter().flatten().all(|(verb, _)| looked(*verb));
        if !self.done || self.failed || self.exit.is_some() || self.deeds.is_none() || !looks {
            return Vec::new();
        }
        let lines = self
            .said()
            .lines()
            .filter(|l| l.contains(char::is_alphanumeric) && l.trim() != "[image]");
        lines
            .take(GLIMPSE)
            .map(|l| l.replace('\t', "    ").chars().take(200).collect())
            .collect()
    }

    pub fn patched(&self) -> bool {
        self.done && !self.failed && self.output.starts_with("@@ -")
    }

    pub fn told(&self) -> String {
        if self.patched() {
            return String::new();
        }
        match &self.args {
            _ if self.shell() => shell::without_kit(&self.subject()),
            Value::Object(map) if map.len() > 1 => laid(&self.args),
            _ => self.subject(),
        }
    }

    pub fn language(&self) -> &'static str {
        if self.patched() {
            return "diff";
        }
        match self.deeds.as_deref() {
            Some([(Verb::View, what)]) if what.len() == 1 => shell::language(&what[0]),
            _ => "",
        }
    }

    pub fn doing(&self) -> (String, String) {
        if self.draft {
            let path = ["path", "file_path"]
                .iter()
                .find_map(|key| self.args[*key].as_str());
            let what = match path {
                Some(path) => base(path),
                None if self.title() == "Run" => {
                    let script = self.subject();
                    let line = script.lines().find(|l| l.contains("<<")).unwrap_or("");
                    let to = line
                        .split_once('>')
                        .map(|(_, to)| to.trim_start_matches('>'));
                    let to = to.and_then(|to| to.split_whitespace().next()).map(base);
                    to.unwrap_or("a command".into())
                }
                None => self.title(),
            };
            return ("Writing".into(), what);
        }
        if let Some(mut deeds) = self.deeds.clone() {
            deeds.sort_by_key(|(verb, _)| verb.kind() != COMMANDS);
            let (verb, what) = &deeds[0];
            let said = match verb {
                Verb::Named(_) => what[0].clone(),
                _ => verb.now().into(),
            };
            return (said, shell::summary(&deeds));
        }
        let subject = self.subject();
        let line = subject.lines().next().unwrap_or_default().trim();
        if self.title() != "Run" {
            return (self.title(), line.to_string());
        }
        match line {
            "" => ("Working".into(), String::new()),
            _ => ("Running".into(), line.to_string()),
        }
    }

    pub fn subject(&self) -> String {
        const KEYS: [&str; 11] = [
            "command",
            "CommandLine",
            "path",
            "Path",
            "file_path",
            "query",
            "pattern",
            "url",
            "prompt",
            "description",
            "name",
        ];
        match &self.args {
            Value::String(s) => s.clone(),
            Value::Object(map) => KEYS
                .iter()
                .find_map(|k| map.get(*k).and_then(Value::as_str))
                .or_else(|| map.values().find_map(Value::as_str))
                .unwrap_or_default()
                .to_string(),
            _ => String::new(),
        }
    }
}

fn laid(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            let rows = map.iter().map(|(key, value)| {
                let text = laid(value);
                let nested = matches!(value, Value::Array(_) | Value::Object(_));
                match nested || text.contains('\n') {
                    true => format!("{key}:\n{text}"),
                    false => format!("{key}: {text}"),
                }
            });
            rows.collect::<Vec<_>>().join("\n")
        }
        Value::Array(all) => {
            let gap = match all.iter().any(Value::is_object) {
                true => "\n\n",
                false => "\n",
            };
            all.iter().map(laid).collect::<Vec<_>>().join(gap)
        }
        _ => value.to_string(),
    }
}

const AROUND: usize = 3;

const COMPARED: usize = 4_000_000;

pub(crate) fn compared<'a>(old: &[&'a str], new: &[&'a str], rows: &mut Vec<(char, &'a str)>) {
    let Some(wide) = new.len().checked_add(1) else {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    };
    let Some(cells) = old.len().checked_add(1).and_then(|h| h.checked_mul(wide)) else {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    };
    if old.is_empty() || new.is_empty() || cells > COMPARED {
        rows.extend(old.iter().map(|l| ('-', *l)));
        rows.extend(new.iter().map(|l| ('+', *l)));
        return;
    }
    let mut same = vec![0u32; cells];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            same[a * wide + b] = match old[a] == new[b] {
                true => same[(a + 1) * wide + b + 1] + 1,
                false => same[(a + 1) * wide + b].max(same[a * wide + b + 1]),
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    while a < old.len() || b < new.len() {
        if a < old.len() && b < new.len() && old[a] == new[b] {
            rows.push((' ', old[a]));
            (a, b) = (a + 1, b + 1);
        } else if b == new.len()
            || a < old.len() && same[(a + 1) * wide + b] >= same[a * wide + b + 1]
        {
            rows.push(('-', old[a]));
            a += 1;
        } else {
            rows.push(('+', new[b]));
            b += 1;
        }
    }
}

fn starts(head: &str) -> Option<(usize, usize)> {
    let (_, rest) = head.split_once("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let first = |said: &str| said.split(',').next()?.parse().ok();
    Some((first(old)?, first(new)?))
}

fn tidied(output: &str) -> Option<String> {
    let mut lines = output.trim_end_matches('\n').split('\n').peekable();
    let mut out = Vec::new();
    while let Some(head) = lines.next() {
        let (mut from, mut to) = starts(head)?;
        let mut rows = Vec::new();
        let (mut old, mut new) = (Vec::new(), Vec::new());
        while let Some(line) = lines.next_if(|l| !l.starts_with("@@ -")) {
            let mark = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or_default();
            if mark != '+' && !new.is_empty() || mark == ' ' {
                compared(&old, &new, &mut rows);
                old.clear();
                new.clear();
            }
            match mark {
                '-' => old.push(text),
                '+' => new.push(text),
                ' ' => rows.push((' ', text)),
                _ => return None,
            }
        }
        compared(&old, &new, &mut rows);
        let changed: Vec<usize> = (0..rows.len()).filter(|n| rows[*n].0 != ' ').collect();
        let mut done = 0;
        for group in changed.chunk_by(|a, b| b - a <= AROUND * 2 + 1) {
            let start = group[0].saturating_sub(AROUND).max(done);
            let end = (group[group.len() - 1] + AROUND + 1).min(rows.len());
            from += rows[done..start].len();
            to += rows[done..start].len();
            let part = &rows[start..end];
            let olds = part.iter().filter(|(mark, _)| *mark != '+').count();
            let news = part.iter().filter(|(mark, _)| *mark != '-').count();
            out.push(format!("@@ -{from},{olds} +{to},{news} @@"));
            out.extend(part.iter().map(|(mark, text)| format!("{mark}{text}")));
            from += olds;
            to += news;
            done = end;
        }
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

pub fn base(path: &str) -> String {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path).to_string()
}

const ANSWERS: [&str; 3] = ["no match", "files differ", "false"];

pub(super) fn exit_of(v: &Value) -> Option<String> {
    let label = match v {
        Value::String(s) if s.starts_with("exit ") => s.clone(),
        Value::String(s) if !s.is_empty() => format!("exit {s}"),
        Value::Number(n) => format!("exit {n}"),
        _ => return None,
    };
    let answer = ANSWERS.iter().any(|a| label == format!("exit 1 ({a})"));
    (label != "exit 0" && !answer).then_some(label)
}

pub(super) const DRAFT: usize = 8;

pub(super) fn partial(json: &str, key: &str) -> Option<String> {
    let (_, rest) = json.split_once(&format!("\"{key}\""))?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => {}
                Some('u') => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                }
                Some(other) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    Some(out)
}

pub(super) fn args_of(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        _ => v.clone(),
    }
}

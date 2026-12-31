use super::*;

#[derive(Default)]
pub struct Tally {
    pub(super) thoughts: usize,
    commands: usize,
    pub(super) read: usize,
    pub(super) listed: usize,
    searches: usize,
    pub(super) edited: usize,
    fetched: usize,
    commits: usize,
    others: usize,
    pub failed: usize,
}

impl Tally {
    pub(super) fn add(&mut self, tool: &Tool) {
        self.failed += tool.failed as usize;
        let Some(deeds) = &tool.deeds else {
            match tool.shell() {
                true => self.commands += 1,
                false => self.others += 1,
            }
            return;
        };
        for (verb, what) in deeds {
            match verb {
                Verb::View => self.read += what.len(),
                Verb::List => self.listed += what.len(),
                Verb::Search => self.searches += what.len(),
                Verb::Fetch => self.fetched += what.len(),
                Verb::Edit | Verb::Write | Verb::Delete => self.edited += what.len(),
                Verb::Commit => self.commits += 1,
                Verb::Run | Verb::Wait => self.commands += 1,
                Verb::Named(SEARCHES) => self.searches += 1,
                Verb::Named(READS) => self.fetched += 1,
                Verb::Named(_) => self.others += 1,
            }
        }
    }

    pub fn parts(&self) -> Vec<(GIcon, usize, &'static str)> {
        let parts = [
            (GIcon::Effort, self.thoughts, "thought", "thoughts"),
            (GIcon::SquareTerminal, self.commands, "command", "commands"),
            (GIcon::File, self.read, "file read", "files read"),
            (GIcon::Compose, self.edited, "file edit", "file edits"),
            (GIcon::Check, self.commits, "commit", "commits"),
            (GIcon::Search, self.searches, "search", "searches"),
            (
                GIcon::ExternalLink,
                self.fetched,
                "page fetched",
                "pages fetched",
            ),
            (
                GIcon::Folder,
                self.listed,
                "folder listed",
                "folders listed",
            ),
            (GIcon::Settings, self.others, "other tool", "other tools"),
        ];
        let parts = parts.into_iter().filter(|(_, n, ..)| *n > 0);
        parts
            .map(|(icon, n, one, many)| (icon, n, if n == 1 { one } else { many }))
            .collect()
    }

    pub fn said(&self) -> String {
        let parts = self.parts().into_iter();
        let parts: Vec<String> = parts.map(|(_, n, what)| format!("{n} {what}")).collect();
        parts.join(", ")
    }
}

pub fn rows(turns: &[Turn], steps: Steps) -> Vec<Row> {
    let mut out = Vec::new();
    for (t, turn) in turns.iter().enumerate() {
        turn.rows(t, steps, &mut out);
    }
    out
}

pub fn files_of(v: &Value) -> Vec<PathBuf> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(PathBuf::from))
        .collect()
}

pub(super) fn pictures_of(v: &Value) -> Vec<Picture> {
    let sized = |path: PathBuf| {
        let (w, h) = image::image_dimensions(&path).ok()?;
        let size = (w.max(1) as f32, h.max(1) as f32);
        Some(Picture { path, size })
    };
    files_of(v).into_iter().filter_map(sized).collect()
}

pub(super) fn unlisted(text: String) -> (String, Vec<PathBuf>) {
    let Some((said, list)) = text.rsplit_once(LISTED) else {
        return (text, Vec::new());
    };
    if !said.is_empty() && !said.ends_with("\n\n") {
        return (text, Vec::new());
    }
    let picture = |line: &str| {
        let path = match line.starts_with("file://") {
            true => Url::parse(line).ok()?.to_file_path().ok()?,
            false => PathBuf::from(line),
        };
        let kind = path.extension()?.to_str()?.to_lowercase();
        (path.is_absolute() && IMAGES.contains(&kind.as_str())).then_some(path)
    };
    match list.lines().map(picture).collect::<Option<Vec<_>>>() {
        Some(files) if !files.is_empty() => (said.trim_end().to_string(), files),
        _ => (text, Vec::new()),
    }
}

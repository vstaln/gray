use super::*;

impl Tui {
    pub(crate) fn start_fresh_conversation(&mut self) {
        crate::mascot::set_mascot_shown(false);
        self.history_entries = vec![TranscriptEntry::Welcome];
        self.left_home = false;
        self.reflow_on_resize(self.last_width);
    }

    pub fn set_model(&mut self, model: String) {
        if self.model_name != model {
            self.cold_confirm_armed = None;
        }
        crate::setup::context::set_active_model(&model);
        self.model_name = model;
    }

    pub(crate) fn set_home_row(&mut self, key: String, row: Option<(String, String)>) -> bool {
        if !self.is_home() {
            return false;
        }
        match (self.home_rows.iter().position(|(k, _, _)| *k == key), row) {
            (Some(i), Some((t, a))) => {
                self.home_rows[i].1 = t;
                self.home_rows[i].2 = a;
            }
            (None, Some((t, a))) => self.home_rows.push((key, t, a)),
            (Some(i), None) => {
                self.home_rows.remove(i);
            }
            (None, None) => {}
        }
        self.home_quality_of_life = (!self.home_rows.is_empty()).then(|| {
            self.home_rows
                .iter()
                .map(|(_, t, _)| t.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
        self.home_actions = self.home_rows.iter().map(|(_, _, a)| a.clone()).collect();
        true
    }

    pub fn set_plugin_stats(&mut self, stats: Option<String>) {
        self.plugin_stats = stats;
    }

    pub fn set_home_update(&mut self, notice: Option<String>) {
        self.home_update = notice;
    }

    pub(crate) fn is_home(&self) -> bool {
        if self.left_home {
            return false;
        }
        let entries = &self.history_entries;
        entries.iter().enumerate().all(|(i, e)| match e {
            TranscriptEntry::Welcome
            | TranscriptEntry::Gap(_)
            | TranscriptEntry::Mascot
            | TranscriptEntry::StyledLines { .. } => true,
            TranscriptEntry::UserPrompt(text, _) => {
                text.starts_with('/')
                    && entries[i + 1..]
                        .iter()
                        .all(|later| matches!(later, TranscriptEntry::Gap(_)))
            }
            TranscriptEntry::ToolBox { .. }
            | TranscriptEntry::ToolBoxLines { .. }
            | TranscriptEntry::ThinkingRun(_) => false,
        })
    }

    pub fn set_model_label(&mut self, label: Option<String>) {
        self.model_label = label;
    }

    pub fn set_model_label_parts(&mut self, parts: Option<Vec<(String, Option<usize>)>>) {
        self.model_label_parts = parts;
    }

    pub fn set_cwd(&mut self, cwd: String) {
        self.cwd = cwd;
    }

    pub fn set_thinking_effort(&mut self, effort: String) {
        self.thinking_effort = effort;
    }

    pub(crate) fn set_hint(&mut self, text: &str) {
        self.set_hint_for(text, HINT_TTL);
    }

    pub(crate) fn set_hint_for(&mut self, text: &str, ttl: Duration) {
        self.hint = Some((Instant::now() + ttl, text.to_string()));
        self.hint_line = None;
    }

    pub(crate) fn home_toast(&mut self, line: Line<'static>) -> bool {
        if !self.is_home() || self.intro_started.is_some() {
            return false;
        }
        let (_, col_w) = home_column(self.last_width as usize);
        if line.width() + 1 > col_w {
            return false;
        }
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        self.hint = Some((Instant::now() + HINT_TTL, text));
        self.hint_line = Some(line);
        let _ = self.draw();
        true
    }

    pub(crate) fn hint_active(&self) -> Option<&str> {
        match &self.hint {
            Some((until, text)) if Instant::now() < *until => Some(text.as_str()),
            _ => None,
        }
    }

    pub(crate) fn hint_expired(&self) -> bool {
        self.hint.is_some() && self.hint_active().is_none()
    }
}

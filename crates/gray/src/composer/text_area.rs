use std::ops::Range;

#[derive(Debug, Clone)]
pub(crate) struct TextElement {
    pub(crate) range: Range<usize>,
}

#[derive(Debug, Clone)]
struct Snapshot {
    text: String,
    cursor: usize,
    elements: Vec<TextElement>,
}

const UNDO_LIMIT: usize = 200;

#[derive(Debug)]
pub(crate) struct TextArea {
    text: String,
    cursor: usize,
    elements: Vec<TextElement>,
    preferred_col: Option<usize>,
    undo: Vec<Snapshot>,
    typing: bool,
}

impl TextArea {
    pub(crate) fn new() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            elements: Vec::new(),
            preferred_col: None,
            undo: Vec::new(),
            typing: false,
        }
    }
    fn record(&mut self, typed_char: bool) {
        if typed_char && self.typing {
            return;
        }
        self.typing = typed_char;
        if self.undo.len() >= UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            elements: self.elements.clone(),
        });
    }
    pub(crate) fn undo(&mut self) -> bool {
        self.typing = false;
        let Some(snap) = self.undo.pop() else {
            return false;
        };
        self.text = snap.text;
        self.cursor = snap.cursor.min(self.text.len());
        self.cursor = self.clamp_to_boundary(self.cursor);
        self.elements = snap.elements;
        self.preferred_col = None;
        true
    }
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }
    pub(crate) fn set_text(&mut self, s: &str) {
        self.text = s.to_string();
        self.cursor = self.cursor.min(self.text.len());
        self.cursor = self.clamp_to_boundary(self.cursor);
        self.elements.clear();
        self.preferred_col = None;
        self.undo.clear();
        self.typing = false;
    }
    pub(crate) fn clamp_to_boundary(&self, pos: usize) -> usize {
        let mut p = pos.min(self.text.len());
        while p < self.text.len() && !self.text.is_char_boundary(p) {
            p += 1;
        }
        p
    }
    pub(crate) fn next_boundary(&self, pos: usize) -> usize {
        for el in &self.elements {
            if pos >= el.range.start && pos < el.range.end {
                return el.range.end;
            }
        }
        if pos >= self.text.len() {
            return self.text.len();
        }
        let mut n = pos + 1;
        while n < self.text.len() && !self.text.is_char_boundary(n) {
            n += 1;
        }

        for el in &self.elements {
            if n > el.range.start && n < el.range.end {
                return el.range.end;
            }
        }
        n.min(self.text.len())
    }
    pub(crate) fn prev_boundary(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        for el in &self.elements {
            if pos > el.range.start && pos <= el.range.end {
                return el.range.start;
            }
        }
        let mut n = pos - 1;
        while n > 0 && !self.text.is_char_boundary(n) {
            n -= 1;
        }
        for el in &self.elements {
            if n > el.range.start && n < el.range.end {
                return el.range.start;
            }
        }
        n
    }
    pub(crate) fn insert_str(&mut self, s: &str) {
        self.record(s.chars().count() == 1);
        let pos = self.clamp_to_boundary(self.cursor.min(self.text.len()));
        self.text.insert_str(pos, s);
        if pos <= self.cursor {
            self.cursor += s.len();
        }
        self.shift_elements(pos, 0, s.len());
        self.preferred_col = None;
    }
    pub(crate) fn insert_element(&mut self, placeholder: &str) {
        let start = self.cursor;
        self.insert_str(placeholder);
        self.mark_element(start..start + placeholder.len());
        self.preferred_col = None;
    }
    pub(crate) fn mark_element(&mut self, range: Range<usize>) {
        self.elements.push(TextElement { range });
        self.elements.sort_by_key(|e| e.range.start);
    }
    pub(crate) fn shift_elements(&mut self, pos: usize, removed: usize, inserted: usize) {
        let diff = inserted as isize - removed as isize;
        if removed > 0 {
            self.elements
                .retain(|el| el.range.end <= pos || el.range.start >= pos + removed);
        }
        for el in &mut self.elements {
            if el.range.start >= pos + removed {
                el.range.start = ((el.range.start as isize) + diff) as usize;
                el.range.end = ((el.range.end as isize) + diff) as usize;
            } else if el.range.end > pos {
            }
        }
    }
    pub(crate) fn delete_backward(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let target = self.prev_boundary(self.cursor);
        self.replace_range(target..self.cursor, "");
    }
    pub(crate) fn delete_forward(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let target = self.next_boundary(self.cursor);
        self.replace_range(self.cursor..target, "");
    }
    pub(crate) fn prev_word_boundary(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        for el in &self.elements {
            if pos > el.range.start && pos <= el.range.end {
                return el.range.start;
            }
        }
        let text_before = &self.text[..pos];
        let mut chars = text_before.char_indices().rev().peekable();
        while let Some(&(_, ch)) = chars.peek() {
            if ch.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        if let Some(&(_, first_ch)) = chars.peek() {
            let is_word_char = first_ch.is_alphanumeric() || first_ch == '_';
            while let Some(&(idx, ch)) = chars.peek() {
                if !ch.is_whitespace() && ((ch.is_alphanumeric() || ch == '_') == is_word_char) {
                    chars.next();
                } else {
                    return idx + ch.len_utf8();
                }
            }
        }
        0
    }
    pub(crate) fn next_word_boundary(&self, pos: usize) -> usize {
        if pos >= self.text.len() {
            return self.text.len();
        }
        for el in &self.elements {
            if pos >= el.range.start && pos < el.range.end {
                return el.range.end;
            }
        }
        let text_after = &self.text[pos..];
        let mut chars = text_after.char_indices().peekable();
        while let Some(&(_, ch)) = chars.peek() {
            if ch.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        if let Some(&(_, first_ch)) = chars.peek() {
            let is_word_char = first_ch.is_alphanumeric() || first_ch == '_';
            while let Some(&(idx, ch)) = chars.peek() {
                if !ch.is_whitespace() && ((ch.is_alphanumeric() || ch == '_') == is_word_char) {
                    chars.next();
                } else {
                    return pos + idx;
                }
            }
        }
        self.text.len()
    }
    pub(crate) fn delete_word_backward(&mut self) {
        let target = self.prev_word_boundary(self.cursor);
        if target < self.cursor {
            self.replace_range(target..self.cursor, "");
        }
    }
    pub(crate) fn delete_word_forward(&mut self) {
        let target = self.next_word_boundary(self.cursor);
        if target > self.cursor {
            self.replace_range(self.cursor..target, "");
        }
    }
    pub(crate) fn move_word_left(&mut self) {
        let target = self.prev_word_boundary(self.cursor);
        self.set_cursor(target);
    }
    pub(crate) fn move_word_right(&mut self) {
        let target = self.next_word_boundary(self.cursor);
        self.set_cursor(target);
    }
    pub(crate) fn replace_range(&mut self, range: Range<usize>, s: &str) {
        self.record(false);
        let start = range.start.min(self.text.len());
        let end = range.end.min(self.text.len());
        let removed = end - start;
        self.text.replace_range(start..end, s);
        if self.cursor < start {
        } else if self.cursor <= end {
            self.cursor = start + s.len();
        } else {
            self.cursor = ((self.cursor as isize) + s.len() as isize - removed as isize) as usize;
        }
        self.cursor = self.cursor.min(self.text.len());
        self.cursor = self.clamp_to_boundary(self.cursor);
        self.shift_elements(start, removed, s.len());
        self.preferred_col = None;
    }
    pub(crate) fn set_cursor(&mut self, pos: usize) {
        self.typing = false;
        self.cursor = self.clamp_to_boundary(pos.min(self.text.len()));

        for el in &self.elements {
            if self.cursor > el.range.start && self.cursor < el.range.end {
                self.cursor = el.range.end;
                break;
            }
        }
        self.preferred_col = None;
    }
    pub(crate) fn move_left(&mut self) {
        self.typing = false;
        self.cursor = self.prev_boundary(self.cursor);
        self.preferred_col = None;
    }
    pub(crate) fn move_right(&mut self) {
        self.typing = false;
        self.cursor = self.next_boundary(self.cursor);
        self.preferred_col = None;
    }

    pub(crate) fn preferred_col(&self) -> Option<usize> {
        self.preferred_col
    }
    pub(crate) fn move_to_row_pos(&mut self, pos: usize, col: usize, down: bool) {
        self.typing = false;
        let mut pos = self.clamp_to_boundary(pos);
        if down {
            pos = pos.max(self.next_boundary(self.cursor));
        }
        for el in &self.elements {
            if pos > el.range.start && pos < el.range.end {
                pos = if down { el.range.end } else { el.range.start };
                break;
            }
        }
        self.cursor = pos;
        self.preferred_col = Some(col);
    }
    pub(crate) fn move_to_end(&mut self) {
        self.typing = false;
        self.cursor = self.text.len();
        self.preferred_col = None;
    }
}

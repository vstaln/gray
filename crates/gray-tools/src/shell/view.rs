use std::path::Path;
use std::time::Duration;

use super::contract::{ExitReport, VIEW_HEAD_FRACTION, View};

pub fn fmt_num(mut n: usize) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut groups: Vec<String> = Vec::new();
    while n > 0 {
        groups.push(format!("{:03}", n % 1000));
        n /= 1000;
    }
    let mut out = groups.pop().unwrap().trim_start_matches('0').to_string();
    if out.is_empty() {
        out = "0".to_string();
    }
    while let Some(g) = groups.pop() {
        out.push(',');
        out.push_str(&g);
    }
    out
}

pub fn format_elapsed(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 1 {
        format!("{}ms", d.as_millis())
    } else if secs < 10 {
        format!("{:.1}s", d.as_secs_f64())
    } else if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn sanitize(log: &[u8]) -> String {
    let filtered: Vec<u8> = log
        .iter()
        .filter(|&&b| b == 0x09 || b == 0x0A || b == 0x0D || b == 0x1B || b >= 0x20)
        .copied()
        .collect();
    strip_ansi(&String::from_utf8_lossy(&filtered))
        .replace("\r\n", "\n")
        .split('\n')
        .map(|line| line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

const BINARY_SAMPLE: usize = 8192;
const BINARY_MIN_BYTES: u64 = 1024;

fn looks_binary(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return false;
    }
    let control = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, 0x09 | 0x0A | 0x0D | 0x1B))
        .count();
    if control * 20 >= sample.len() {
        return true;
    }
    sample.contains(&0)
        && std::str::from_utf8(sample)
            .err()
            .is_some_and(|e| e.error_len().is_some())
}

pub fn shell_path(path: &Path) -> String {
    let raw = path.display().to_string();
    if cfg!(windows) {
        raw.replace('\\', "/")
    } else {
        raw
    }
}

pub fn binary_notice(
    head: &[u8],
    tail: &[u8],
    total_bytes: u64,
    total_lines: usize,
    log_path: &Path,
) -> Option<View> {
    if total_bytes < BINARY_MIN_BYTES {
        return None;
    }
    let mut sample = head[..head.len().min(BINARY_SAMPLE)].to_vec();
    sample.extend_from_slice(&tail[tail.len().saturating_sub(BINARY_SAMPLE)..]);
    if !looks_binary(&sample) {
        return None;
    }
    Some(View {
        body: format!(
            "[binary output, {} bytes suppressed; raw bytes in {}. To view an image, run `cat <path>` as the whole command]",
            fmt_num(total_bytes as usize),
            shell_path(log_path),
        ),
        shown_lines: (0, 0),
        omitted_lines: 0,
        omitted_bytes: 0,
        omitted_range: None,
        total_lines,
        has_cr: false,
        head_inside: false,
        tail_inside: false,
    })
}

fn count_lines(s: &str) -> usize {
    if s.is_empty() {
        return 0;
    }
    let nl = s.bytes().filter(|&b| b == b'\n').count();
    if s.ends_with('\n') { nl } else { nl + 1 }
}

fn take_head(s: &str, byte_budget: usize, line_budget: usize) -> (String, bool) {
    if s.is_empty() || byte_budget == 0 || line_budget == 0 {
        return (String::new(), false);
    }
    let raw = s.floor_char_boundary(byte_budget.min(s.len()));
    let mut end = raw;
    if raw < s.len()
        && let Some(nl) = s[..raw].rfind('\n')
        && nl >= byte_budget / 2
    {
        end = nl;
    }

    let mut head = s[..end].trim_end_matches('\n').to_string();
    if count_lines(&head) > line_budget {
        let keep: Vec<&str> = head.lines().take(line_budget).collect();
        head = keep.join("\n");
        return (head, false);
    }
    let inside = end > 0
        && end < s.len()
        && s.as_bytes()[end] != b'\n'
        && s.as_bytes()[end - 1] != b'\n'
        && !head.is_empty();
    (head, inside)
}

fn take_tail(s: &str, byte_budget: usize, line_budget: usize) -> (String, bool) {
    if s.is_empty() || byte_budget == 0 || line_budget == 0 {
        return (String::new(), false);
    }
    let raw = s.ceil_char_boundary(s.len().saturating_sub(byte_budget));
    let mut start = raw;
    if raw > 0
        && raw < s.len()
        && let Some(nl) = s[raw..].find('\n')
    {
        let after = raw + nl + 1;
        if after < s.len() && s.len() - after >= byte_budget / 2 {
            start = after;
        }
    }
    let mut tail = s[start..].trim_start_matches('\n').to_string();

    tail = tail.trim_end_matches('\n').to_string();
    if count_lines(&tail) > line_budget {
        let lines: Vec<&str> = tail.lines().collect();
        let n = lines.len();
        tail = lines[n - line_budget..].join("\n");
        return (tail, false);
    }
    let lead = s[start..].len() - s[start..].trim_start_matches('\n').len();
    let tail_start = start + lead;
    let inside = !tail.is_empty() && tail_start > 0 && s.as_bytes()[tail_start - 1] != b'\n';
    (tail, inside)
}

fn raw_line_start(log: &[u8], line: usize) -> usize {
    if line <= 1 {
        return 0;
    }
    log.iter()
        .enumerate()
        .filter(|&(_, b)| *b == b'\n')
        .nth(line - 2)
        .map_or(log.len(), |(i, _)| i + 1)
}

fn sanitized_line_start(s: &str, line: usize) -> usize {
    if line <= 1 {
        return 0;
    }
    s.bytes()
        .enumerate()
        .filter(|&(_, b)| b == b'\n')
        .nth(line - 2)
        .map_or(s.len(), |(i, _)| i + 1)
}

fn raw_offset_in_line(log: &[u8], s: &str, line: usize, within: usize) -> usize {
    let raw_start = raw_line_start(log, line);
    let san_start = sanitized_line_start(s, line);
    let raw = &log[raw_start..];
    let san = &s.as_bytes()[san_start..];
    let raw_len = raw.iter().position(|&b| b == b'\n').unwrap_or(raw.len());
    let san_len = san.iter().position(|&b| b == b'\n').unwrap_or(san.len());
    let raw = &raw[..raw_len];
    if raw == &san[..san_len] {
        return raw_start + within.min(raw_len);
    }
    let shown = raw.trim_ascii_end();
    let base = shown.iter().rposition(|&b| b == b'\r').map_or(0, |i| i + 1);
    let (mut low, mut high) = (base, raw_len);
    while low < high {
        let mid = low + (high - low) / 2;
        if sanitize(&raw[base..mid]).len() < within {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    raw_start + low
}

pub fn middle_out(log: &[u8], budget_bytes: usize, budget_lines: usize, base_offset: u64) -> View {
    let s = sanitize(log);
    let total_lines = count_lines(&s);

    let has_cr = log.contains(&b'\r');
    if s.len() <= budget_bytes && total_lines <= budget_lines {
        return View {
            body: s,
            shown_lines: (total_lines, 0),
            omitted_lines: 0,
            omitted_bytes: 0,
            omitted_range: None,
            total_lines,
            has_cr,
            head_inside: false,
            tail_inside: false,
        };
    }
    let head_byte_budget = (budget_bytes as f32 * VIEW_HEAD_FRACTION).floor() as usize;
    let tail_byte_budget = budget_bytes.saturating_sub(head_byte_budget);
    let head_line_budget = (budget_lines as f32 * VIEW_HEAD_FRACTION).floor() as usize;
    let tail_line_budget = budget_lines - head_line_budget;
    let (head, head_inside) = take_head(&s, head_byte_budget, head_line_budget);
    let (tail, tail_inside) = take_tail(&s, tail_byte_budget, tail_line_budget);
    let (head_lines, tail_lines) = (count_lines(&head), count_lines(&tail));
    let omitted_lines = total_lines.saturating_sub(head_lines + tail_lines);
    let omitted_bytes = s.len().saturating_sub(head.len() + tail.len());
    let first_line = if head_inside {
        head_lines
    } else {
        head_lines + 1
    };
    let last_line = if tail_inside {
        total_lines.saturating_sub(tail_lines) + 1
    } else {
        total_lines.saturating_sub(tail_lines)
    };
    let start = if head_inside {
        let within = head.len() - head.rfind('\n').map_or(0, |i| i + 1);
        raw_offset_in_line(log, &s, first_line, within)
    } else {
        raw_line_start(log, first_line).saturating_sub(usize::from(first_line > 1))
    };
    let end = raw_line_start(log, last_line + 1);
    let omitted_range = Some((base_offset + start as u64, base_offset + end as u64));
    View {
        body: format!("{}\n{{{{MARKER}}}}\n{}", head, tail),
        shown_lines: (head_lines, tail_lines),
        omitted_lines,
        omitted_bytes,
        omitted_range,
        total_lines,
        has_cr,
        head_inside,
        tail_inside,
    }
}

pub fn squeeze(body: &str) -> String {
    collapse_repeats(&strip_ansi(body))
}

const REPEAT_RUN_MIN: usize = 3;

pub fn strip_ansi(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        // An escape can end mid-character (ESC then a multibyte char); drop
        // the rest of that character rather than slicing inside it.
        if !s.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if bytes[i] != 0x1b {
            let start = i;
            i += 1;
            while i < bytes.len() && !s.is_char_boundary(i) {
                i += 1;
            }
            out.push_str(&s[start..i]);
            continue;
        }

        if bytes.get(i + 1) == Some(&b']') {
            i += 2;
            while i < bytes.len() {
                if bytes[i] == 0x07 {
                    i += 1;
                    break;
                }
                if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }

        if bytes.get(i + 1) == Some(&b'[') {
            i += 2;
            while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                i += 1;
            }
            i += usize::from(i < bytes.len());
            continue;
        }

        i += 1;
        while i < bytes.len() && (0x20..=0x2f).contains(&bytes[i]) {
            i += 1;
        }
        i += usize::from(i < bytes.len());
    }
    out
}

fn collapse_repeats(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut lines = s.lines().peekable();
    while let Some(line) = lines.next() {
        let mut run = 1;
        while lines.peek() == Some(&line) {
            lines.next();
            run += 1;
        }
        if run < REPEAT_RUN_MIN {
            for _ in 0..run {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }
        out.push_str(line);
        out.push_str(&format!(" [… \u{d7} {} more]", run - 1));
        out.push('\n');
    }
    out
}

pub fn resume_hint(view: &View) -> String {
    let Some((a, b)) = view.omitted_range else {
        return String::new();
    };
    if view.omitted_lines == 0 && view.omitted_bytes == 0 {
        return String::new();
    }
    if view.head_inside || view.tail_inside {
        let first = if view.head_inside {
            view.shown_lines.0
        } else {
            view.shown_lines.0 + 1
        };
        let last = if view.tail_inside {
            view.total_lines.saturating_sub(view.shown_lines.1) + 1
        } else {
            view.total_lines.saturating_sub(view.shown_lines.1)
        };
        let size = gray_core::spill::fmt_bytes(view.omitted_bytes);
        if first == last {
            return format!(
                "[\u{2026} {size} omitted inside line {first} of {} \u{2026}]",
                view.total_lines
            );
        }
        return format!(
            "[\u{2026} lines {first}-{last} of {} partly omitted ({size}) \u{2026}]",
            view.total_lines
        );
    }

    if view.omitted_lines == 0 {
        return format!(
            "[\u{2026} bytes {}\u{2013}{} omitted]",
            fmt_num(a as usize),
            fmt_num(b as usize)
        );
    }
    let first = view.shown_lines.0 + 1;
    let last = view.shown_lines.0 + view.omitted_lines;
    format!(
        "[\u{2026} lines {}\u{2013}{} of {} omitted]",
        fmt_num(first),
        fmt_num(last),
        fmt_num(view.total_lines),
    )
}

pub fn header(report: &ExitReport, view: Option<&View>) -> String {
    let mut parts = Vec::new();
    if let Some(note) = &report.note {
        parts.push(note.clone());
    } else if report.code != 0 {
        parts.push(report.label.clone());
    }
    if view.is_some_and(|v| v.has_cr) {
        parts.push("CR folded for display".to_string());
    }
    if view.is_none_or(|v| v.body.trim().is_empty()) {
        parts.push("no output".to_string());
    }
    parts.join(" \u{00b7} ")
}

#[cfg(test)]
mod strip_ansi_tests {
    #[test]
    fn escape_before_multibyte_char_does_not_panic() {
        assert_eq!(super::strip_ansi("a\x1b\u{25c6}b"), "ab");
        assert_eq!(super::strip_ansi("\x1b[1m\u{25c6}\x1b[0m"), "\u{25c6}");
    }
}

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use regex_lite::Regex;

pub struct Part {
    pub name: Option<String>,
    pub attached: bool,
    pub kind: String,
    charset: Option<String>,
    body: Vec<u8>,
}

fn split_head(raw: &[u8]) -> (&[u8], &[u8]) {
    let mut at = 0;
    for row in raw.split_inclusive(|b| *b == b'\n') {
        if row.trim_ascii().is_empty() {
            return (&raw[..at], &raw[at + row.len()..]);
        }
        at += row.len();
    }
    (raw, &[])
}

pub fn heads(raw: &[u8]) -> Vec<(String, String)> {
    let raw = match std::str::from_utf8(raw) {
        Ok(text) => text.to_string(),
        Err(_) => WINDOWS_1252.decode(raw).0.into_owned(),
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for row in raw.lines() {
        if row.starts_with([' ', '\t']) {
            if let Some((_, value)) = out.last_mut() {
                value.push(' ');
                value.push_str(row.trim());
            }
        } else if let Some((name, value)) = row.split_once(':') {
            out.push((name.trim().to_lowercase(), value.trim().into()));
        }
    }
    out
}

pub fn head<'a>(heads: &'a [(String, String)], name: &str) -> &'a str {
    heads
        .iter()
        .find(|(one, _)| one == name)
        .map_or("", |(_, value)| value)
}

fn decode(body: &[u8], charset: Option<&str>) -> String {
    let named = charset.and_then(|name| Encoding::for_label(name.trim().as_bytes()));
    named.unwrap_or(UTF_8).decode(body).0.into_owned()
}

fn base64(text: &[u8]) -> Vec<u8> {
    let (mut out, mut bits, mut held) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
    for b in text {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    out
}

fn percents(text: &[u8], sign: u8) -> Vec<u8> {
    let (mut out, mut at) = (Vec::with_capacity(text.len()), 0);
    while at < text.len() {
        let code = text
            .get(at + 1..at + 3)
            .and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) if text[at] == sign => {
                out.push(byte);
                at += 3;
            }
            _ => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

fn quoted_printable(text: &[u8]) -> Vec<u8> {
    let mut joined = Vec::with_capacity(text.len());
    for row in text.split_inclusive(|b| *b == b'\n') {
        match row.trim_ascii_end().strip_suffix(b"=") {
            Some(start) => joined.extend_from_slice(start),
            None => joined.extend_from_slice(row),
        }
    }
    percents(&joined, b'=')
}

pub fn words(value: &str) -> String {
    let coded = Regex::new(r"=\?([^?*]+)(?:\*[^?]*)?\?([BbQq])\?([^?]*)\?=").unwrap();
    let (mut out, mut at) = (String::new(), 0);
    let mut held: Option<(String, Vec<u8>)> = None;
    let flush = |out: &mut String, held: &mut Option<(String, Vec<u8>)>| {
        if let Some((charset, bytes)) = held.take() {
            out.push_str(&decode(&bytes, Some(&charset)));
        }
    };
    for found in coded.captures_iter(value) {
        let whole = found.get(0).unwrap();
        let between = &value[at..whole.start()];
        if held.is_none() || !between.trim().is_empty() {
            flush(&mut out, &mut held);
            out.push_str(between);
        }
        let bytes = match &found[2] {
            "B" | "b" => base64(found[3].as_bytes()),
            _ => percents(found[3].replace('_', " ").as_bytes(), b'='),
        };
        let charset = found[1].to_lowercase();
        match &mut held {
            Some((old, more)) if *old == charset => more.extend(bytes),
            _ => {
                flush(&mut out, &mut held);
                held = Some((charset, bytes));
            }
        }
        at = whole.end();
    }
    flush(&mut out, &mut held);
    out.push_str(&value[at..]);
    out
}

fn option(value: &str, name: &str) -> Option<String> {
    let each = Regex::new(r#";\s*([\w-]+)(\*\d+)?(\*)?\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^;\s]*))"#);
    let (mut bytes, mut charset, mut coded) = (Vec::new(), None, false);
    for found in each.unwrap().captures_iter(value) {
        if !found[1].eq_ignore_ascii_case(name) {
            continue;
        }
        let said = found
            .get(4)
            .or(found.get(5))
            .map_or("", |said| said.as_str());
        if found.get(3).is_none() {
            bytes.extend(
                said.replace("\\\"", "\"")
                    .replace("\\\\", "\\")
                    .into_bytes(),
            );
            continue;
        }
        let mut said = said;
        if !coded && let [set, _, rest] = said.splitn(3, '\'').collect::<Vec<_>>()[..] {
            (charset, said) = (Some(set.to_string()), rest);
        }
        coded = true;
        bytes.extend(percents(said.as_bytes(), b'%'));
    }
    (!bytes.is_empty()).then(|| words(&decode(&bytes, charset.as_deref())))
}

pub fn parts(raw: &[u8]) -> Vec<Part> {
    let mut out = Vec::new();
    walk(raw, 0, &mut out);
    out
}

fn walk(raw: &[u8], deep: usize, out: &mut Vec<Part>) {
    let (top, body) = split_head(raw);
    let heads = heads(top);
    let content = head(&heads, "content-type");
    let kind = content
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if out.len() >= 200 || deep > 20 {
        return;
    }
    if kind == "message/rfc822" {
        return walk(body, deep + 1, out);
    }
    if kind.starts_with("multipart/")
        && let Some(boundary) = option(content, "boundary")
    {
        let (start, end) = (format!("--{boundary}"), format!("--{boundary}--"));
        let (mut from, mut at) = (None, 0);
        for row in body.split_inclusive(|b| *b == b'\n') {
            let text = row.trim_ascii_end();
            if text == start.as_bytes() || text == end.as_bytes() {
                if let Some(from) = from {
                    walk(&body[from..at], deep + 1, out);
                }
                from = (text == start.as_bytes()).then_some(at + row.len());
            }
            at += row.len();
        }
        if let Some(from) = from {
            walk(&body[from..], deep + 1, out);
        }
        return;
    }
    let placed = head(&heads, "content-disposition");
    let coding = head(&heads, "content-transfer-encoding").to_lowercase();
    out.push(Part {
        name: option(placed, "filename").or_else(|| option(content, "name")),
        attached: placed.to_lowercase().starts_with("attachment"),
        kind: if kind.contains('/') {
            kind
        } else {
            "text/plain".into()
        },
        charset: option(content, "charset"),
        body: match coding.as_str() {
            "base64" => base64(body),
            "quoted-printable" => quoted_printable(body),
            _ => body.into(),
        },
    });
}

impl Part {
    pub fn text(&self) -> String {
        decode(&self.body, self.charset.as_deref())
    }
}

pub fn top(raw: &[u8]) -> Vec<(String, String)> {
    heads(split_head(raw).0)
}

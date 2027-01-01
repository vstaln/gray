use std::collections::HashSet;
use std::time::Duration;

use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::run::Trouble;
use crate::text::{line, quote};

const MOST_BYTES: u64 = 4_000_000;

#[derive(Serialize, Deserialize)]
pub struct Page {
    pub near: String,
    pub seen: Seen,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Seen {
    Feed(Vec<String>),
    Lines(Vec<String>),
}

pub enum Now {
    Feed(Vec<Entry>),
    Lines(Vec<String>),
}

pub struct Entry {
    id: String,
    text: String,
}

pub fn hash(text: &str) -> String {
    let sum = Sha256::digest(text);
    sum[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fetch(url: &str) -> Result<(Vec<u8>, Option<String>), Trouble> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent("gray-watch/0.1 (+https://github.com/vstaln/gray)")
        .accept("text/html,application/rss+xml,application/atom+xml,*/*;q=0.5")
        .build()
        .into();
    let away = |e: ureq::Error| match e {
        ureq::Error::BodyExceedsLimit(_) => "the page is larger than 4 MB".into(),
        e => Trouble::Away(format!("the site did not answer: {e}")),
    };
    let mut said = agent.get(url).call().map_err(away)?;
    if !said.status().is_success() {
        return Err(Trouble::Refused(format!(
            "the site answered {}",
            said.status()
        )));
    }
    let charset = said.body().charset().map(str::to_string);
    let body = said
        .body_mut()
        .with_config()
        .limit(MOST_BYTES)
        .read_to_vec();
    Ok((body.map_err(away)?, charset))
}

fn decode(body: &[u8], charset: Option<&str>) -> String {
    let start = String::from_utf8_lossy(&body[..body.len().min(1024)]);
    let named = Regex::new(r#"(?i)(?:encoding|charset)\s*=\s*["']?([\w.:-]+)"#).unwrap();
    let named = charset.or_else(|| {
        named
            .captures(&start)
            .map(|found| found.get(1).unwrap().as_str())
    });
    named
        .and_then(|name| encoding_rs::Encoding::for_label(name.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8)
        .decode(body)
        .0
        .into_owned()
}

fn feed(text: &str) -> Result<Option<(String, Vec<Entry>)>, Trouble> {
    let start: String = text.chars().take(2000).collect::<String>().to_lowercase();
    if !["<rss", "<feed", "<rdf:rdf"]
        .iter()
        .any(|root| start.contains(root))
    {
        return Ok(None);
    }
    let allow = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    if text.to_lowercase().contains("<!entity") {
        return Err("the feed defines entities of its own, which are not read".into());
    }
    let tree = roxmltree::Document::parse_with_options(text.trim_start(), allow)
        .map_err(|e| format!("the feed is broken: {e}"))?;
    let is = |node: &roxmltree::Node, name: &str| node.tag_name().name() == name;
    let title = tree
        .descendants()
        .find(|node| is(node, "channel") || is(node, "feed"))
        .and_then(|node| node.children().find(|child| is(child, "title")))
        .and_then(|title| title.text())
        .unwrap_or("");
    let mut out = Vec::new();
    for node in tree
        .descendants()
        .filter(|node| is(node, "item") || is(node, "entry"))
    {
        let has = |name: &str| {
            node.children()
                .filter(|child| is(child, name))
                .find(|child| child.attribute("rel").unwrap_or("alternate") == "alternate")
                .and_then(|child| {
                    let text = child.text().map(str::trim).filter(|text| !text.is_empty());
                    text.or(child.attribute("href"))
                })
        };
        if let Some(id) = ["guid", "id", "link", "title"].into_iter().find_map(has) {
            let title = line(has("title").unwrap_or("Untitled"), 200);
            let text = format!("{title} {}", line(has("link").unwrap_or(""), 400));
            out.push(Entry { id: hash(id), text });
        }
    }
    Ok(Some((title.into(), out)))
}

enum Step {
    Enter(Handle),
    Break,
}

fn words(text: &str) -> (String, Vec<String>) {
    let tree = html5ever::parse_document(RcDom::default(), Default::default()).one(text);
    let (mut title, mut lines) = (String::new(), vec![String::new()]);
    let mut todo = vec![Step::Enter(tree.document.clone())];
    while let Some(step) = todo.pop() {
        let Step::Enter(node) = step else {
            lines.push(String::new());
            continue;
        };
        let mut inside = true;
        match &node.data {
            NodeData::Text { contents } => lines.last_mut().unwrap().push_str(&contents.borrow()),
            NodeData::Element { name, .. } => match &*name.local {
                "title" if title.is_empty() => {
                    for child in node.children.borrow().iter() {
                        if let NodeData::Text { contents } = &child.data {
                            title.push_str(&contents.borrow());
                        }
                    }
                    continue;
                }
                "script" | "style" | "noscript" | "template" | "svg" | "title" => continue,
                "a" | "abbr" | "b" | "bdi" | "code" | "em" | "font" | "i" | "mark" | "s"
                | "small" | "span" | "strong" | "sub" | "sup" | "time" | "u" => {}
                _ => inside = false,
            },
            _ => {}
        }
        if !inside {
            lines.push(String::new());
            todo.push(Step::Break);
        }
        todo.extend(
            node.children
                .borrow()
                .iter()
                .rev()
                .cloned()
                .map(Step::Enter),
        );
    }
    let lines = lines.iter().map(|row| line(row, 400));
    (title, lines.filter(|row| !row.is_empty()).collect())
}

fn around(lines: Vec<String>, near: &str) -> Vec<String> {
    let near = near.to_lowercase();
    let at: Vec<usize> = (0..lines.len())
        .filter(|&n| lines[n].to_lowercase().contains(&near))
        .collect();
    lines
        .into_iter()
        .enumerate()
        .filter(|(n, _)| {
            at.iter()
                .any(|at| (at.saturating_sub(1)..at + 3).contains(n))
        })
        .map(|(_, row)| row)
        .collect()
}

pub fn look(url: &str, near: &str) -> Result<(String, Now), Trouble> {
    let (body, charset) = fetch(url)?;
    let text = decode(&body, charset.as_deref());
    let (title, now) = match feed(&text)? {
        Some((title, entries)) => (title, Now::Feed(entries)),
        None => {
            let (title, mut lines) = words(&text);
            if !near.is_empty() {
                lines = around(lines, near);
            }
            lines.truncate(3000);
            (title, Now::Lines(lines))
        }
    };
    let title = line(&title, 120);
    Ok((if title.is_empty() { url.into() } else { title }, now))
}

impl Now {
    pub fn seen(&self) -> Seen {
        match self {
            Self::Feed(entries) => Seen::Feed(entries.iter().map(|one| one.id.clone()).collect()),
            Self::Lines(lines) => Seen::Lines(lines.clone()),
        }
    }

    pub fn start(&self, near: &str) -> Result<String, Trouble> {
        match self {
            Self::Feed(_) if !near.is_empty() => {
                Err("this is a feed: every new entry is news, so `near` does not apply".into())
            }
            Self::Feed(entries) => Ok(match entries.first() {
                Some(first) => format!("A feed of {}. Newest: {}", entries.len(), first.text),
                None => "A feed with no entries yet.".into(),
            }),
            Self::Lines(lines) if !near.is_empty() && lines.is_empty() => Err(format!(
                "{near:?} is not in the page's text. It is read without a browser, so what its \
                 scripts add later is missing."
            )
            .into()),
            Self::Lines(lines) => {
                let long: usize = lines.iter().map(|row| row.chars().count()).sum();
                if near.is_empty() && long < 200 {
                    return Err(
                        "the page has almost no text without a browser, so changes would \
                                be missed"
                            .into(),
                    );
                }
                let shown = quote(&lines[..lines.len().min(8)].join("\n"), 600);
                Ok(match near.is_empty() {
                    true => format!("The whole text is watched. It starts with:\n{shown}"),
                    false => format!("Watched lines:\n{shown}"),
                })
            }
        }
    }
}

fn rows(told: &str, rows: &[&String], shown: usize, more: &str, most: usize) -> Option<String> {
    let mut text: Vec<String> = rows.iter().take(shown).map(|row| row.to_string()).collect();
    if rows.len() > shown {
        text.push(format!("and {} {more}", rows.len() - shown));
    }
    (!rows.is_empty()).then(|| format!("{told}:\n{}", quote(&text.join("\n"), most)))
}

impl Page {
    pub fn news(&self, now: &Now) -> (Vec<String>, Seen) {
        let keep = now.seen();
        match (&self.seen, now) {
            (Seen::Feed(seen), Now::Feed(entries)) => {
                let fresh: Vec<_> = entries
                    .iter()
                    .filter(|one| !seen.contains(&one.id))
                    .map(|one| &one.text)
                    .collect();
                let Seen::Feed(mut known) = keep else {
                    unreachable!()
                };
                let old: Vec<_> = seen
                    .iter()
                    .filter(|id| !known.contains(id))
                    .cloned()
                    .collect();
                known.extend(old);
                known.truncate(3000);
                let told = rows("New entries", &fresh, 20, "more", 5000);
                (told.into_iter().collect(), Seen::Feed(known))
            }
            (Seen::Lines(_), Now::Feed(_)) => (
                vec!["It is a feed now, and was a page before.".into()],
                keep,
            ),
            (Seen::Feed(_), Now::Lines(_)) => (
                vec!["It is a page now, and was a feed before.".into()],
                keep,
            ),
            (Seen::Lines(before), Now::Lines(after)) => {
                if !self.near.is_empty() && after.is_empty() && !before.is_empty() {
                    let told = format!("Nothing on the page says {:?} any more.", self.near);
                    return (vec![told], keep);
                }
                let missing = |from: &[String], rows: &[String]| {
                    let has: HashSet<&String> = from.iter().collect();
                    let lost = (0..rows.len()).filter(|&n| !has.contains(&rows[n]));
                    lost.collect::<Vec<_>>()
                };
                let gone: Vec<_> = missing(after, before)
                    .into_iter()
                    .map(|n| &before[n])
                    .collect();
                let new: Vec<_> = missing(before, after)
                    .into_iter()
                    .map(|n| &after[n])
                    .collect();
                let out = [
                    rows("Gone", &gone, 25, "more lines", 2500),
                    rows("New", &new, 25, "more lines", 2500),
                ];
                (out.into_iter().flatten().collect(), keep)
            }
        }
    }
}

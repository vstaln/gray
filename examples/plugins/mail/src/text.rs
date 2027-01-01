use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use regex_lite::Regex;

pub fn line(said: &str, most: usize) -> String {
    let said = said
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("```", "'''");
    match said.char_indices().nth(most) {
        Some(_) => said.chars().take(most - 1).chain(['…']).collect(),
        None => said,
    }
}

pub fn quote(said: &str) -> String {
    let said = said.replace("```", "'''");
    let rows: Vec<_> = said
        .lines()
        .map(|row| format!("> {row}").trim_end().to_string())
        .collect();
    rows.join("\n")
}

fn shows_nothing(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
        || c.is_control() && !c.is_whitespace()
}

pub fn squeeze(said: &str) -> String {
    let said: String = said.chars().filter(|c| !shows_nothing(*c)).collect();
    let mut out: Vec<String> = Vec::new();
    for row in said.lines() {
        let row = row.split_whitespace().collect::<Vec<_>>().join(" ");
        if !row.is_empty() || out.last().is_some_and(|last| !last.is_empty()) {
            out.push(row);
        }
    }
    out.join("\n").trim_end().into()
}

enum Step {
    Enter(Handle),
    Break,
}

pub fn plain(html: &str) -> String {
    let unseen = Regex::new(
        r"(?i)display\s*:\s*none|visibility\s*:\s*hidden|font-size\s*:\s*0(px|pt|em|%)?\s*(;|!|$)|opacity\s*:\s*0(\.0+)?\s*(;|!|$)|max-height\s*:\s*0",
    )
    .unwrap();
    let tree = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let mut out = String::new();
    let mut todo = vec![Step::Enter(tree.document.clone())];
    while let Some(step) = todo.pop() {
        let Step::Enter(node) = step else {
            out.push('\n');
            continue;
        };
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, attrs, .. } => {
                let name = &*name.local;
                let hidden = attrs.borrow().iter().any(|attr| match &*attr.name.local {
                    "hidden" => true,
                    "style" => unseen.is_match(&attr.value),
                    _ => false,
                });
                if hidden || matches!(name, "script" | "style" | "head" | "title" | "template") {
                    continue;
                }
                if matches!(
                    name,
                    "p" | "div"
                        | "br"
                        | "tr"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "table"
                        | "blockquote"
                        | "hr"
                ) {
                    out.push('\n');
                    if name != "br" {
                        todo.push(Step::Break);
                    }
                }
                if matches!(name, "td" | "th") {
                    out.push(' ');
                }
            }
            _ => {}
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
    out
}

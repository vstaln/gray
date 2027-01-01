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

pub fn quote(said: &str, most: usize) -> String {
    let mut shown = String::new();
    let mut rest = said;
    while let Some((before, after)) = rest.split_once("<!--") {
        shown.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, after)| after);
    }
    shown.push_str(rest);
    let shown = shown.trim().replace("```", "'''");
    let mut rows = Vec::new();
    let mut left = most;
    for row in shown.lines().map(str::trim_end) {
        if row.is_empty() && rows.last().is_some_and(|last| last == ">") {
            continue;
        }
        let long = row.chars().count();
        let cut: String = row.chars().take(left).collect();
        rows.push(format!("> {cut}").trim_end().to_string());
        if long > left {
            rows.last_mut().unwrap().push('…');
            break;
        }
        left -= long;
    }
    rows.join("\n")
}

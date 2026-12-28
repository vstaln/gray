use serde_json::Value;

const EFFORTS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];

fn short(id: &str) -> &str {
    let id = id.rsplit(['/', '|']).next().unwrap_or(id);
    id.split(['[', ':']).next().unwrap_or(id)
}

fn plain(id: &str) -> String {
    short(id).to_lowercase().replace(['.', '_', ' '], "-")
}

fn at_effort(model: &Value, id: &str, of: &str) -> bool {
    let effort = id.strip_prefix(of).and_then(|rest| rest.strip_prefix('-'));
    let mut efforts = model["efforts"].as_array().into_iter().flatten();
    effort.is_some_and(|e| efforts.any(|known| known == e))
}

fn spoken(id: &str) -> String {
    let id = short(id);
    let id = EFFORTS
        .iter()
        .find_map(|e| id.strip_suffix(e)?.strip_suffix('-'))
        .unwrap_or(id);
    let mut out = String::new();
    for word in id.split(['-', '_', ' ']).filter(|w| !w.is_empty()) {
        let number = word.starts_with(|c: char| c.is_ascii_digit());
        let after = |end: fn(char) -> bool| out.ends_with(end);
        let minor = word.len() <= 2 && word.chars().all(|c| c.is_ascii_digit());
        if minor && after(|c| c.is_ascii_digit()) {
            out.push('.');
        } else if number && ["GPT", "GLM", "SWE"].contains(&out.as_str()) {
            out.push('-');
        } else if !out.is_empty() {
            out.push(' ');
        }
        match word {
            "gpt" | "glm" | "swe" | "ai" | "xs" => out.push_str(&word.to_uppercase()),
            "deepseek" => out.push_str("DeepSeek"),
            _ => {
                let mut letters = word.chars();
                out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
                out.push_str(letters.as_str());
            }
        }
    }
    out
}

pub fn same_model(id: &str) -> String {
    let id = plain(id);
    let bare = EFFORTS
        .iter()
        .find_map(|e| id.strip_suffix(e)?.strip_suffix('-'));
    bare.map_or(id.clone(), String::from)
}

pub fn called(id: &str, known: &[&Value]) -> String {
    let of = |m: &Value| plain(m["id"].as_str().unwrap_or_default());
    let want = plain(id);
    let name = known
        .iter()
        .find(|m| m["id"] == id)
        .or_else(|| known.iter().find(|m| of(m) == want))
        .or_else(|| known.iter().find(|m| at_effort(m, &want, &of(m))))
        .and_then(|m| m["name"].as_str())
        .and_then(|name| name.split(" (").next())
        .filter(|name| !name.is_empty())
        .unwrap_or(id);
    let raw = !name.contains(' ') && !name.contains(char::is_uppercase);
    match raw || name == id {
        true => spoken(name),
        false => name.to_string(),
    }
}

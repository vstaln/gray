use gray_core::message::ToolDef;
use serde_json::Value;

pub(super) struct KitCard {
    pub def: ToolDef,
    pub args: Value,
    pub more: usize,
    pub same: bool,
}

pub(super) fn parse(args: &Value) -> Option<KitCard> {
    let full = args.get("command")?.as_str()?.trim();
    let core = gray_tools::shell::label::core_command(full).command;
    let start = core.as_ptr() as usize - full.as_ptr() as usize;
    let stdin = super::sole_heredoc(full).map(|(body, _)| body);
    let command = match stdin {
        Some(_) => full.get(start..)?.lines().next()?,
        None => full.get(start..)?,
    };
    let mut commands = split(command, true).into_iter();
    let (def, args) = call(commands.next()?, stdin.as_deref())?;
    let rest: Vec<&str> = commands.collect();
    let same = rest
        .iter()
        .all(|c| call(c, None).is_some_and(|(next, _)| next.name == def.name));
    Some(KitCard {
        def,
        args,
        more: rest.len(),
        same,
    })
}

fn call(command: &str, stdin: Option<&str>) -> Option<(ToolDef, Value)> {
    let command = split(command, false).into_iter().next()?;
    let words = ["", "\"", "'"].iter().find_map(|close| {
        gray_tools::shell::tools::bash::search_words(&format!("{command}{close}"))
    })?;
    let program = words.first()?.rsplit('/').next()?;
    let words = match (program, words.get(1).map(String::as_str)) {
        ("kit", _) => &words[1..],
        ("gray", Some("kit")) => &words[2..],
        _ => return None,
    };
    let defs = super::TOOL_DEFS.read().unwrap_or_else(|e| e.into_inner());
    let (name, used) = gray_core::kit::resolve_target_with(words, |n| defs.contains_key(n))?;
    let def = defs.get(&name)?;
    let args = gray_core::kit::parse_cli_args(def, &words[used..], stdin).ok()?;
    Some((def.clone(), args))
}

fn split(command: &str, commands: bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut chars = command.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let cut = match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                false
            }
            (None | Some('"'), '\\') => {
                chars.next();
                false
            }
            (Some(_), _) => false,
            (None, '\'' | '"') => {
                quote = Some(c);
                false
            }
            (None, ';' | '\n') => commands,
            (None, '&' | '|') if chars.peek().is_some_and(|&(_, n)| n == c) => {
                chars.next();
                commands
            }
            (None, '|' | '<' | '>') => !commands,
            _ => false,
        };
        if cut {
            let end = match command[start..i].strip_suffix(['1', '2']) {
                Some(head) if c == '>' && head.ends_with(' ') => start + head.len(),
                _ => i,
            };
            parts.push(command[start..end].trim());
            start = chars.peek().map_or(command.len(), |&(next, _)| next);
        }
    }
    parts.push(command[start..].trim());
    parts.retain(|p| !p.is_empty() && !p.starts_with('#'));
    parts
}

pub(super) fn hide_program(script: &str) -> String {
    script
        .lines()
        .map(|line| {
            let mut out = line.strip_prefix("kit ").unwrap_or(line).to_string();
            for sep in ["; ", "&& ", "|| ", "| ", "("] {
                out = out.replace(&format!("{sep}kit "), sep);
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

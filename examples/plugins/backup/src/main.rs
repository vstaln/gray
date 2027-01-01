mod copies;
mod daily;
mod home;
mod restore;
mod show;
mod wire;

use serde_json::{Value, json};

const USE: &str = "usage: gray backup now              copy what changed
       gray backup on | off        copy every day, or stop
       gray backup list [PATH]     the copies, or the versions of a file
       gray backup restore COPY [PATH]   bring back everything, or one file or folder
       gray backup folder PATH     where the copies go";

fn manifest() -> Value {
    json!({
        "name": "backup", "display_name": "Backup", "version": env!("CARGO_PKG_VERSION"),
        "description": "Daily copies of your chats, memory and settings",
        "protocol": "1.0", "commands": [], "hooks": [], "capabilities": [],
        "tools": [{
            "name": "backup", "label": "Backup", "preview": "{action} · {path} · {copy}",
            "description": "Copy the user's Gray chats, memory and settings, or bring them back. \
                `now` makes a copy, `on` and `off` turn the daily copy on and off, and `list` shows \
                the copies or, with a path, the versions of the files whose path contains it. \
                `restore` brings one file or folder back as it was in a copy. It replaces what is \
                there now, which is copied first: only when the user asks for it.",
            "parameters": {"type": "object", "required": ["action"], "properties": {
                "action": {"type": "string", "enum": ["now", "on", "off", "list", "restore"]},
                "path": {"type": "string", "description": "list: a part of a path, such as memory/ \
                    or a chat's id. restore: a path as the list shows it, or a folder such as \
                    memory."},
                "copy": {"type": "string", "description": "restore: the copy's name from the \
                    list."},
            }},
        }],
        "pages": [{"id": "backup", "title": "Backup", "icon": "archive", "place": "settings",
                   "argv": ["page"]}],
    })
}

fn call(args: &Value) -> Result<String, String> {
    let said = |key: &str| {
        args[key]
            .as_str()
            .map(str::trim)
            .filter(|said| !said.is_empty())
    };
    match said("action") {
        Some("now") => daily::apart(&["now"], 20),
        Some("on") => daily::daily(true),
        Some("off") => daily::daily(false),
        Some("list") => show::listing(said("path")),
        Some("restore") => match (said("copy"), said("path")) {
            (Some(copy), Some(path)) => daily::apart(&["restore", copy, path], 20),
            _ => Err("give the --copy and the --path to bring back".into()),
        },
        _ => Err("say which action: now, on, off, list or restore".into()),
    }
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let said = match words[..] {
        [] => return wire::serve(&manifest(), call),
        ["manifest"] => Ok(manifest().to_string()),
        ["page"] => Ok(show::page().to_string()),
        ["now"] => show::copy_now(),
        ["soon"] => daily::apart(&["now"], 15),
        ["on"] => daily::daily(true),
        ["off"] => daily::daily(false),
        ["daily"] => Ok(daily::visit()),
        ["today"] => daily::today(),
        ["list"] => show::listing(None),
        ["list", path] => show::listing(Some(path)),
        ["restore", copy] => restore::restore(copy, None),
        ["restore", copy, path] => restore::restore(copy, Some(path)),
        ["folder", path] => daily::move_to(path),
        _ => Err(USE.into()),
    };
    match said {
        Ok(text) => println!("{text}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

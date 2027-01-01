mod calendar;
mod ics;
mod imap;
mod mail;
mod mime;
mod page;
mod rule;
mod setup;
mod store;
mod text;
mod wire;

use serde_json::{Value, json};

fn manifest() -> Value {
    json!({
        "name": "mail", "display_name": "Mail and calendar", "version": env!("CARGO_PKG_VERSION"),
        "description": "Reads your mail and calendar. It can't send or change anything",
        "protocol": "1.0", "commands": [], "hooks": [], "capabilities": [],
        "tools": [{
            "name": "mail", "label": "Mail", "preview": "{action} · {text} · {from} · {day} · {id}",
            "description": "Read the user's mail and calendar; it can't send or change anything. \
                `search` lists mails, newest first, `read` shows one as text, and `events` lists \
                the calendar in order, repeating events included. Reading never marks a mail as \
                read. Times are the user's own.",
            "parameters": {"type": "object", "required": ["action"], "properties": {
                "action": {"type": "string", "enum": ["search", "read", "events"]},
                "text": {"type": "string", "description": "search: words in the mail."},
                "from": {"type": "string", "description": "search: part of the sender's name or \
                    address."},
                "unread": {"type": "boolean", "description": "search: only unread mails."},
                "everywhere": {"type": "boolean", "description": "search: also archived and sent \
                    mail, where the account offers it. Default: the inbox."},
                "limit": {"type": "integer", "description": "search: default 20, at most 50."},
                "days": {"type": "integer", "description": "search: how far back, default 7. \
                    events: how many days, default 1, at most 92."},
                "id": {"type": "string", "description": "read: the mail's id from search."},
                "day": {"type": "string", "description": "events: the first day, as 2027-01-31. \
                    Default: today."},
            }},
        }],
        "pages": [{"id": "mail", "title": "Mail and calendar", "icon": "inbox", "argv": ["page"]}],
    })
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let said = match words[..] {
        ["manifest"] => Ok(manifest().to_string()),
        ["page"] => Ok(page::page().to_string()),
        ["setup"] => setup::setup(),
        ["forget"] => store::forget(),
        [] => {
            return wire::serve(&manifest(), |args| match args["action"].as_str() {
                Some("search") => mail::listing(args),
                Some("read") => mail::read(args),
                Some("events") => calendar::listing(args),
                _ => Err("say which action: search, read or events".into()),
            });
        }
        _ => Err("usage: gray mail setup | forget".into()),
    };
    match said {
        Ok(text) => println!("{text}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

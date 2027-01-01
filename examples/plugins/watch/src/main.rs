mod github;
mod page;
mod run;
mod text;
mod watches;
mod wire;

use serde_json::{Value, json};

fn manifest() -> Value {
    json!({
        "name": "watch", "display_name": "Watch", "version": env!("CARGO_PKG_VERSION"),
        "description": "Wakes the chat when a pull request, page or feed changes",
        "protocol": "1.0", "commands": [], "hooks": [], "capabilities": [],
        "tools": [{
            "name": "watch", "label": "Watch", "preview": "{target} · {near} · {stop}",
            "description": "Get woken when a pull request, web page or feed changes, instead of \
                polling. A pull request wakes this chat when a check fails, all checks pass, \
                someone reviews or comments, it stops merging cleanly, or it is merged or closed. \
                A page wakes it when its text changes, a feed when it has a new entry. Pages are \
                read without a browser and not signed in. Without flags it lists what is watched.",
            "parameters": {"type": "object", "properties": {
                "target": {"type": "string", "description": "The address of a pull request, page or \
                    feed, owner/repo#12, or `pr` for the pull request of the current branch."},
                "near": {"type": "string", "description": "Page: words on it. Only the lines \
                    around them are watched. Give it for a price, a date or a status, because busy \
                    pages change all the time."},
                "then": {"type": "string", "description": "What the user wants done with the news, \
                    in their words. Default: tell them."},
                "minutes": {"type": "integer", "description": "Between looks, 5 or more. Default: \
                    5 for a pull request, 30 for a page."},
                "everyone": {"type": "boolean", "description": "Pull request: also pass on \
                    comments by people and bots who can't write to the repository. Only when the \
                    user asks."},
                "stop": {"type": "string", "description": "The id of a watch to stop."},
            }},
        }],
        "pages": [{"id": "watching", "title": "Watching", "icon": "eye", "place": "settings", "argv": ["page"]}],
    })
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["manifest"] => println!("{}", manifest()),
        ["page"] => println!("{}", watches::page()),
        ["look", id] => println!("{}", watches::look(id)),
        ["stop", id] => match watches::stop(id) {
            Ok(told) => println!("{told}"),
            Err(e) => {
                eprintln!("{}", e.text());
                std::process::exit(1);
            }
        },
        [] => wire::serve(&manifest(), |_, args, session| {
            let said = |key: &str| args[key].as_str().unwrap_or("").trim();
            match (said("stop"), said("target")) {
                ("", "") => Ok(watches::listing()),
                ("", _) => watches::start(args, session),
                (id, _) => watches::stop(id),
            }
            .map_err(run::Trouble::text)
        }),
        _ => {
            eprintln!("usage: gray watch [manifest | page | look ID | stop ID]");
            std::process::exit(2);
        }
    }
}

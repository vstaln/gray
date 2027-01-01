mod ask;
mod languages;
mod server;
mod wire;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn manifest() -> Value {
    json!({
        "name": "code", "display_name": "Code", "version": env!("CARGO_PKG_VERSION"),
        "description": "Finds definitions, uses and errors with the language servers you have",
        "protocol": "1.0", "commands": [], "hooks": [], "capabilities": [],
        "tools": [{
            "name": "code", "label": "Code", "preview": "{action} · {name} · {file}",
            "description": "Find uses, definitions and errors in code by meaning, not by text. \
                `uses` lists every place a name is used: run it before renaming or changing \
                something. `definition` shows where a name is defined, with its type and \
                documentation, also inside libraries. `symbols` finds functions and types of the \
                project by part of their name. `errors` shows errors and warnings without a full \
                build: run it after editing. For Rust, Python, TypeScript, JavaScript, Go, C, C++.",
            "parameters": {"type": "object", "required": ["action"], "properties": {
                "action": {"type": "string", "enum": ["uses", "definition", "symbols", "errors"]},
                "name": {"type": "string", "description": "The name, as it is written in the file. \
                    For symbols, a part of it."},
                "file": {"type": "string", "description": "The file the name is in. For errors, \
                    the file to check. Default there: every file git shows as changed."},
                "line": {"type": "integer", "description": "The name's line, counted from 1. \
                    Default: the first that has it."},
                "language": {"type": "string", "enum": languages::names(),
                    "description": "For symbols, when the project has more than one."},
            }},
        }],
    })
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("manifest") => return println!("{}", manifest()),
        Some(_) => {
            eprintln!("usage: gray code [manifest]");
            std::process::exit(2);
        }
        None => {}
    }
    let servers = Arc::new(Mutex::new(server::Servers::default()));
    let (resting, asked) = (servers.clone(), servers.clone());
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            resting.lock().unwrap().rest();
        }
    });
    wire::serve(&manifest(), move |_, args, session| {
        let until = Instant::now() + server::PATIENCE;
        let cwd = match session.cwd.as_os_str().is_empty() {
            true => std::env::current_dir().unwrap_or_default(),
            false => session.cwd.clone(),
        };
        let cwd = server::resolve(&cwd).unwrap_or(cwd);
        let mut servers = asked.lock().unwrap_or_else(|broken| broken.into_inner());
        match args["action"].as_str() {
            Some("uses") => ask::uses(&mut servers, args, &cwd, until),
            Some("definition") => ask::definition(&mut servers, args, &cwd, until),
            Some("symbols") => ask::symbols(&mut servers, args, &cwd, until),
            Some("errors") => ask::errors(&mut servers, args, &cwd, until),
            _ => Err("say which action: uses, definition, symbols or errors".into()),
        }
    });
    if let Ok(mut servers) = servers.try_lock() {
        servers.stop();
    }
}

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::{Said, setup};

#[derive(Default)]
struct Desk {
    lines: HashMap<String, TcpStream>,
    waiting: HashMap<u64, (String, Value)>,
    count: u64,
}

fn tell(said: &Value) {
    let body = said.to_string();
    let Ok(size) = u32::try_from(body.len()) else {
        return;
    };
    let mut out = std::io::stdout().lock();
    let _ = out
        .write_all(&size.to_ne_bytes())
        .and_then(|()| out.write_all(body.as_bytes()))
        .and_then(|()| out.flush());
}

fn same(one: &str, other: &str) -> bool {
    let differs = one
        .bytes()
        .zip(other.bytes())
        .fold(0, |sum, (a, b)| sum | (a ^ b));
    one.len() == other.len() && differs == 0
}

fn serve(stream: &TcpStream, chat: &str, key: &str, desk: &Mutex<Desk>) -> std::io::Result<()> {
    let mut rows = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    rows.by_ref().take(1000).read_line(&mut first)?;
    let first: Value = serde_json::from_str(&first).unwrap_or_default();
    if !same(first["key"].as_str().unwrap_or_default(), key) {
        return Ok(());
    }
    for row in rows.lines() {
        let Ok(ask) = serde_json::from_str::<Value>(&row?) else {
            break;
        };
        let mut desk = desk.lock().unwrap();
        if let Some(theirs) = ask.get("cancel") {
            let ours = desk
                .waiting
                .iter()
                .find(|(_, (from, id))| from == chat && id == theirs);
            if let Some((id, _)) = ours {
                tell(&json!({"cancel": id}));
            }
            continue;
        }
        desk.count += 1;
        let id = desk.count;
        if !desk.lines.contains_key(chat) {
            desk.lines.insert(chat.into(), stream.try_clone()?);
        }
        desk.waiting.insert(id, (chat.into(), ask["id"].clone()));
        let name: String = ask["name"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect();
        tell(
            &json!({"id": id, "chat": chat, "name": name, "verb": ask["verb"], "args": ask["args"]}),
        );
    }
    Ok(())
}

fn leave(chat: &str, desk: &Mutex<Desk>) {
    let mut desk = desk.lock().unwrap();
    if desk.lines.remove(chat).is_none() {
        return;
    }
    desk.waiting.retain(|id, (from, _)| {
        if from == chat {
            tell(&json!({"cancel": id}));
        }
        from != chat
    });
    tell(&json!({"gone": chat}));
}

fn listen(server: &TcpListener, key: &str, desk: &Arc<Mutex<Desk>>) {
    for (n, stream) in server.incoming().flatten().enumerate() {
        let (key, desk) = (key.to_string(), desk.clone());
        std::thread::spawn(move || {
            let chat = format!("chat-{n}");
            let _ = serve(&stream, &chat, &key, &desk);
            leave(&chat, &desk);
        });
    }
}

fn heard() -> Option<Value> {
    let mut input = std::io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).ok()?;
    let mut body = vec![0; u32::from_ne_bytes(size) as usize];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

pub fn run(args: &[String]) -> Said<()> {
    let ours = format!("chrome-extension://{}", setup::EXTENSION_ID);
    if !args.iter().any(|arg| arg.trim_end_matches('/') == ours) {
        return Err("Only Gray's browser extension starts this.".into());
    }
    let why = |e: std::io::Error| e.to_string();
    let mut random = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut random))
        .map_err(why)?;
    let key: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let server = TcpListener::bind(("127.0.0.1", 0)).map_err(why)?;
    let port = server.local_addr().map_err(why)?.port();
    let desk = Arc::new(Mutex::new(Desk::default()));
    {
        let (key, desk) = (key.clone(), desk.clone());
        std::thread::spawn(move || listen(&server, &key, &desk));
    }
    let mine = setup::doors().join(format!("{}.json", std::process::id()));
    while let Some(mut said) = heard() {
        if let Some(browser) = said.get("hello") {
            let door =
                json!({"port": port, "key": key, "browser": browser, "version": said["version"]});
            setup::put(&mine, door.to_string().as_bytes(), 0o600).map_err(why)?;
            continue;
        }
        let mut desk = desk.lock().unwrap();
        let asked = said["id"].as_u64().and_then(|id| desk.waiting.remove(&id));
        if let Some((chat, theirs)) = asked
            && let Some(line) = desk.lines.get_mut(&chat)
        {
            said["id"] = theirs;
            let _ = line.write_all(format!("{said}\n").as_bytes());
        }
    }
    let _ = std::fs::remove_file(mine);
    Ok(())
}

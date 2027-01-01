use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Said;
use crate::profiles::{self, Profile};

const START: Duration = Duration::from_secs(25);

struct Line {
    rows: BufReader<TcpStream>,
    asked: u64,
}

#[derive(Default)]
struct Lines {
    all: HashMap<String, Line>,
    now: Option<String>,
}

#[derive(Default)]
pub struct Chat {
    alone: bool,
    lines: Mutex<Lines>,
    writer: Arc<Mutex<Option<TcpStream>>>,
}

fn door(profile: &Profile) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(profile.door()).ok()?).ok()
}

fn knock(profile: &Profile, alone: bool) -> Option<Said<TcpStream>> {
    let door = door(profile)?;
    if let Some(why) = door["error"].as_str() {
        let _ = std::fs::remove_file(profile.door());
        return Some(Err(why.into()));
    }
    let port = u16::try_from(door["port"].as_u64()?).ok()?;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let hello = format!("{}\n", json!({"key": door["key"], "alone": alone}));
    stream.write_all(hello.as_bytes()).ok()?;
    Some(Ok(stream))
}

fn connect(profile: &Profile, alone: bool) -> Said<TcpStream> {
    if let Some(Ok(stream)) = knock(profile, alone) {
        return Ok(stream);
    }
    let _ = std::fs::remove_file(profile.door());
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut keep = Command::new(program);
    keep.args(["keep", &profile.id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut keep, 0);
    let mut keep = keep.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || keep.wait());
    let until = Instant::now() + START;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(said) = knock(profile, alone) {
            return said;
        }
    }
    Err(format!("{} did not start.", profile.called()))
}

fn send(writer: &Mutex<Option<TcpStream>>, row: &Value) -> std::io::Result<()> {
    match writer.lock().unwrap().as_mut() {
        Some(stream) => stream.write_all(format!("{row}\n").as_bytes()),
        None => Err(std::io::ErrorKind::NotConnected.into()),
    }
}

impl Chat {
    pub fn new(alone: bool) -> Self {
        Self {
            alone,
            ..Self::default()
        }
    }

    fn profile(&self, lines: &Lines, verb: &str, args: &Value) -> Said<String> {
        let named = args["profile"].as_str();
        if let Some(now) = lines.now.clone()
            && named.is_none_or(str::is_empty)
        {
            return Ok(now);
        }
        if verb != "open" {
            return Err("No tab is open. Use browser_open first.".into());
        }
        let profile = profiles::pick(named)?;
        if self.alone && !profile.bots {
            return Err(format!(
                "{} is only for chats that the user has open, and nobody is at this one. They can let \
                 bots use it in Gray under Plugins, Your browser.",
                profile.called()
            ));
        }
        Ok(profile.id)
    }

    pub fn ask(
        &self,
        verb: &str,
        args: &Value,
        person: impl Fn(&Value) -> String + Clone + Send + 'static,
    ) -> Said<String> {
        let mut lines = self.lines.lock().unwrap();
        let id = self.profile(&lines, verb, args)?;
        for again in [false, true] {
            if !lines.all.contains_key(&id) {
                if verb != "open" {
                    lines.now = None;
                    return Err("The browser was closed. Use browser_open.".into());
                }
                let rows = BufReader::new(connect(&Profile::get(&id)?, self.alone)?);
                lines.all.insert(id.clone(), Line { rows, asked: 0 });
            }
            lines.now = Some(id.clone());
            let line = lines.all.get_mut(&id).unwrap();
            *self.writer.lock().unwrap() = line.rows.get_ref().try_clone().ok();
            line.asked += 1;
            let asked = line.asked;
            let args = if args.is_object() {
                args.clone()
            } else {
                json!({})
            };
            if send(
                &self.writer,
                &json!({"id": asked, "verb": verb, "args": args}),
            )
            .is_ok()
            {
                for said in (&mut line.rows).lines().map_while(Result::ok) {
                    let said: Value = serde_json::from_str(&said).unwrap_or_default();
                    if said.get("ask").is_some() {
                        let (person, writer) = (person.clone(), self.writer.clone());
                        std::thread::spawn(move || {
                            let answer = person(&said);
                            let _ = send(&writer, &json!({"answer": said["ask"], "said": answer}));
                        });
                    } else if said["id"] == asked {
                        return match said["error"].as_str() {
                            Some(why) => Err(why.into()),
                            None => Ok(said["text"].as_str().unwrap_or_default().into()),
                        };
                    }
                }
            }
            lines.all.remove(&id);
            if again {
                break;
            }
        }
        Err("The browser was closed.".into())
    }

    pub fn cancel(&self) {
        let _ = send(&self.writer, &json!({"cancel": true}));
    }
}

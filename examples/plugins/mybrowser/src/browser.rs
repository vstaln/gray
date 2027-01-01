use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Value, json};

use crate::{Said, setup};

const OTHER: &str = "The browser was closed or the extension was turned off.";

pub fn doors() -> Vec<Value> {
    let mut found: Vec<(SystemTime, Value)> = Vec::new();
    for entry in std::fs::read_dir(setup::doors())
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_none_or(|end| end != "json") {
            continue;
        }
        let Some(door) = std::fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        else {
            continue;
        };
        match connect(&door) {
            Ok(_) => {
                let made = entry.metadata().and_then(|about| about.modified());
                found.push((made.unwrap_or(SystemTime::UNIX_EPOCH), door));
            }
            Err(_) => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    found.sort_by_key(|(made, _)| std::cmp::Reverse(*made));
    found.into_iter().map(|(_, door)| door).collect()
}

fn connect(door: &Value) -> std::io::Result<TcpStream> {
    let port = door["port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok());
    TcpStream::connect(("127.0.0.1", port.unwrap_or_default()))
}

struct Line {
    rows: BufReader<TcpStream>,
    asked: u64,
}

#[derive(Default)]
pub struct Browser {
    line: Mutex<Option<Line>>,
    writer: Mutex<Option<(TcpStream, u64)>>,
}

impl Browser {
    fn open(&self) -> Said<Line> {
        for door in doors() {
            let Ok(mut stream) = connect(&door) else {
                continue;
            };
            let key = format!("{}\n", json!({"key": door["key"]}));
            let (Ok(()), Ok(rows)) = (stream.write_all(key.as_bytes()), stream.try_clone()) else {
                continue;
            };
            *self.writer.lock().unwrap() = Some((stream, 0));
            return Ok(Line {
                rows: BufReader::new(rows),
                asked: 0,
            });
        }
        Err(setup::not_open())
    }

    fn send(&self, id: u64, row: &Value) -> std::io::Result<()> {
        let mut writer = self.writer.lock().unwrap();
        let Some((stream, last)) = writer.as_mut() else {
            return Err(std::io::ErrorKind::NotConnected.into());
        };
        *last = id;
        stream.write_all(format!("{row}\n").as_bytes())
    }

    pub fn ask(&self, verb: &str, args: &Value, name: &str) -> Said<String> {
        let mut held = self.line.lock().unwrap();
        for again in [false, true] {
            if held.is_none() {
                *held = Some(self.open()?);
            }
            let line = held.as_mut().unwrap();
            line.asked += 1;
            let id = line.asked;
            let args = if args.is_object() {
                args.clone()
            } else {
                json!({})
            };
            let row = json!({"id": id, "verb": verb, "args": args, "name": name});
            if self.send(id, &row).is_ok() {
                for said in (&mut line.rows).lines().map_while(Result::ok) {
                    let said: Value = serde_json::from_str(&said).unwrap_or_default();
                    if said["id"] != id {
                        continue;
                    }
                    return match said["error"].as_str() {
                        Some(why) => Err(why.into()),
                        None => Ok(said["text"].as_str().unwrap_or_default().into()),
                    };
                }
            }
            *held = None;
            *self.writer.lock().unwrap() = None;
            if again || !matches!(verb, "open" | "look") {
                break;
            }
        }
        Err(OTHER.into())
    }

    pub fn cancel(&self) {
        if let Some((stream, last)) = self.writer.lock().unwrap().as_mut() {
            let _ = stream.write_all(format!("{}\n", json!({"cancel": last})).as_bytes());
        }
    }
}

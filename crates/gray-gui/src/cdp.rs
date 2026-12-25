use std::collections::HashMap;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender, bounded, unbounded};
use serde_json::{Value, json};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

pub enum CdpMsg {
    Event(Value),
    Gone,
}

type Reply = Result<Value, String>;
type Waiting = Arc<Mutex<Option<HashMap<u64, Sender<Reply>>>>>;

#[derive(Clone)]
pub struct Cdp {
    out: mpsc::Sender<String>,
    waiting: Waiting,
    next: Arc<AtomicU64>,
    pub session: String,
}

impl Cdp {
    pub fn open(port: u16, path: &str) -> Result<(Self, Receiver<CdpMsg>), String> {
        let said = |e: &dyn std::fmt::Display| format!("The browser did not answer: {e}");
        let at = SocketAddr::from(([127, 0, 0, 1], port));
        let stream =
            TcpStream::connect_timeout(&at, Duration::from_secs(5)).map_err(|e| said(&e))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let config = WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let url = format!("ws://127.0.0.1:{port}{path}");
        let (mut reader, _) = tungstenite::client::client_with_config(url, stream, Some(config))
            .map_err(|e| said(&e))?;
        let _ = reader.get_ref().set_read_timeout(None);
        let stream = reader.get_ref().try_clone().map_err(|e| said(&e))?;
        let mut writer = WebSocket::from_raw_socket(stream, Role::Client, Some(config));
        let (out, outgoing) = mpsc::channel::<String>();
        thread::spawn(move || {
            for text in outgoing {
                if writer.send(Message::text(text)).is_err() {
                    break;
                }
            }
            let _ = writer.get_ref().shutdown(Shutdown::Both);
        });
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (events, heard) = unbounded();
        let mine = waiting.clone();
        thread::spawn(move || {
            while let Ok(message) = reader.read() {
                let Message::Text(text) = message else {
                    continue;
                };
                let Ok(mut row) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let Some(id) = row["id"].as_u64() else {
                    if events.send_blocking(CdpMsg::Event(row)).is_err() {
                        break;
                    }
                    continue;
                };
                let to = mine.lock().ok().and_then(|mut w| w.as_mut()?.remove(&id));
                if let Some(to) = to {
                    let _ = to.try_send(match row["error"]["message"].as_str() {
                        Some(error) => Err(error.to_string()),
                        None => Ok(row["result"].take()),
                    });
                }
            }
            if let Ok(mut waiting) = mine.lock() {
                *waiting = None;
            }
            let _ = events.send_blocking(CdpMsg::Gone);
        });
        let cdp = Self {
            out,
            waiting,
            next: Arc::default(),
            session: String::new(),
        };
        Ok((cdp, heard))
    }

    fn post(&self, session: &str, method: &str, params: Value, to: Option<Sender<Reply>>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut row = json!({"id": id, "method": method, "params": params});
        if !session.is_empty() {
            row["sessionId"] = json!(session);
        }
        if let Some(to) = to
            && let Ok(mut waiting) = self.waiting.lock()
            && let Some(waiting) = waiting.as_mut()
        {
            waiting.insert(id, to);
        }
        let _ = self.out.send(row.to_string());
    }

    pub fn send(&self, method: &str, params: Value) {
        self.post(&self.session, method, params, None);
    }

    pub fn root(&self, method: &str, params: Value) {
        self.post("", method, params, None);
    }

    pub fn call(&self, method: &str, params: Value) -> impl Future<Output = Reply> + use<> {
        let (to, answer) = bounded(1);
        self.post(&self.session, method, params, Some(to));
        async move {
            answer
                .recv()
                .await
                .unwrap_or_else(|_| Err("The browser stopped.".into()))
        }
    }
}

mod attach;
mod chat;
mod deeds;
mod look;
mod web;
mod ws;

use std::collections::{HashMap, VecDeque};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use clap::Subcommand;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::OnceCell;

use chat::Chat;
use gray_sessions::session_store::{JsonlSessionStore, default_root};

const SPEAKS: u64 = 1;
const IDLE: Duration = Duration::from_secs(600);
const LEAVING: Duration = Duration::from_secs(2);
const REMEMBERED: usize = 4096;

#[derive(Subcommand, Debug, Clone)]
pub enum ServeCmd {
    #[command(about = "Connect stdin and stdout to the server, starting it when needed")]
    Attach,
    #[command(about = "Expose Gray over local HTTP and WebSocket for a custom frontend")]
    Web(web::WebArgs),
}

pub async fn run_cli(cmd: Option<&ServeCmd>) -> anyhow::Result<()> {
    match cmd {
        Some(ServeCmd::Attach) => tokio::task::spawn_blocking(attach::run).await?,
        Some(ServeCmd::Web(args)) => web::run(args.clone()).await,
        None => serve().await,
    }
}

fn folder() -> anyhow::Result<PathBuf> {
    let home = gray_core::paths::gray_home().context("no home folder")?;
    let dir = std::path::absolute(home)?.join("serve");
    if !dir.is_dir() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

fn door(dir: &Path) -> PathBuf {
    dir.join("socket")
}

fn environment_id(dir: &Path) -> String {
    let path = dir.join("environment_id");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let fresh = uuid::Uuid::new_v4().to_string();
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(&path) {
        Ok(mut file) => {
            let _ = std::io::Write::write_all(
                &mut file,
                format!(
                    "{fresh}
"
                )
                .as_bytes(),
            );
            fresh
        }
        Err(_) => std::fs::read_to_string(&path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(fresh),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn idle() -> Duration {
    std::env::var("GRAY_SERVE_IDLE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(IDLE, Duration::from_secs)
}

pub(super) struct Hub {
    env_id: String,
    boot: String,
    program: PathBuf,
    chats: Mutex<Vec<Arc<Chat>>>,
    seen: Mutex<HashMap<String, (u64, Instant)>>,
    links: AtomicUsize,
    done: Mutex<VecDeque<(String, Arc<OnceCell<Value>>)>>,
}

impl Hub {
    fn chat(&self, wanted: &Value) -> (Arc<Chat>, bool) {
        let mut chats = lock(&self.chats);
        let id = wanted["chat"].as_str();
        if let Some(chat) = chats.iter().find(|c| Some(c.id.as_str()) == id) {
            return (chat.clone().join(), true);
        }
        let session = wanted["session"].as_str();
        if let Some(chat) = chats
            .iter()
            .find(|c| session.is_some() && c.session().as_deref() == session)
        {
            return (chat.clone().join(), false);
        }
        let cwd = wanted["cwd"].as_str().unwrap_or_default();
        let env = serde_json::from_value(wanted["env"].clone()).ok();
        let chat = Arc::new(Chat::new(self.program.clone(), cwd.into(), session, env));
        chats.push(chat.clone());
        (chat.join(), false)
    }

    fn once(&self, id: &str) -> Arc<OnceCell<Value>> {
        let mut done = lock(&self.done);
        if let Some((_, kept)) = done.iter().find(|(of, _)| of == id) {
            return kept.clone();
        }
        if done.len() >= REMEMBERED {
            done.pop_front();
        }
        let kept = Arc::new(OnceCell::new());
        done.push_back((id.to_string(), kept.clone()));
        kept
    }

    fn seen(&self, client: &str) -> u64 {
        lock(&self.seen).get(client).map_or(0, |(k, _)| *k)
    }

    fn fresh(&self, client: &str, k: u64) -> bool {
        let mut seen = lock(&self.seen);
        if seen.len() >= REMEMBERED && !seen.contains_key(client) {
            let oldest = seen.iter().min_by_key(|(_, (_, at))| *at);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                seen.remove(&oldest);
            }
        }
        let last = seen
            .entry(client.to_string())
            .or_insert((0, Instant::now()));
        let new = k > last.0;
        *last = (k.max(last.0), Instant::now());
        new
    }

    fn tidy(&self, idle: Duration) -> bool {
        let mut chats = lock(&self.chats);
        for chat in chats.iter() {
            chat.rest(idle);
        }
        chats.retain(|c| !c.done());
        !chats.is_empty()
    }
}

async fn serve() -> anyhow::Result<()> {
    let dir = folder()?;
    let guard = std::fs::File::create(dir.join("lock"))?;
    let until = Instant::now() + LEAVING;
    while guard.try_lock().is_err() {
        if Instant::now() > until {
            anyhow::bail!("gray serve is already running");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let door = door(&dir);
    let _ = std::fs::remove_file(&door);
    let _ = std::fs::remove_dir_all(dir.join("scratch"));
    let listener = UnixListener::bind(&door)
        .with_context(|| format!("cannot listen on {}", door.display()))?;
    std::fs::set_permissions(&door, std::fs::Permissions::from_mode(0o600))?;
    let hub = Arc::new(Hub {
        env_id: environment_id(&dir),
        boot: uuid::Uuid::new_v4().to_string(),
        program: std::env::current_exe()?,
        chats: Mutex::default(),
        seen: Mutex::default(),
        links: AtomicUsize::new(0),
        done: Mutex::default(),
    });
    let idle = idle();
    let mut quiet = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            came = listener.accept() => {
                let Ok((stream, _)) = came else { continue };
                hub.links.fetch_add(1, Ordering::SeqCst);
                let hub = hub.clone();
                tokio::spawn(async move {
                    let stop = answer(&hub, stream).await.unwrap_or(false);
                    hub.links.fetch_sub(1, Ordering::SeqCst);
                    if stop {
                        std::process::exit(0);
                    }
                });
            }
            _ = tick.tick() => {
                if hub.tidy(idle) || hub.links.load(Ordering::SeqCst) > 0 {
                    quiet = Instant::now();
                }
                if quiet.elapsed() >= idle {
                    let _ = std::fs::remove_file(&door);
                    return Ok(());
                }
            }
            _ = tokio::signal::ctrl_c() => {
                let _ = std::fs::remove_file(&door);
                return Ok(());
            }
        }
    }
}

fn line(row: &Value) -> Vec<u8> {
    let mut bytes = row.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}

fn answered(said: anyhow::Result<Value>) -> Value {
    match said {
        Ok(mut row) => {
            row["ok"] = json!(true);
            row
        }
        Err(e) => json!({"ok": false, "error": format!("{e:#}")}),
    }
}

async fn answer(hub: &Arc<Hub>, stream: UnixStream) -> anyhow::Result<bool> {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let hello = json!({
        "type": "serve",
        "serve": SPEAKS,
        "version": env!("CARGO_PKG_VERSION"),
        "env_id": hub.env_id,
        "boot": hub.boot,
        "near": true,
        "home": gray_core::paths::user_home(),
    });
    write.write_all(&line(&hello)).await?;
    while let Some(said) = lines.next_line().await? {
        let Ok(asked) = serde_json::from_str::<Value>(&said) else {
            write
                .write_all(&line(&json!({"ok": false, "error": "not JSON"})))
                .await?;
            continue;
        };
        match asked["op"].as_str().unwrap_or_default() {
            "attach" => {
                let (chat, known) = hub.chat(&asked);
                let done = chat::stream(hub, &chat, known, &asked, &mut lines, &mut write).await;
                chat.leave();
                done?;
                return Ok(false);
            }
            "retire" => {
                let busy = !lock(&hub.chats).is_empty() || hub.links.load(Ordering::SeqCst) > 1;
                write
                    .write_all(&line(&json!({"ok": true, "retired": !busy})))
                    .await?;
                if !busy {
                    if let Ok(dir) = folder() {
                        let _ = std::fs::remove_file(door(&dir));
                    }
                    return Ok(true);
                }
            }
            _ => {
                let said = match asked["once"].as_str().map(|id| hub.once(id)) {
                    Some(kept) => kept.get_or_init(|| look_or_do(hub, asked)).await.clone(),
                    None => look_or_do(hub, asked).await,
                };
                write.write_all(&line(&said)).await?;
            }
        }
    }
    Ok(false)
}

async fn look_or_do(hub: &Hub, asked: Value) -> Value {
    answered(match asked["op"].as_str().unwrap_or_default() {
        "sessions" => sessions(hub, &asked).await,
        "held" => Ok(held(hub)),
        "query" => chat::query(&hub.program, &asked).await,
        "put" => aside(move || deeds::put(&asked)).await,
        "rename" => deeds::rename(&asked).await,
        "export" => deeds::export(&asked).await,
        "fork" => deeds::fork(hub, &asked).await,
        "subagents" => deeds::subagents(hub, &asked).await,
        "subagent" => deeds::subagent(hub, &asked).await,
        _ => aside(move || look::answer(&asked)).await,
    })
}

async fn aside(
    work: impl FnOnce() -> anyhow::Result<Value> + Send + 'static,
) -> anyhow::Result<Value> {
    tokio::task::spawn_blocking(work).await?
}

fn held(hub: &Hub) -> Value {
    let chats = lock(&hub.chats);
    let rows: Vec<Value> = chats.iter().filter_map(|c| c.held()).collect();
    json!({"held": rows})
}

async fn sessions(hub: &Hub, asked: &Value) -> anyhow::Result<Value> {
    let root = default_root().context("there is no place for saved chats")?;
    let limit = asked["limit"].as_u64().unwrap_or(200) as usize;
    let found = JsonlSessionStore::new(root)
        .latest_chats(None, limit, |s| {
            !crate::resume::is_empty_session(s) && !crate::resume::is_auxiliary_session(s)
        })
        .await;
    let live: Vec<_> = lock(&hub.chats)
        .iter()
        .filter_map(|c| c.working())
        .collect();
    let asking: Vec<&String> = live.iter().filter(|c| c.2).map(|c| &c.0).collect();
    let open: HashMap<&String, bool> = live.iter().map(|c| (&c.0, c.1)).collect();
    Ok(json!({"sessions": found, "open": open, "asking": asking}))
}

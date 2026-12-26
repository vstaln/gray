use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gray_core::event::Usage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::providers::ProviderRegistry;

const CACHE_VERSION: u32 = 1;
const BUDGET: Duration = Duration::from_millis(1500);
const TAIL: usize = 1024;
const HEAD: usize = 256;
const EFFORTS: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

static ACCOUNT: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn served_by(account: Option<String>) {
    *ACCOUNT.lock().unwrap_or_else(|e| e.into_inner()) = account;
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Tokens {
    input: u64,
    read: u64,
    write: u64,
    output: u64,
}

impl Tokens {
    fn of(usage: &Usage) -> Self {
        let read = usage.cache_read_input_tokens.max(usage.cached_tokens) as u64;
        let write = usage.cache_write_input_tokens as u64;
        Self {
            input: (usage.input_tokens as u64).max(read + write),
            read,
            write,
            output: usage.output_tokens as u64,
        }
    }

    fn cost(&self, model: &str) -> Option<f64> {
        let usage = Usage {
            input_tokens: self.input as usize,
            output_tokens: self.output as usize,
            cached_tokens: self.read as usize,
            non_cached_input_tokens: self.input.saturating_sub(self.read + self.write) as usize,
            cache_read_input_tokens: self.read as usize,
            cache_write_input_tokens: self.write as usize,
            ..Usage::default()
        };
        if model.ends_with(":free") {
            return Some(0.);
        }
        names(model).find_map(|name| crate::setup::turn_cost(&usage, &name))
    }
}

fn names(model: &str) -> impl Iterator<Item = String> {
    let model = model.split('[').next().unwrap_or(model);
    let plain = model.rsplit(['/', ':']).next().unwrap_or(model);
    let mut out = vec![model.to_string(), plain.to_string()];
    if let Some((base, effort)) = plain.rsplit_once('-')
        && EFFORTS.contains(&effort)
    {
        out.push(base.to_string());
    }
    let dashed: Vec<String> = out.iter().map(|name| name.replace('.', "-")).collect();
    out.extend(dashed);
    out.into_iter()
}

#[derive(Clone, Serialize, Deserialize)]
struct Turn {
    at: u64,
    session: String,
    #[serde(default)]
    model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(default, skip_serializing_if = "gray_core::is_false")]
    helper: bool,
    #[serde(flatten)]
    tokens: Tokens,
}

fn ledger() -> Option<PathBuf> {
    gray_core::paths::gray_home().map(|home| home.join("spend.jsonl"))
}

pub(crate) fn record(session: &str, provider: &str, model: &str, usage: Option<Usage>) {
    let Some(usage) = usage.filter(Usage::any) else {
        return;
    };
    let turn = Turn {
        at: gray_core::time::now_millis(),
        session: session.to_string(),
        model: model.to_string(),
        provider: provider.to_string(),
        account: ACCOUNT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|_| provider.contains(':')),
        helper: crate::session_store::session_origin_from_env().is_some(),
        tokens: Tokens::of(&usage),
    };
    let saved = || -> Option<()> {
        let mut line = serde_json::to_vec(&turn).ok()?;
        line.push(b'\n');
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(ledger()?).ok()?.write_all(&line).ok()
    };
    if saved().is_none() {
        log::warn!(target: "gray_spend", "could not note what this turn used");
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Chat {
    len: u64,
    model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(default, skip_serializing_if = "gray_core::is_false")]
    helper: bool,
    turns: Vec<(u64, u64, u64, u64, u64)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    version: u32,
    chats: BTreeMap<String, Chat>,
}

#[derive(Deserialize)]
struct Tail {
    usage: Usage,
}

fn stamped(line: &[u8]) -> Option<u64> {
    let head = std::str::from_utf8(&line[..line.len().min(HEAD)])
        .or_else(|e| std::str::from_utf8(&line[..e.valid_up_to()]))
        .ok()?;
    let rest = head.split_once("\"timestamp\":")?.1;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    rest[..digits].parse().ok()
}

fn turn_in(line: &[u8]) -> Option<(u64, Tokens)> {
    const MARK: &[u8] = b",\"usage\":{";
    let tail = &line[line.len().saturating_sub(TAIL)..];
    let from = tail.windows(MARK.len()).rposition(|part| part == MARK)?;
    let mut said = vec![b'{'];
    said.extend_from_slice(tail[from + 1..].trim_ascii_end());
    let Tail { usage } = serde_json::from_slice(&said).ok()?;
    usage.any().then_some(())?;
    Some((stamped(line)?, Tokens::of(&usage)))
}

fn read_on(path: &Path, chat: &mut Chat) -> std::io::Result<()> {
    let len = std::fs::metadata(path)?.len();
    if len < chat.len {
        *chat = Chat::default();
    }
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(chat.len))?;
    let mut lines = BufReader::with_capacity(1 << 18, file);
    let mut line = Vec::new();
    let mut had: HashSet<_> = chat.turns.iter().copied().collect();
    loop {
        line.clear();
        let took = lines.read_until(b'\n', &mut line)?;
        if took == 0 || line.last() != Some(&b'\n') {
            break;
        }
        if chat.len == 0 {
            let head: Value = serde_json::from_slice(&line).unwrap_or_default();
            chat.model = head["model"].as_str().unwrap_or_default().to_string();
            chat.helper = head["origin"].is_string();
        }
        chat.len += took as u64;
        if let Some((at, t)) = turn_in(&line) {
            let turn = (at, t.input, t.read, t.write, t.output);
            if had.insert(turn) {
                chat.turns.push(turn);
            }
        }
    }
    let beside = |end: &str| -> Value {
        std::fs::read(path.with_extension(end))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default()
    };
    if chat.provider.is_empty() {
        let saved = beside("system.json");
        if let Some(provider) = saved["provider_id"].as_str()
            && saved["model"] == chat.model.as_str()
        {
            chat.provider = provider.to_string();
        }
    }
    if chat.account.is_none() {
        chat.account = beside("account")["label"].as_str().map(str::to_string);
    }
    Ok(())
}

fn cache_path(home: &Path) -> PathBuf {
    home.join("cache").join("spend.json")
}

fn catch_up(home: &Path) -> (Cache, usize) {
    let path = cache_path(home);
    let mut cache = std::fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Cache>(&raw).ok())
        .filter(|cache| cache.version == CACHE_VERSION)
        .unwrap_or_default();
    cache.version = CACHE_VERSION;
    let files = std::fs::read_dir(home.join("sessions"));
    let mut waiting: Vec<_> = files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            path.extension().filter(|end| *end == "jsonl")?;
            let id = path.file_stem()?.to_str()?.to_string();
            let meta = entry.metadata().ok()?;
            let known = cache.chats.get(&id).is_some_and(|c| c.len == meta.len());
            (!known).then_some((meta.modified().ok()?, id, path))
        })
        .collect();
    waiting.sort_by_key(|(changed, ..)| std::cmp::Reverse(*changed));
    let begun = Instant::now();
    let mut done = 0;
    for (_, id, path) in &waiting {
        if begun.elapsed() > BUDGET {
            break;
        }
        let chat = cache.chats.entry(id.clone()).or_default();
        if let Err(e) = read_on(path, chat) {
            log::debug!(target: "gray_spend", "could not read a chat's use: {e}");
        }
        done += 1;
    }
    if done > 0
        && let Ok(raw) = serde_json::to_vec(&cache)
        && std::fs::create_dir_all(home.join("cache")).is_ok()
        && let Err(e) = crate::util::replace_file(&path, raw)
    {
        log::warn!(target: "gray_spend", "could not keep the use of saved chats: {e}");
    }
    (cache, waiting.len() - done)
}

fn noted() -> Vec<Turn> {
    let raw = ledger().and_then(|path| std::fs::read(path).ok());
    raw.unwrap_or_default()
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Kind {
    day: String,
    model: String,
    provider: String,
    account: Option<String>,
    helper: bool,
}

#[derive(Default)]
struct Sum {
    tokens: Tokens,
    turns: u64,
    cost: Option<f64>,
}

fn day(at: u64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp_millis(at as i64)?;
    let here = at.with_timezone(&chrono::Local);
    Some(here.format("%Y-%m-%d").to_string())
}

fn add_up(cache: Cache, noted: Vec<Turn>) -> BTreeMap<Kind, Sum> {
    let mut left: HashMap<(String, Tokens), usize> = HashMap::new();
    for turn in &noted {
        *left.entry((turn.session.clone(), turn.tokens)).or_default() += 1;
    }
    let mut had = HashSet::new();
    let mut turns = noted;
    for (session, chat) in cache.chats {
        for (at, input, read, write, output) in chat.turns {
            let tokens = Tokens {
                input,
                read,
                write,
                output,
            };
            if let Some(n) = left.get_mut(&(session.clone(), tokens)).filter(|n| **n > 0) {
                *n -= 1;
                continue;
            }
            if had.insert((at, tokens)) {
                turns.push(Turn {
                    at,
                    session: session.clone(),
                    model: chat.model.clone(),
                    provider: chat.provider.clone(),
                    account: chat.account.clone(),
                    helper: chat.helper,
                    tokens,
                });
            }
        }
    }
    let mut sums: BTreeMap<Kind, Sum> = BTreeMap::new();
    for turn in turns {
        let Some(day) = day(turn.at) else {
            continue;
        };
        let cost = turn.tokens.cost(&turn.model);
        let kind = Kind {
            day,
            model: turn.model,
            provider: turn.provider,
            account: turn.account,
            helper: turn.helper,
        };
        let sum = sums.entry(kind).or_default();
        sum.turns += 1;
        sum.tokens.input += turn.tokens.input;
        sum.tokens.read += turn.tokens.read;
        sum.tokens.write += turn.tokens.write;
        sum.tokens.output += turn.tokens.output;
        if let Some(cost) = cost {
            *sum.cost.get_or_insert_default() += cost;
        }
    }
    sums
}

fn subscribed(name: &str) -> bool {
    let name = name.to_lowercase();
    let words = ["subscription", "plan", "sign-in", "login"];
    words.iter().any(|word| name.contains(word))
}

fn plan(provider: &str, known: Option<bool>) -> Option<bool> {
    match known {
        Some(paid) => Some(paid),
        None if provider.is_empty() => None,
        None if subscribed(provider) => Some(true),
        None => (!provider.contains(':')).then_some(false),
    }
}

fn plans(home: &Path) -> HashMap<String, (String, bool)> {
    let registry = ProviderRegistry::load_cached(home);
    let mut out = HashMap::new();
    for installed in registry.installed() {
        let paid = subscribed(&installed.provider.id)
            || subscribed(&installed.provider.name)
            || installed.auth_method.kind == "oauth";
        let entry: &mut (String, bool) = out
            .entry(installed.provider_id())
            .or_insert_with(|| (installed.provider.name.clone(), false));
        entry.1 |= paid;
    }
    out
}

pub(crate) async fn read() -> Result<Value, String> {
    let home = gray_core::paths::gray_home().ok_or("Gray has no home folder")?;
    crate::setup::fetch_openrouter_catalog().await;
    tokio::task::spawn_blocking(move || {
        let (cache, left) = catch_up(&home);
        let plans = plans(&home);
        let rows: Vec<Value> = add_up(cache, noted())
            .into_iter()
            .map(|(kind, sum)| {
                let known = plans.get(&kind.provider);
                json!({
                    "day": kind.day,
                    "model": kind.model,
                    "provider": kind.provider,
                    "provider_name": known.map(|p| &p.0),
                    "plan": plan(&kind.provider, known.map(|p| p.1)),
                    "account": kind.account,
                    "helper": kind.helper,
                    "turns": sum.turns,
                    "input_tokens": sum.tokens.input,
                    "cache_read_tokens": sum.tokens.read,
                    "cache_write_tokens": sum.tokens.write,
                    "output_tokens": sum.tokens.output,
                    "cost_usd": sum.cost,
                })
            })
            .collect();
        json!({"rows": rows, "left": left})
    })
    .await
    .map_err(|e| e.to_string())
}

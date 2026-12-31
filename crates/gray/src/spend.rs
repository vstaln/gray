use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
static SERVING: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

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

    fn cost(&self, model: &str, life: Duration, one_request: bool) -> Option<f64> {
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
        names(model)
            .find_map(|name| crate::setup::context::request_cost(&usage, &name, life, one_request))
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
    let family = plain.strip_prefix("claude-").unwrap_or(plain);
    out.push(format!("claude-{family}-latest"));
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
    #[serde(default, skip_serializing_if = "gray_core::is_false")]
    request: bool,
    #[serde(flatten)]
    tokens: Tokens,
}

fn ledger() -> Option<PathBuf> {
    gray_core::paths::gray_home().map(|home| home.join("spend.jsonl"))
}

pub(crate) fn record(session: &str, provider: &str, model: &str, usage: Option<Usage>) {
    if let Some(usage) = usage.filter(Usage::any) {
        note(session, provider, model, &usage, false);
    }
}

pub(crate) fn follow(model: &str, provider: &str) {
    let mut serving = SERVING.lock().unwrap_or_else(|e| e.into_inner());
    serving.retain(|(known, _)| known != model);
    serving.push((model.to_string(), provider.to_string()));
    gray_core::event::set_request_sink(requested);
}

fn requested(usage: &Usage, model: &str, session: Option<&str>) {
    let provider = {
        let serving = SERVING.lock().unwrap_or_else(|e| e.into_inner());
        let same = serving.iter().find(|(known, _)| known == model);
        same.or(serving.last())
            .map(|(_, provider)| provider.clone())
    };
    let own = std::env::var("GRAY_SESSION_ID").unwrap_or_default();
    note(
        session.unwrap_or(&own),
        &provider.unwrap_or_default(),
        model,
        usage,
        true,
    );
}

fn note(session: &str, provider: &str, model: &str, usage: &Usage, request: bool) {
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
        helper: gray_sessions::session_store::session_origin_from_env().is_some(),
        request,
        tokens: Tokens::of(usage),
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

fn add_up(
    cache: Cache,
    noted: Vec<Turn>,
    lives: &HashMap<String, Duration>,
) -> BTreeMap<Kind, Sum> {
    let (mut requests, noted): (Vec<Turn>, Vec<Turn>) = noted.into_iter().partition(|t| t.request);
    requests.sort_by_key(|t| t.at);
    let mut asked: HashMap<String, BTreeSet<u64>> = HashMap::new();
    for turn in &requests {
        let at = asked.entry(turn.session.clone()).or_default();
        at.insert(turn.at);
    }
    let mut left: HashMap<(String, Tokens), usize> = HashMap::new();
    let mut ends: HashMap<String, BTreeSet<u64>> = HashMap::new();
    for turn in &noted {
        *left.entry((turn.session.clone(), turn.tokens)).or_default() += 1;
        ends.entry(turn.session.clone())
            .or_default()
            .insert(turn.at);
    }
    let mut had = HashSet::new();
    let mut old: Vec<Turn> = Vec::new();
    for (session, chat) in cache.chats {
        let mut last = None;
        for (at, input, read, write, output) in chat.turns {
            let tokens = Tokens {
                input,
                read,
                write,
                output,
            };
            let again = last.replace(tokens) == Some(tokens);
            let same = left.get_mut(&(session.clone(), tokens)).filter(|n| **n > 0);
            if let Some(n) = same {
                *n -= 1;
                had.insert((at, tokens));
                continue;
            }
            if again {
                continue;
            }
            ends.entry(session.clone()).or_default().insert(at);
            old.push(Turn {
                at,
                session: session.clone(),
                model: chat.model.clone(),
                provider: chat.provider.clone(),
                account: chat.account.clone(),
                helper: chat.helper,
                request: false,
                tokens,
            });
        }
    }
    let covered = |turn: &Turn| {
        let Some(asked) = asked.get(&turn.session) else {
            return false;
        };
        let before = ends[&turn.session].range(..turn.at).next_back();
        let from = before.map_or(0, |at| at + 1);
        asked.range(from..=turn.at).next().is_some()
    };
    had.extend(old.iter().filter(|t| covered(t)).map(|t| (t.at, t.tokens)));
    let mut turns: Vec<Turn> = noted.into_iter().filter(|t| !covered(t)).collect();
    turns.extend(old.into_iter().filter(|t| had.insert((t.at, t.tokens))));
    turns.extend(requests);
    let mut begun = HashSet::new();
    let mut sums: BTreeMap<Kind, Sum> = BTreeMap::new();
    for turn in turns {
        let Some(day) = day(turn.at) else {
            continue;
        };
        let life = lives.get(&turn.provider).copied().unwrap_or_default();
        let cost = turn.tokens.cost(&turn.model, life, turn.request);
        let counts = !turn.request || {
            let ends = ends.get(&turn.session);
            let end = ends.and_then(|ends| ends.range(turn.at..).next().copied());
            begun.insert((turn.session.clone(), end))
        };
        let kind = Kind {
            day,
            model: turn.model,
            provider: turn.provider,
            account: turn.account,
            helper: turn.helper,
        };
        let sum = sums.entry(kind).or_default();
        sum.turns += u64::from(counts);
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

fn lives(registry: &ProviderRegistry) -> HashMap<String, Duration> {
    let installed = registry.installed().into_iter();
    installed
        .filter_map(|installed| {
            let secs = installed.provider.transport.request.cache_ttl_secs?;
            Some((installed.provider_id(), Duration::from_secs(secs)))
        })
        .collect()
}

fn plans(registry: &ProviderRegistry) -> HashMap<String, (String, bool)> {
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
        let registry = ProviderRegistry::load_cached(&home);
        let plans = plans(&registry);
        let rows: Vec<Value> = add_up(cache, noted(), &lives(&registry))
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

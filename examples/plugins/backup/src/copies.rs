use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{Datelike, Local, NaiveDateTime};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::home::{files, folder, home, keep, mine, now, put, settings, text_of};

const BEFORE: &str = "-before";
const BIGGEST: u64 = 500_000_000;

pub type Rows = BTreeMap<String, Row>;

#[derive(Serialize, Deserialize, Clone)]
pub struct Row {
    pub sha: String,
    pub size: u64,
    changed: u64,
    #[serde(default = "private")]
    pub mode: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Copy {
    version: u32,
    pub name: String,
    pub why: String,
    pub files: Rows,
}

pub struct Done {
    pub name: Option<String>,
    pub skipped: Vec<String>,
    pub added: u64,
}

fn private() -> u32 {
    0o600
}

fn secret(name: &str) -> bool {
    let name = name.to_lowercase();
    ["key", "token", "secret", "password", "credential"]
        .iter()
        .any(|one| name.contains(one))
}

fn without_keys(said: Value) -> Value {
    match said {
        Value::Object(rows) => rows
            .into_iter()
            .filter(|(name, _)| !secret(name))
            .map(|(name, value)| (name, without_keys(value)))
            .collect(),
        Value::Array(rows) => rows.into_iter().map(without_keys).collect(),
        said => said,
    }
}

pub fn with_keys_of(now: Option<Value>, copied: &[u8]) -> Result<Vec<u8>, String> {
    let mut said: Value = serde_json::from_slice(copied).map_err(text_of)?;
    if let (Some(Value::Object(now)), Some(said)) = (now, said.as_object_mut()) {
        said.extend(now.into_iter().filter(|(name, _)| secret(name)));
    }
    serde_json::to_vec_pretty(&said).map_err(text_of)
}

pub fn contents(path: &str, file: &Path) -> Option<Vec<u8>> {
    let mut data = fs::read(file).ok()?;
    if path == "config.json" {
        return serde_json::to_vec_pretty(&without_keys(serde_json::from_slice(&data).ok()?)).ok();
    }
    if path.ends_with(".jsonl") {
        data.truncate(
            data.iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |at| at + 1),
        );
    }
    Some(data)
}

pub fn names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder().join("copies"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            Some(
                entry
                    .file_name()
                    .to_str()?
                    .strip_suffix(".json")?
                    .to_string(),
            )
        })
        .filter(|name| when(name).is_some())
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    names
}

pub fn latest() -> Option<Copy> {
    let name = names().into_iter().find(|name| !name.contains(BEFORE))?;
    copy(&name).ok()
}

fn file_of(name: &str) -> PathBuf {
    folder().join("copies").join(format!("{name}.json"))
}

pub fn copy(name: &str) -> Result<Copy, String> {
    if name == "latest"
        && let Some(copy) = latest()
    {
        return Ok(copy);
    }
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let read = || serde_json::from_slice(&fs::read(file_of(name)).ok()?).ok();
    plain
        .then(read)
        .flatten()
        .ok_or_else(|| format!("there is no copy named {name:?}"))
}

pub fn drop_copy(name: &str) {
    let _ = fs::remove_file(file_of(name));
}

fn blob(sha: &str) -> PathBuf {
    folder()
        .join("files")
        .join(sha.get(..2).unwrap_or("00"))
        .join(format!("{sha}.gz"))
}

fn blobs() -> Vec<PathBuf> {
    let inside = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten();
    inside(folder().join("files"))
        .flat_map(|entry| inside(entry.path()))
        .map(|entry| entry.path())
        .filter(|file| file.extension().is_some_and(|end| end == "gz"))
        .collect()
}

pub fn used() -> u64 {
    blobs()
        .iter()
        .filter_map(|file| fs::metadata(file).ok())
        .map(|about| about.len())
        .sum()
}

pub fn when(name: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(name.get(..17)?, "%Y-%m-%d-%H%M%S").ok()
}

fn sum(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn alone() -> Result<fs::File, String> {
    fs::create_dir_all(mine()).map_err(text_of)?;
    let lock = fs::File::create(mine().join("running.lock")).map_err(text_of)?;
    match lock.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err("a copy is being made right now".into()),
        _ => Ok(lock),
    }
}

pub fn back_up(why: &str) -> Result<Done, String> {
    let _alone = alone()?;
    let done = copy_all(why, false)?;
    keep(|said| (said.last, said.trouble) = (now(), None))?;
    tidy()?;
    Ok(done)
}

pub fn write_copy(why: &str, files: Rows, before: bool) -> Result<String, String> {
    let mut name = Local::now().format("%Y-%m-%d-%H%M%S").to_string();
    if before {
        name += BEFORE;
    }
    while file_of(&name).exists() {
        name += "-2";
    }
    let copy = Copy {
        version: 1,
        name: name.clone(),
        why: why.into(),
        files,
    };
    put(
        &file_of(&name),
        &serde_json::to_vec(&copy).map_err(text_of)?,
        0o600,
    )?;
    Ok(name)
}

pub fn copy_all(why: &str, before: bool) -> Result<Done, String> {
    if settings().folder.is_some_and(|folder| !folder.is_dir()) {
        return Err(format!(
            "{} is not there. Is its disk connected?",
            folder().display()
        ));
    }
    let last = names().first().and_then(|name| copy(name).ok());
    let old = last.map_or(Rows::new(), |copy| copy.files);
    let (mut kept, mut skipped, mut added) = (Rows::new(), Vec::new(), 0);
    for (path, file) in files() {
        let Ok(about) = fs::metadata(&file) else {
            skipped.push(path);
            continue;
        };
        let changed = about
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let changed = changed.map_or(0, |since| since.as_nanos() as u64);
        let same = |row: &&Row| {
            row.size == about.len() && row.changed == changed && blob(&row.sha).is_file()
        };
        if let Some(row) = old.get(&path).filter(same) {
            kept.insert(path, row.clone());
            continue;
        }
        let data = (about.len() <= BIGGEST)
            .then(|| contents(&path, &file))
            .flatten();
        let Some(data) = data else {
            skipped.push(path);
            continue;
        };
        let sha = sum(&data);
        if !blob(&sha).is_file() {
            let mut pack = GzEncoder::new(Vec::new(), Compression::default());
            let packed = pack
                .write_all(&data)
                .and_then(|_| pack.finish())
                .map_err(text_of)?;
            put(&blob(&sha), &packed, 0o600)?;
            added += packed.len() as u64;
        }
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o777;
        #[cfg(not(unix))]
        let mode = private();
        kept.insert(
            path,
            Row {
                sha,
                size: about.len(),
                changed,
                mode,
            },
        );
    }
    if kept.is_empty() {
        return Err(format!("there is nothing to copy in {}", home().display()));
    }
    let same = |latest: Copy| {
        latest.files.len() == kept.len()
            && latest
                .files
                .iter()
                .zip(&kept)
                .all(|(a, b)| a.0 == b.0 && a.1.sha == b.1.sha)
    };
    if !before && latest().is_some_and(same) {
        return Ok(Done {
            name: None,
            skipped,
            added: 0,
        });
    }
    let name = write_copy(why, kept, before)?;
    Ok(Done {
        name: Some(name),
        skipped,
        added,
    })
}

fn tidy() -> Result<(), String> {
    let (today, mut seen, mut drop) = (Local::now().naive_local(), HashSet::new(), Vec::new());
    for name in names() {
        let Some(made) = when(&name) else { continue };
        let age = (today - made).num_days();
        if name.contains(BEFORE) {
            if age >= 14 {
                drop.push(name);
            }
            continue;
        }
        let week = made.iso_week();
        let slot = match age {
            ..2 => name.clone(),
            2..14 => made.format("%Y-%m-%d").to_string(),
            14..92 => format!("{} week {}", week.year(), week.week()),
            _ => made.format("%Y-%m").to_string(),
        };
        if !seen.insert(slot) {
            drop.push(name);
        }
    }
    if drop.is_empty() {
        return Ok(());
    }
    drop.iter().for_each(|name| drop_copy(name));
    let mut used = HashSet::new();
    for name in names() {
        let Ok(copy) = copy(&name) else { return Ok(()) };
        used.extend(copy.files.into_values().map(|row| row.sha));
    }
    for file in blobs() {
        if file
            .file_stem()
            .and_then(|sha| sha.to_str())
            .is_some_and(|sha| !used.contains(sha))
        {
            let _ = fs::remove_file(file);
        }
    }
    Ok(())
}

pub fn unpack(path: &str, row: &Row) -> Result<Vec<u8>, String> {
    let (packed, mut data) = (fs::read(blob(&row.sha)), Vec::new());
    packed
        .and_then(|packed| GzDecoder::new(&packed[..]).read_to_end(&mut data))
        .map_err(|e| format!("the copy of {path} can't be read, so nothing was changed: {e}"))?;
    match sum(&data) == row.sha {
        true => Ok(data),
        false => Err(format!(
            "the copy of {path} is damaged, so nothing was changed"
        )),
    }
}

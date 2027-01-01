use super::*;

fn json_line(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}

#[derive(Default)]
struct DiskFlush {
    running: bool,
    waiting: Option<std::fs::File>,
    failed: Option<std::io::Error>,
}

static DISK_FLUSHES: std::sync::Mutex<std::collections::BTreeMap<PathBuf, DiskFlush>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn flush_soon(path: &Path, file: std::fs::File) {
    let Ok(mut flushes) = DISK_FLUSHES.lock() else {
        return;
    };
    let flush = flushes.entry(path.to_path_buf()).or_default();
    if flush.running {
        flush.waiting = Some(file);
        return;
    }
    flush.running = true;
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = file;
        loop {
            let done = file.sync_all();
            let Ok(mut flushes) = DISK_FLUSHES.lock() else {
                return;
            };
            let Some(flush) = flushes.get_mut(&path) else {
                return;
            };
            if let Err(error) = done {
                log::warn!(target: "gray_session", "{}: {error}", path.display());
                flush.failed = Some(error);
            }
            match flush.waiting.take() {
                Some(next) => file = next,
                None => {
                    flush.running = false;
                    if flush.failed.is_none() {
                        flushes.remove(&path);
                    }
                    return;
                }
            }
        }
    });
}

fn last_flush(path: &Path) -> std::io::Result<()> {
    let failed = DISK_FLUSHES
        .lock()
        .ok()
        .and_then(|mut flushes| flushes.get_mut(path)?.failed.take());
    failed.map_or(Ok(()), Err)
}

struct SessionSnapshot {
    meta: SessionMeta,
    active: Vec<SessionEntry>,
    content: String,
    prefix_lines: usize,
}

impl JsonlSessionStore {
    pub async fn create(&self, meta: SessionMeta) -> Result<SessionId> {
        let _guard = self.lock.lock().await;
        let id = meta.id.clone();
        let path = self.session_path(&id)?;

        ensure_private_dir(&self.root_dir)?;

        let header = Header {
            version: SUPPORTED_SESSION_VERSION,
            id: meta.id,
            timestamp: meta.timestamp,
            cwd: meta.cwd,
            model: meta.model,
            origin: meta.origin,
        };

        let line = json_line(&header)?;

        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }
        match options.open(&path).await {
            Ok(mut file) => {
                use tokio::io::AsyncWriteExt;
                file.write_all(&line).await?;
                file.flush().await?;
                flush_soon(&path, file.into_std().await);
                tighten_file_mode(&path);

                if header.origin.is_none() {
                    self.remember(&id, &header.cwd).await;
                }
                Ok(id)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(SessionError::AlreadyExists(id))
            }
            Err(e) => Err(SessionError::Io(e)),
        }
    }

    pub(super) fn scan_entries(
        id: &SessionId,
        content: &str,
        path: &Path,
    ) -> Result<(u64, Option<u64>)> {
        let mut lines = content.lines().filter(|l| !l.trim().is_empty());
        if lines.next().is_none() {
            return Err(SessionError::NotFound(id.clone()));
        }
        if !content.ends_with('\n') {
            return Err(SessionError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "session has an incomplete tail; repair before appending",
            )));
        }
        let mut max_id: Option<u64> = None;
        let mut last_id: Option<u64> = None;
        for (n, line) in lines.enumerate() {
            let entry = serde_json::from_str::<SessionEntry>(line).map_err(|source| {
                SessionError::Corrupt {
                    path: path.to_path_buf(),

                    line: n + 2,
                    source,
                }
            })?;
            max_id = Some(max_id.map_or(entry.entry_id, |m| m.max(entry.entry_id)));
            last_id = Some(entry.entry_id);
        }
        Ok((max_id.map_or(0, |m| m + 1), last_id))
    }

    pub async fn append(&self, id: &SessionId, msg: &Message) -> Result<SessionEntryId> {
        self.append_with_usage_duration_and_context(id, msg, None, None, None)
            .await
    }

    pub async fn append_with_usage_duration_and_context(
        &self,
        id: &SessionId,
        msg: &Message,
        usage: Option<gray_core::event::Usage>,
        duration_ms: Option<u64>,
        context_tokens: Option<usize>,
    ) -> Result<SessionEntryId> {
        self.append_batch(
            id,
            std::slice::from_ref(msg),
            usage,
            duration_ms,
            context_tokens,
        )
        .await
    }

    pub async fn append_many(
        &self,
        id: &SessionId,
        msgs: &[Message],
        context_tokens: Option<usize>,
    ) -> Result<()> {
        if !msgs.is_empty() {
            self.append_batch(id, msgs, None, None, context_tokens)
                .await?;
        }
        Ok(())
    }

    async fn append_batch(
        &self,
        id: &SessionId,
        msgs: &[Message],
        usage: Option<gray_core::event::Usage>,
        duration_ms: Option<u64>,
        context_tokens: Option<usize>,
    ) -> Result<SessionEntryId> {
        let _lock_file = self.lock_session_file(id).await?;
        let mut tails = self.lock.lock().await;
        let path = self.session_path(id)?;
        last_flush(&path)?;
        let (mut next_id, mut parent_id) = match (tails.get(id.as_str()), AppendStamp::read(&path))
        {
            (Some(&(stamp, next, last)), Some(now)) if stamp == now => (next, last),
            _ => Self::next_ids_for_append(id, &path).await?,
        };

        let media = self.media_dir(id);
        let mut lines = Vec::new();
        for (i, msg) in msgs.iter().enumerate() {
            let is_last = i + 1 == msgs.len();
            let entry = SessionEntry {
                compaction_boundary: false,
                replayed_count: None,
                entry_id: next_id,
                parent_id,
                timestamp: now_millis(),
                message: store_media(&media, msg)?,
                usage: usage.filter(|_| is_last),
                duration_ms: duration_ms.filter(|_| is_last),
                context_tokens: context_tokens.filter(|_| is_last),
            };
            lines.append(&mut json_line(&entry)?);
            parent_id = Some(next_id);
            next_id += 1;
        }

        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .create(false)
            .open(&path)
            .await
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    SessionError::NotFound(id.clone())
                } else {
                    SessionError::Io(e)
                }
            })?;

        file.write_all(&lines).await?;
        file.flush().await?;
        flush_soon(&path, file.into_std().await);
        if let Some(stamp) = AppendStamp::read(&path) {
            tails.insert(id.as_str().to_string(), (stamp, next_id, parent_id));
        } else {
            tails.remove(id.as_str());
        }

        Ok(next_id - 1)
    }

    pub async fn append_compaction_replacement(
        &self,
        id: &SessionId,
        replacement: &[Message],
    ) -> Result<()> {
        self.append_replacement(id, replacement, replacement.len())
            .await
    }

    pub async fn append_replacement(
        &self,
        id: &SessionId,
        replacement: &[Message],
        replayed: usize,
    ) -> Result<()> {
        let _lock_file = self.lock_session_file(id).await?;
        let _guard = self.lock.lock().await;
        let path = self.session_path(id)?;

        let (mut next_id, mut parent_id) = Self::next_ids_for_append(id, &path).await?;
        let mut carried = match Self::read_session_text(&path).await? {
            Some((text, _)) => carried_meta(&text),
            None => Default::default(),
        };

        let mut out = Vec::new();
        let marker = Message::system(
            "compaction boundary: entries before this point are superseded; replay starts after it",
        );
        let now = now_millis();
        for (index, msg) in std::iter::once(&marker).chain(replacement).enumerate() {
            let boundary = index == 0;
            let (timestamp, usage, duration_ms) = carry_key(msg)
                .filter(|_| !boundary && index <= replayed)
                .and_then(|k| carried.get_mut(&k)?.pop_front())
                .unwrap_or((now, None, None));
            let entry = SessionEntry {
                compaction_boundary: boundary,
                replayed_count: boundary.then_some(replayed),
                entry_id: next_id,
                parent_id,
                timestamp,
                message: store_media(&self.media_dir(id), msg)?,
                usage,
                duration_ms,
                context_tokens: None,
            };
            serde_json::to_writer(&mut out, &entry)?;
            out.push(b'\n');
            parent_id = Some(next_id);
            next_id += 1;
        }

        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .create(false)
            .open(&path)
            .await
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    SessionError::NotFound(id.clone())
                } else {
                    SessionError::Io(e)
                }
            })?;

        file.write_all(&out).await?;
        file.flush().await?;
        file.sync_all().await?;
        tighten_file_mode(&path);

        Ok(())
    }

    pub(super) fn validate_loaded_graph(
        path: &Path,
        expected_id: &SessionId,
        header_line_num: usize,
        header: &Header,
        entries: &[SessionEntry],
        entry_line_nums: &[usize],
    ) -> Result<()> {
        use serde::de::Error as _;
        if header.version != SUPPORTED_SESSION_VERSION {
            return Err(SessionError::Corrupt {
                path: path.to_path_buf(),
                line: header_line_num,
                source: serde_json::Error::custom(format!(
                    "unsupported session version {} (expected {})",
                    header.version, SUPPORTED_SESSION_VERSION
                )),
            });
        }
        if header.id != *expected_id {
            return Err(SessionError::Corrupt {
                path: path.to_path_buf(),
                line: header_line_num,
                source: serde_json::Error::custom(format!(
                    "session id mismatch: filename '{}' != header id '{}'",
                    expected_id.as_str(),
                    header.id.as_str()
                )),
            });
        }
        let mut seen: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if let Some(prev) = seen.insert(entry.entry_id, i) {
                let _ = prev;
                return Err(SessionError::Corrupt {
                    path: path.to_path_buf(),
                    line: entry_line_nums.get(i).copied().unwrap_or(0),
                    source: serde_json::Error::custom(format!(
                        "duplicate entry id {}",
                        entry.entry_id
                    )),
                });
            }
        }
        let index_of = |eid: u64| seen.get(&eid).copied();
        for (i, entry) in entries.iter().enumerate() {
            let Some(parent) = entry.parent_id else {
                continue;
            };
            let line = entry_line_nums.get(i).copied().unwrap_or(0);
            if parent == entry.entry_id {
                return Err(SessionError::Corrupt {
                    path: path.to_path_buf(),
                    line,
                    source: serde_json::Error::custom(format!(
                        "parent cycle: entry {} is its own parent",
                        entry.entry_id
                    )),
                });
            }
            let Some(pi) = index_of(parent) else {
                return Err(SessionError::Corrupt {
                    path: path.to_path_buf(),
                    line,
                    source: serde_json::Error::custom(format!(
                        "missing parent {} for entry {}",
                        parent, entry.entry_id
                    )),
                });
            };
            if pi >= i {
                return Err(SessionError::Corrupt {
                    path: path.to_path_buf(),
                    line,
                    source: serde_json::Error::custom(format!(
                        "parent {} of entry {} must precede it (forward reference)",
                        parent, entry.entry_id
                    )),
                });
            }
        }
        Ok(())
    }

    pub async fn maintain(&self, id: &SessionId) -> Result<bool> {
        use std::io::{BufRead, Seek, SeekFrom, Write};
        let _lock_file = self.lock_session_file(id).await?;
        let _guard = self.lock.lock().await;
        let path = self.session_path(id)?;
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if file.metadata()?.len() < 8 * 1024 * 1024 {
            return Ok(false);
        }
        let mut reader = std::io::BufReader::new(file);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let header: Header = match serde_json::from_str(&line) {
            Ok(header) => header,
            Err(_) => return Ok(false),
        };
        if header.version != SUPPORTED_SESSION_VERSION || header.id != *id {
            return Ok(false);
        }
        let mut replacement = tempfile::NamedTempFile::new_in(&self.root_dir)?;
        serde_json::to_writer(&mut replacement, &header)?;
        writeln!(replacement)?;
        let header_end = replacement.stream_position()?;
        let mut previous = None;
        let mut next = 0u64;
        let mut boundary = false;
        loop {
            line.clear();

            let n = std::io::Read::take(&mut reader, 16 * 1024 * 1024 + 1).read_line(&mut line)?;
            if n == 0 {
                break;
            }
            if !line.ends_with('\n') || n > 16 * 1024 * 1024 {
                return Ok(false);
            }
            if line.trim().is_empty() {
                continue;
            }
            let mut entry: SessionEntry = match serde_json::from_str(&line) {
                Ok(entry) => entry,
                Err(_) => return Ok(false),
            };
            if entry.parent_id != previous || previous.is_some_and(|p| entry.entry_id <= p) {
                return Ok(false);
            }
            previous = Some(entry.entry_id);
            if entry.compaction_boundary {
                replacement.as_file().set_len(header_end)?;
                replacement.seek(SeekFrom::Start(header_end))?;
                next = 0;
                boundary = true;
                continue;
            }

            if !boundary {
                continue;
            }
            entry.entry_id = next;
            entry.parent_id = next.checked_sub(1);
            next += 1;
            entry.message = store_media(&self.media_dir(id), &entry.message)?.into_owned();
            serde_json::to_writer(&mut replacement, &entry)?;
            writeln!(replacement)?;
        }
        if !boundary {
            return Ok(false);
        }
        replacement.as_file().sync_all()?;
        self.archive_original(id, &path)?;
        replacement
            .persist(&path)
            .map_err(|e| SessionError::Io(e.error))?;
        Ok(true)
    }

    pub(super) fn archive_original(&self, id: &SessionId, path: &Path) -> Result<()> {
        let archive_dir = self.root_dir.join("archive");
        ensure_private_dir(&archive_dir)?;
        let mut archive = tempfile::Builder::new()
            .prefix(&format!("{}-", id.as_str()))
            .suffix(".jsonl")
            .tempfile_in(&archive_dir)?;
        std::io::copy(&mut std::fs::File::open(path)?, &mut archive)?;
        archive.as_file().sync_all()?;
        let _ = archive.keep().map_err(|e| SessionError::Io(e.error))?;
        Ok(())
    }

    pub async fn rewind(&self, id: &SessionId, keep: usize) -> Result<Vec<SessionEntry>> {
        use std::io::Write;

        let path = self.session_path(id)?;
        let expected = AppendStamp::read(&path);
        let _lock_file = self.lock_session_file(id).await?;
        let mut tails = self.lock.lock().await;
        if expected != AppendStamp::read(&path) {
            return Err(SessionError::Io(std::io::Error::other(
                "session changed while waiting to rewind; reload and try again",
            )));
        }
        let mut snapshot = self.load_locked(id, true).await?;
        if keep >= snapshot.active.len() {
            return Ok(Vec::new());
        }
        let dropped = snapshot.active.split_off(keep);
        let mut lines = snapshot
            .content
            .lines()
            .filter(|line| !line.trim().is_empty());
        let mut replacement = tempfile::NamedTempFile::new_in(&self.root_dir)?;
        for _ in 0..snapshot.prefix_lines + keep {
            let line = lines.next().ok_or_else(|| {
                SessionError::Io(std::io::Error::other("incomplete rewind snapshot"))
            })?;
            writeln!(replacement, "{line}")?;
        }
        replacement.as_file().sync_all()?;
        self.archive_original(id, &path)?;
        replacement
            .persist(&path)
            .map_err(|e| SessionError::Io(e.error))?;
        tails.remove(id.as_str());
        Ok(dropped)
    }

    pub async fn relocate(&self, id: &SessionId, cwd: &Path) -> Result<()> {
        use std::io::Write;

        let path = self.session_path(id)?;
        let _lock_file = self.lock_session_file(id).await?;
        let mut tails = self.lock.lock().await;
        let content = match std::fs::read(&path) {
            Ok(content) => content,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SessionError::NotFound(id.clone()));
            }
            Err(e) => return Err(e.into()),
        };
        let end = content.iter().position(|b| *b == b'\n');
        let (first, rest) = content.split_at(end.map_or(content.len(), |end| end + 1));
        let mut header: Header = serde_json::from_slice(first)?;
        header.cwd = cwd.to_path_buf();
        let mut replacement = tempfile::NamedTempFile::new_in(&self.root_dir)?;
        replacement.write_all(&json_line(&header)?)?;
        replacement.write_all(rest)?;
        replacement.as_file().sync_all()?;
        replacement
            .persist(&path)
            .map_err(|e| SessionError::Io(e.error))?;
        tails.remove(id.as_str());
        self.remember(id, &header.cwd).await;
        Ok(())
    }

    pub(super) async fn read_session_text(
        path: &Path,
    ) -> Result<Option<(String, Option<Vec<u8>>)>> {
        let bytes = match tokio::fs::read(path).await {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SessionError::Io(e)),
        };
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Some((text, None))),
            Err(error) => {
                let valid = error.utf8_error().valid_up_to();
                let rest = &error.as_bytes()[valid..];
                if rest.contains(&b'\n') {
                    return Err(SessionError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "session file contains invalid UTF-8 before the final record",
                    )));
                }
                let bytes = error.into_bytes();

                let prefix = std::str::from_utf8(&bytes[..valid])
                    .expect("prefix bounded by valid_up_to is valid UTF-8")
                    .to_owned();
                Ok(Some((prefix, Some(bytes))))
            }
        }
    }

    pub async fn load(&self, id: &SessionId) -> Result<(SessionMeta, Vec<SessionEntry>)> {
        let _lock_file = self.lock_session_file(id).await?;
        let _guard = self.lock.lock().await;
        let snapshot = self.load_locked(id, false).await?;
        Ok((snapshot.meta, snapshot.active))
    }

    pub async fn read_transcript(&self, id: &SessionId) -> Result<Vec<SessionEntry>> {
        Ok(self.read_transcript_with_model(id).await?.1)
    }

    pub async fn read_transcript_with_model(
        &self,
        id: &SessionId,
    ) -> Result<(Option<String>, Vec<SessionEntry>)> {
        let path = self.session_path(id)?;
        let Some((content, _)) = Self::read_session_text(&path).await? else {
            return Err(SessionError::NotFound(id.clone()));
        };
        let mut lines = content.lines();
        let model = lines
            .next()
            .and_then(|line| serde_json::from_str::<Header>(line).ok())
            .map(|h| h.model.trim().to_string())
            .filter(|m| !m.is_empty());
        let mut entries = parse_entries(&lines.collect::<Vec<_>>());
        let media_dir = self.media_dir(id);
        for entry in &mut entries {
            load_media(&media_dir, &mut entry.message.content);
        }
        Ok((model, entries))
    }

    async fn load_locked(&self, id: &SessionId, for_rewind: bool) -> Result<SessionSnapshot> {
        let path = self.session_path(id)?;
        let (content, raw) = match Self::read_session_text(&path).await? {
            Some(both) => both,
            None => return Err(SessionError::NotFound(id.clone())),
        };

        let all_lines: Vec<(usize, &str)> = content
            .lines()
            .enumerate()
            .map(|(idx, line)| (idx + 1, line))
            .filter(|(_, line)| !line.trim().is_empty())
            .collect();

        let (header_line_num, header_str) =
            all_lines.first().map(|&(n, s)| (n, s)).unwrap_or((1, ""));
        let header: Header = match serde_json::from_str(header_str) {
            Ok(h) => h,
            Err(e) => {
                Self::quarantine_corrupt_file(&path).await;
                return Err(SessionError::Corrupt {
                    path: path.clone(),
                    line: header_line_num,
                    source: e,
                });
            }
        };

        let mut damaged_tail = false;
        let entry_lines = &all_lines[1..];
        let parse =
            |lines: &[(usize, &str)]| -> Vec<std::result::Result<SessionEntry, serde_json::Error>> {
                lines
                    .iter()
                    .map(|(_, line_str)| serde_json::from_str::<SessionEntry>(line_str))
                    .collect()
            };
        let parsed = if content.len() > (1 << 21) {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
            let chunk = entry_lines.len().div_ceil(threads).max(1);
            std::thread::scope(|s| {
                let handles: Vec<_> = entry_lines
                    .chunks(chunk)
                    .map(|c| s.spawn(move || parse(c)))
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| h.join().expect("session parse thread"))
                    .collect()
            })
        } else {
            parse(entry_lines)
        };
        let mut entries = Vec::with_capacity(entry_lines.len());
        let mut entry_line_nums = Vec::with_capacity(entry_lines.len());

        for (idx, ((line_num, line), result)) in entry_lines.iter().zip(parsed).enumerate() {
            let is_final_line = idx == entry_lines.len() - 1;
            match result {
                Ok(entry) => {
                    entries.push(entry);
                    entry_line_nums.push(*line_num);
                }
                Err(e) => {
                    if is_final_line && (!for_rewind || content.ends_with(*line)) {
                        damaged_tail = true;
                        log::warn!(
                            "ignoring corrupt or torn final line in {}:{}: {}",
                            path.display(),
                            line_num,
                            e
                        );
                    } else {
                        return Err(SessionError::Corrupt {
                            path: path.clone(),
                            line: *line_num,
                            source: e,
                        });
                    }
                }
            }
        }

        Self::validate_loaded_graph(
            &path,
            id,
            header_line_num,
            &header,
            &entries,
            &entry_line_nums,
        )?;

        if damaged_tail || !content.ends_with('\n') {
            use std::io::Write;
            let mut backup = tempfile::Builder::new()
                .prefix("session-tail-backup-")
                .tempfile_in(&self.root_dir)?;
            backup.write_all(raw.as_deref().unwrap_or(content.as_bytes()))?;
            let (_, backup_path) = backup.keep().map_err(|e| SessionError::Io(e.error))?;
            let mut repaired = String::new();
            let keep = if damaged_tail {
                all_lines.len() - 1
            } else {
                all_lines.len()
            };
            for (_, line) in all_lines.iter().take(keep) {
                repaired.push_str(line);
                repaired.push('\n');
            }
            let mut replacement = tempfile::NamedTempFile::new_in(&self.root_dir)?;
            replacement.write_all(repaired.as_bytes())?;
            replacement.as_file().sync_all()?;
            replacement
                .persist(&path)
                .map_err(|e| SessionError::Io(e.error))?;
            log::warn!(
                "repaired session tail; original saved at {}",
                backup_path.display()
            );
        }

        let meta = SessionMeta {
            id: header.id,
            timestamp: header.timestamp,
            cwd: header.cwd.clone(),
            model: header.model,
            origin: header.origin,
        };
        if meta.origin.is_none() {
            self.remember(id, &meta.cwd).await;
        }

        let mut active = entries;
        let superseded = active
            .iter()
            .rposition(|e| e.compaction_boundary)
            .map_or(0, |i| i + 1);
        active.drain(..superseded);
        let media_dir = self.media_dir(id);
        for entry in &mut active {
            load_media(&media_dir, &mut entry.message.content);
        }
        Ok(SessionSnapshot {
            meta,
            active,
            content,
            prefix_lines: 1 + superseded,
        })
    }

    pub async fn list(&self) -> Vec<SessionSummary> {
        self.list_matching(None).await
    }

    pub async fn list_in(&self, cwd: &Path) -> Vec<SessionSummary> {
        self.list_matching(Some(cwd.to_path_buf())).await
    }

    pub(super) async fn list_matching(&self, cwd: Option<PathBuf>) -> Vec<SessionSummary> {
        let mut rx = self.scan(cwd, false);
        let mut summaries = Vec::new();
        while let Some(event) = rx.recv().await {
            match event {
                SessionScanEvent::Summary(s) => summaries.push(s),
                SessionScanEvent::Done => break,
                SessionScanEvent::Running(_) => {}
            }
        }

        summaries.sort_by(|a, b| {
            b.last_message_at
                .cmp(&a.last_message_at)
                .then_with(|| b.id.as_str().cmp(a.id.as_str()))
        });
        summaries
    }

    pub async fn session_ids(&self) -> Vec<SessionId> {
        let root = self.root_dir.clone();
        tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&root) else {
                return Vec::new();
            };
            entries
                .flatten()
                .filter_map(|e| {
                    let path = e.path();
                    if path.extension().and_then(|x| x.to_str()) != Some("jsonl") {
                        return None;
                    }
                    let stem = path.file_stem()?.to_str()?;
                    valid_session_id(stem).then(|| SessionId::new(stem))
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn latest_chats(
        &self,
        cwd: Option<PathBuf>,
        limit: usize,
        keep: impl Fn(&SessionSummary) -> bool + Send + 'static,
    ) -> Vec<SessionSummary> {
        if limit == 0 {
            return Vec::new();
        }
        let root = self.root_dir.clone();
        tokio::task::spawn_blocking(move || {
            let Ok((files, _)) = list_session_files(&root, None, false) else {
                return Vec::new();
            };
            let cwd = cwd.map(|c| c.canonicalize().unwrap_or(c));
            let cache = SummaryCache::none();
            let mut best: Vec<SessionSummary> = Vec::new();
            for (modified, path) in files {
                let modified_ms = modified
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                if best.len() >= limit
                    && best.last().is_none_or(|b| modified_ms < b.last_message_at)
                {
                    break;
                }
                if not_listed(&path, cwd.as_deref()) {
                    continue;
                }
                let Some(SessionFileRead::Summary(s)) =
                    summarize_session_file(&root, &path, cwd.as_deref(), &cache)
                else {
                    continue;
                };
                if keep(&s) {
                    let at = best.partition_point(|b| b.last_message_at >= s.last_message_at);
                    best.insert(at, s);
                    best.truncate(limit);
                }
            }
            best
        })
        .await
        .unwrap_or_default()
    }

    pub async fn summaries_of(&self, ids: Vec<SessionId>) -> Vec<SessionSummary> {
        let root = self.root_dir.clone();
        tokio::task::spawn_blocking(move || {
            let cache = SummaryCache::none();
            ids.iter()
                .filter_map(|id| {
                    let path = root.join(format!("{}.jsonl", id.as_str()));
                    match summarize_session_file(&root, &path, None, &cache)? {
                        SessionFileRead::Summary(s) => Some(s),
                        SessionFileRead::Corrupt(_) => None,
                    }
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    pub fn scan(
        &self,
        cwd: Option<PathBuf>,
        probe_locks: bool,
    ) -> tokio::sync::mpsc::UnboundedReceiver<SessionScanEvent> {
        self.scan_since(cwd, None, probe_locks)
    }

    pub fn scan_since(
        &self,
        cwd: Option<PathBuf>,
        since: Option<std::time::SystemTime>,
        probe_locks: bool,
    ) -> tokio::sync::mpsc::UnboundedReceiver<SessionScanEvent> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let root = self.root_dir.clone();
        tokio::spawn(scan_session_dir(root, cwd, since, probe_locks, tx));
        rx
    }

    pub async fn delete(&self, id: &SessionId) -> Result<()> {
        let _lock = self.lock_session_file(id).await?;
        let _guard = self.lock.lock().await;

        if self.open_lock_held(id).await {
            return Err(SessionError::Locked {
                id: id.clone(),
                pid: self.open_holder_pid(id),
            });
        }
        let path = self.session_path(id)?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(SessionError::Io(e)),
        }

        for ext in [
            "dismissed",
            "ended",
            "interrupts",
            "title",
            "autotitle",
            "prefix",
            "system.json",
            "account",
            "asks",
            "standing",
        ] {
            let sidecar = self.root_dir.join(format!("{}.{ext}", id.as_str()));
            let _ = tokio::fs::remove_file(&sidecar).await;
        }
        match tokio::fs::remove_dir_all(self.media_dir(id)).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(SessionError::Io(e)),
            _ => Ok(()),
        }
    }

    pub async fn prune_before(&self, cutoff_ms: u64) -> Result<Vec<SessionId>> {
        let mut removed = Vec::new();
        for summary in self.list().await {
            if summary.started_at.max(summary.last_message_at) < cutoff_ms
                && !is_standing(&self.root_dir, summary.id.as_str())
            {
                match self.delete(&summary.id).await {
                    Ok(()) => removed.push(summary.id),

                    Err(SessionError::Locked { .. }) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(removed)
    }
}

const PARALLEL_BYTES: usize = 4 << 20;

fn parse_entries(lines: &[&str]) -> Vec<SessionEntry> {
    let read = |lines: &[&str]| -> Vec<SessionEntry> {
        lines
            .iter()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    };
    let bytes: usize = lines.iter().map(|line| line.len()).sum();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    if bytes < PARALLEL_BYTES || threads < 2 {
        return read(lines);
    }
    let share = bytes / threads + 1;
    let mut parts = Vec::new();
    let (mut from, mut held) = (0, 0);
    for (at, line) in lines.iter().enumerate() {
        held += line.len();
        if held >= share || at + 1 == lines.len() {
            parts.push(&lines[from..=at]);
            (from, held) = (at + 1, 0);
        }
    }
    std::thread::scope(|scope| {
        let running: Vec<_> = parts
            .into_iter()
            .map(|part| scope.spawn(move || read(part)))
            .collect();
        let joined = running.into_iter().map(|part| part.join());
        joined
            .flat_map(|part| part.unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}

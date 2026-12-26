use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufWriter};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::contract::{PumpSummary, mem_head_bytes, mem_tail_bytes};

const READ_BUF_BYTES: usize = 8 * 1024;
const PUMP_CHANNEL_CHUNKS: usize = 64;

const CARRY_MAX_BYTES: usize = 4 * 1024;
const LOG_FLUSH_EVERY: Duration = Duration::from_millis(200);

pub const SHELL_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

fn log_capped(file_bytes: u64, incoming: u64) -> bool {
    file_bytes.saturating_add(incoming) > SHELL_LOG_MAX_BYTES
}

pub(crate) struct MemView {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    total_bytes: u64,
    total_lines: usize,
    has_cr: bool,
}

impl MemView {
    pub(crate) fn new() -> Self {
        Self {
            head: Vec::with_capacity(mem_head_bytes()),
            tail: VecDeque::with_capacity(mem_tail_bytes()),
            total_bytes: 0,
            total_lines: 0,
            has_cr: false,
        }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        let head_cap = mem_head_bytes();
        if self.head.len() < head_cap {
            let take = (head_cap - self.head.len()).min(chunk.len());
            self.head.extend_from_slice(&chunk[..take]);
        }
        self.tail.extend(chunk.iter().copied());
        let excess = self.tail.len().saturating_sub(mem_tail_bytes());
        if excess > 0 {
            self.tail.drain(..excess);
        }
        self.total_bytes += chunk.len() as u64;
        self.total_lines += chunk.iter().filter(|&&b| b == b'\n').count();
        self.has_cr = self.has_cr || chunk.contains(&b'\r');
    }

    pub(crate) fn into_summary(self, log_write_failed: bool) -> PumpSummary {
        PumpSummary {
            total_bytes: self.total_bytes,
            total_lines: self.total_lines,
            head: self.head,
            tail: self.tail.into_iter().collect(),
            has_cr: self.has_cr,
            log_write_failed,
        }
    }
}

pub(crate) fn now_grindmill() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct Pump;

impl Pump {
    pub fn start(
        stdout: Option<ChildStdout>,
        stderr: Option<ChildStderr>,
        log_path: PathBuf,
        last_output: Arc<AtomicU64>,
        output_sink: Option<gray_core::agent::ToolOutputSink>,
    ) -> JoinHandle<PumpSummary> {
        tokio::spawn(pump_main(
            stdout,
            stderr,
            log_path,
            last_output,
            output_sink,
        ))
    }
}

async fn pump_main(
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    log_path: PathBuf,
    last_output: Arc<AtomicU64>,
    output_sink: Option<gray_core::agent::ToolOutputSink>,
) -> PumpSummary {
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(PUMP_CHANNEL_CHUNKS);
    if let Some(pipe) = stdout {
        let tx = tx.clone();
        let last_output = Arc::clone(&last_output);
        tokio::spawn(async move { read_pipe(pipe, tx, last_output).await });
    }
    if let Some(pipe) = stderr {
        let tx = tx.clone();
        let last_output = Arc::clone(&last_output);
        tokio::spawn(async move { read_pipe(pipe, tx, last_output).await });
    }
    drop(tx);

    let mut log_failed = false;
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
        && tokio::fs::create_dir_all(parent).await.is_err()
    {
        log_failed = true;
    }
    let mut log: Option<BufWriter<tokio::fs::File>> = if log_failed {
        None
    } else {
        match tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .await
        {
            Ok(f) => Some(BufWriter::new(f)),
            Err(e) => {
                log::warn!("shell pump: cannot open log {}: {e}", log_path.display());
                log_failed = true;
                None
            }
        }
    };

    let mut mem = MemView::new();
    let mut log_bytes: u64 = match &log {
        Some(f) => f.get_ref().metadata().await.map(|m| m.len()).unwrap_or(0),
        None => 0,
    };
    let mut log_truncated = false;
    let mut flush_at: Option<Instant> = None;
    loop {
        let received = match flush_at {
            Some(at) => match tokio::time::timeout_at(at, rx.recv()).await {
                Ok(received) => received,
                Err(_) => {
                    flush_at = None;
                    if let Some(f) = log.as_mut()
                        && f.flush().await.is_err()
                    {
                        log::warn!(
                            "shell pump: log write failed for {}; memory view continues",
                            log_path.display()
                        );
                        log_failed = true;
                        log = None;
                    }
                    continue;
                }
            },
            None => rx.recv().await,
        };
        let Some(chunk) = received else {
            break;
        };
        let redacted = gray_core::redaction::redact_bytes_for_log(&chunk);
        mem.push(&redacted);
        if let Some(sink) = &output_sink {
            sink.emit(&redacted);
        }

        if !log_truncated && log.is_some() && log_capped(log_bytes, redacted.len() as u64) {
            if let Some(f) = log.as_mut() {
                let marker = format!(
                    "\n[gray: shell log truncated at {}MiB; memory view continues]\n",
                    SHELL_LOG_MAX_BYTES / (1024 * 1024)
                );
                let _ = f.write_all(marker.as_bytes()).await;
                let _ = f.flush().await;
            }
            log = None;
            log_truncated = true;
            flush_at = None;
            continue;
        }
        let written = match log.as_mut() {
            None => false,
            Some(f) => {
                let ok = f.write_all(&redacted).await.is_ok();
                if ok {
                    log_bytes += redacted.len() as u64;
                    flush_at.get_or_insert_with(|| Instant::now() + LOG_FLUSH_EVERY);
                }
                ok
            }
        };
        if !written && !log_failed && !log_truncated && log.is_some() {
            log::warn!(
                "shell pump: log write failed for {}; memory view continues",
                log_path.display()
            );
            log_failed = true;
            log = None;
            flush_at = None;
        }
    }
    if let Some(f) = log.as_mut()
        && f.flush().await.is_err()
    {
        log_failed = true;
    }
    mem.into_summary(log_failed)
}

fn keep_draining<R: TryInto<std::process::Stdio>>(pipe: R) {
    #[cfg(unix)]
    if let Ok(stdin) = pipe.try_into()
        && let Err(e) = tokio::process::Command::new("cat")
            .stdin(stdin)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .current_dir("/")
            .process_group(0)
            .spawn()
    {
        log::warn!("shell pump: cannot keep draining a background process: {e}");
    }
    #[cfg(not(unix))]
    drop(pipe);
}

async fn read_pipe<R>(pipe: R, tx: mpsc::Sender<Vec<u8>>, last_output: Arc<AtomicU64>)
where
    R: AsyncRead + Unpin + Send + TryInto<std::process::Stdio> + 'static,
{
    let mut pipe = pipe;
    let mut buf = [0u8; READ_BUF_BYTES];
    let mut carry: Vec<u8> = Vec::new();
    loop {
        let read = tokio::select! {
            biased;
            _ = tx.closed() => {
                keep_draining(pipe);
                return;
            }
            read = pipe.read(&mut buf) => read,
        };
        match read {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) | Ok(0) => break,
            Ok(n) => {
                last_output.store(now_grindmill(), Ordering::Relaxed);
                carry.extend_from_slice(&buf[..n]);
                let out = match carry.iter().rposition(|b| *b == b'\n' || *b == b'\r') {
                    Some(end) => {
                        let rest = carry.split_off(end + 1);
                        std::mem::replace(&mut carry, rest)
                    }
                    None if carry.len() >= CARRY_MAX_BYTES => std::mem::take(&mut carry),
                    None => continue,
                };
                if tx.send(out).await.is_err() {
                    keep_draining(pipe);
                    return;
                }
            }
        }
    }

    if !carry.is_empty() {
        let _ = tx.send(carry).await;
    }
}

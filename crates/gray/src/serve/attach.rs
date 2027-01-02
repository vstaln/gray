use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use serde_json::Value;

use super::{door, folder};

const PATIENCE: Duration = Duration::from_secs(10);

pub(super) struct Connected {
    pub stream: UnixStream,
    pub buffered: Vec<u8>,
    pub greeting: String,
}

pub(super) fn connect() -> anyhow::Result<Connected> {
    let dir = folder()?;
    let (stream, reader, greeting) = arrive(&dir)?;
    let buffered = reader.buffer().to_vec();
    drop(reader);
    Ok(Connected {
        stream,
        buffered,
        greeting,
    })
}

pub(super) fn run() -> anyhow::Result<()> {
    let dir = folder()?;
    let (stream, mut reader, greeting) = arrive(&dir)?;
    let mut out = std::io::stdout().lock();
    out.write_all(greeting.as_bytes())?;
    out.flush()?;
    let mut to = stream;
    std::thread::spawn(move || {
        let _ = pass(&mut std::io::stdin().lock(), &mut to);
        std::process::exit(0);
    });
    let _ = pass(&mut reader, &mut out);
    std::process::exit(0);
}

fn pass(from: &mut impl Read, to: &mut impl Write) -> std::io::Result<()> {
    let mut held = vec![0; 64 * 1024];
    loop {
        let n = from.read(&mut held)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&held[..n])?;
        to.flush()?;
    }
}

type Arrived = (UnixStream, BufReader<UnixStream>, String);

fn arrive(dir: &Path) -> anyhow::Result<Arrived> {
    let until = Instant::now() + PATIENCE;
    let mut started = false;
    let mut asked = false;
    loop {
        if let Some(mut found) = greeted(dir) {
            if asked || current(&found.2) {
                return Ok(found);
            }
            asked = true;
            if !retired(&mut found)? {
                return Ok(found);
            }
            started = false;
        } else if !started {
            start(dir)?;
            started = true;
        }
        if Instant::now() > until {
            anyhow::bail!(
                "gray serve did not start, see {}",
                dir.join("log").display()
            );
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn greeted(dir: &Path) -> Option<Arrived> {
    let stream = UnixStream::connect(door(dir)).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut greeting = String::new();
    reader.read_line(&mut greeting).ok()?;
    (!greeting.is_empty()).then_some((stream, reader, greeting))
}

fn current(greeting: &str) -> bool {
    let said: Value = serde_json::from_str(greeting).unwrap_or_default();
    said["version"] == env!("CARGO_PKG_VERSION")
}

fn retired((stream, reader, _): &mut Arrived) -> anyhow::Result<bool> {
    stream.write_all(b"{\"op\":\"retire\"}\n")?;
    let mut said = String::new();
    reader.read_line(&mut said)?;
    let said: Value = serde_json::from_str(&said).unwrap_or_default();
    Ok(said["retired"] == true)
}

fn start(dir: &Path) -> anyhow::Result<()> {
    let log = std::fs::File::create(dir.join("log"))?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("serve")
        .current_dir("/")
        .env_remove("GRAY_SESSION_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    command.spawn().context("gray serve did not start")?;
    Ok(())
}

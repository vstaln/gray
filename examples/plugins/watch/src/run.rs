use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub enum Trouble {
    Refused(String),
    Away(String),
}

impl Trouble {
    pub fn text(self) -> String {
        match self {
            Self::Refused(said) | Self::Away(said) => said,
        }
    }
}

impl From<String> for Trouble {
    fn from(said: String) -> Self {
        Self::Refused(said)
    }
}

impl From<&str> for Trouble {
    fn from(said: &str) -> Self {
        Self::Refused(said.into())
    }
}

pub fn run(command: &mut Command) -> Result<String, Trouble> {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => Trouble::Refused(format!("`{name}` is not installed")),
            _ => Trouble::Away(format!("`{name}` did not start: {e}")),
        })?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let out = std::thread::spawn(move || all(out));
    let err = std::thread::spawn(move || all(err));
    let until = Instant::now() + Duration::from_secs(25);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Trouble::Away(format!("`{name}` did not answer")));
            }
        }
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if status.success() {
        return Ok(out);
    }
    let said = if err.trim().is_empty() { out } else { err };
    let said: String = match said.trim() {
        "" => format!("`{name}` failed"),
        said => said.chars().take(400).collect(),
    };
    Err(match said.contains("error connecting") {
        true => Trouble::Away(said),
        false => Trouble::Refused(said),
    })
}

fn all(pipe: Option<impl Read>) -> String {
    let mut said = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut said);
    }
    String::from_utf8_lossy(&said).into_owned()
}

pub fn home() -> PathBuf {
    let home = std::env::var_os("GRAY_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".gray")))
        .unwrap_or_else(|| ".gray".into());
    std::path::absolute(&home).unwrap_or(home)
}

pub fn gray() -> OsString {
    if let Some(gray) = std::env::var_os("GRAY_BIN").filter(|gray| !gray.is_empty()) {
        return gray;
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|folder| folder.join("gray"))
        .find(|file| Path::is_file(file))
        .map_or("gray".into(), Into::into)
}

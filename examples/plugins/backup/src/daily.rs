use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::copies::{back_up, names};
use crate::home::{Trouble, folder, home, keep, mine, now, put, settings, text_of};

const TODAY: u64 = 20 * 3600;
const TELL_AFTER: u64 = 3 * 86400;

fn wait(command: &mut Command, patience: u64) -> Result<Option<(bool, String)>, String> {
    let mut told = tempfile::tempfile().map_err(text_of)?;
    let (out, err) = (
        told.try_clone().map_err(text_of)?,
        told.try_clone().map_err(text_of)?,
    );
    let mut child = command
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("{} did not start: {e}", command.get_program().display()))?;
    let until = Instant::now() + Duration::from_secs(patience);
    while Instant::now() < until {
        if let Some(status) = child.try_wait().map_err(text_of)? {
            let mut said = Vec::new();
            told.rewind()
                .and_then(|_| told.read_to_end(&mut said))
                .map_err(text_of)?;
            let said = String::from_utf8_lossy(&said).trim().to_string();
            return Ok(Some((status.success(), said)));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(None)
}

pub fn apart(words: &[&str], patience: u64) -> Result<String, String> {
    let mut command = Command::new(std::env::current_exe().map_err(text_of)?);
    command.args(words);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match wait(&mut command, patience)? {
        Some((true, said)) => Ok(said),
        Some((false, said)) => Err(said),
        None => Ok(
            "It is still at work, and goes on by itself. Look at the list of copies in a \
                    while."
                .into(),
        ),
    }
}

fn gray_bin() -> OsString {
    if let Some(gray) = std::env::var_os("GRAY_BIN").filter(|gray| !gray.is_empty()) {
        return gray;
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|folder| folder.join("gray"))
        .find(|file| Path::is_file(file))
        .map_or("gray".into(), Into::into)
}

fn gray(args: &[&str]) -> Result<String, String> {
    match wait(Command::new(gray_bin()).args(args), 25)? {
        Some((true, said)) => Ok(said),
        Some((false, said)) => Err(said.chars().take(300).collect()),
        None => Err("gray did not answer".into()),
    }
}

pub fn daily(on: bool) -> Result<String, String> {
    if let Some(job) = settings().job {
        if let Err(e) = gray(&["cron", "remove", &job])
            && !e.contains("unknown cron job")
        {
            return Err(e);
        }
        keep(|said| said.job = None)?;
    }
    if !on {
        return Ok("The daily copy is off.".into());
    }
    if cfg!(windows) {
        return Err("Gray does not run scheduled work on Windows itself yet; use WSL".into());
    }
    let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let (script, home) = (mine().join("daily"), home());
    let text = format!(
        "#!/bin/sh\nexport PATH={}\nexport GRAY_HOME={}\nexport GRAY_BIN={}\n\"$GRAY_BIN\" backup \
         daily 2>/dev/null ||\n    echo 'The Backup plugin is turned off or removed, so nothing is \
         copied any more.'\n",
        quoted(&std::env::var("PATH").unwrap_or_default()),
        quoted(&home.to_string_lossy()),
        quoted(&gray_bin().to_string_lossy()),
    );
    put(&script, text.as_bytes(), 0o700)?;
    let (script, home) = (script.to_string_lossy(), home.to_string_lossy());
    let prompt = "Tell the user what script-output says about their backups.";
    let mut said = gray(&[
        "cron",
        "add",
        "every 6h",
        prompt,
        "--name",
        "Backup",
        "--script",
        &script,
        "--in",
        &home,
        "--deliver",
        "local",
    ])
    .map_err(|e| format!("the daily copy needs the gateway plugin: {e}"))?;
    let job = said
        .strip_prefix("added ")
        .and_then(|said| said.split_whitespace().next());
    let job = job
        .ok_or_else(|| format!("the daily copy could not be set: {said}"))?
        .to_string();
    keep(|said| (said.job, said.since) = (Some(job), now()))?;
    if names().is_empty() {
        said = format!("{said}\n{}", apart(&["now"], 10)?);
    }
    let first = ["A copy is made every day."].into_iter();
    Ok(first
        .chain(said.lines().skip(1))
        .collect::<Vec<_>>()
        .join("\n"))
}

pub fn today() -> Result<String, String> {
    let (now, said) = (now(), settings());
    if now.saturating_sub(said.last) < TODAY {
        return Ok(String::new());
    }
    let Err(e) = back_up("daily") else {
        return Ok(String::new());
    };
    let since = now.saturating_sub(said.last.max(said.since));
    let mut told = said.trouble.is_some_and(|trouble| trouble.told);
    if since > TELL_AFTER && !told {
        let (days, folder) = (since / 86400, folder());
        gray(&[
            "gateway",
            "wake",
            &format!(
                "The user's Gray backup has not worked for {days} days: {e}. Tell them, and that the \
             copies go to {}.",
                folder.display()
            ),
        ])?;
        told = true;
    }
    let said = e.chars().take(300).collect();
    keep(|settings| settings.trouble = Some(Trouble { said, told }))?;
    Ok(String::new())
}

pub fn visit() -> String {
    if let Err(e) = apart(&["today"], 280) {
        eprintln!("{e}");
    }
    r#"{"wakeAgent": false}"#.into()
}

fn resolve(path: &Path) -> PathBuf {
    match (std::fs::canonicalize(path), path.parent(), path.file_name()) {
        (Ok(path), ..) => path,
        (_, Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.into(),
    }
}

pub fn move_to(path: &str) -> Result<String, String> {
    let path = path.trim();
    let whole = match path.strip_prefix('~') {
        Some(rest) => {
            let home = std::env::home_dir().unwrap_or_default();
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        None => path.into(),
    };
    if !whole.is_absolute() || whole.components().any(|part| part.as_os_str() == "..") {
        return Err("give the whole path of the folder".into());
    }
    if resolve(&whole).starts_with(resolve(&home())) {
        return Err("the copies can't live inside Gray's own folder".into());
    }
    std::fs::create_dir_all(&whole)
        .map_err(|e| format!("{} can't be made: {e}", whole.display()))?;
    let told = format!(
        "Copies go to {} from now on. Older ones stay where they were.",
        whole.display()
    );
    keep(|said| (said.folder, said.last) = (Some(whole), 0))?;
    Ok(told)
}

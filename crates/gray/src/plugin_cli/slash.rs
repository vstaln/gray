use super::*;

static SLASH_COMMANDS_OFF: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn disable_slash_commands() {
    SLASH_COMMANDS_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn slash_commands_off() -> bool {
    SLASH_COMMANDS_OFF.load(std::sync::atomic::Ordering::Relaxed)
}

pub async fn capture_slash(name: &str, args: &[String]) -> anyhow::Result<Option<String>> {
    if slash_commands_off() {
        return Ok(None);
    }
    let home = home()?;
    let mut lock = load_lock(&home)?;
    let project = std::env::current_dir()
        .ok()
        .and_then(|cwd| LockFile::load(&gray_plugin::lock::project_lock_path(&cwd)).ok());
    let mut user_home = user_home_lock(&home);

    let alt = number_variant(name);
    let is_part_alias =
        gray_pkg::ops::part_of(name).is_some() || gray_pkg::ops::alias_parts(name).is_some();
    let installed = installed_name(&lock, name);
    let aliased = (!is_part_alias && installed != name).then_some(installed);
    let names: Vec<&str> = std::iter::once(name)
        .chain(aliased.as_deref())
        .chain(alt.as_deref())
        .collect();
    for n in &names {
        lazy_adopt(&home, n, &mut lock).await;
        if let Some((u, l)) = user_home.as_mut() {
            lazy_adopt(u, n, l).await;
        }
    }
    let mut conflict_note = None;
    let mut selected = None;
    for n in &names {
        if let Some(entry) = lock.plugins.get(*n).filter(|e| e.cli_argv.is_some()) {
            selected = Some((home.clone(), (*n).to_string(), entry.clone(), None));
            break;
        }
        let direct = user_home.as_ref().and_then(|(u, l)| {
            l.plugins
                .get(*n)
                .filter(|e| e.cli_argv.is_some() && e.global)
                .map(|e| (u.clone(), (*n).to_string(), e.clone(), None))
        });
        if direct.is_some() {
            selected = direct;
            break;
        }
    }
    let selected = selected
        .or_else(|| {
            let mut claimers = Vec::new();
            for n in &names {
                claimers.extend(
                    owners_for_command(&home, n, &lock, false)
                        .into_iter()
                        .map(|(h, o, e)| (h, o, e, (*n).to_string())),
                );
            }
            if let Some((u, l)) = &user_home {
                for n in &names {
                    claimers.extend(
                        owners_for_command(u, n, l, true)
                            .into_iter()
                            .map(|(h, o, e)| (h, o, e, (*n).to_string())),
                    );
                }
            }
            let (ready, dead): (Vec<_>, Vec<_>) = claimers
                .into_iter()
                .partition(|(h, o, e, _)| enabled(h, o, e));
            conflict_note =
                command_conflict_note(name, ready.iter().map(|(_, o, _, _)| o.as_str()));
            if ready.is_empty() {
                if let Some((u, owner, e, matched)) = dead.into_iter().next() {
                    return Some((u, owner, e, Some(matched)));
                }
                return None;
            }
            ready
                .into_iter()
                .next()
                .map(|(u, owner, e, matched)| (u, owner, e, Some(matched)))
        })
        .or_else(|| {
            alias_cli_target(&home, &lock, user_home.as_ref(), name)
                .map(|(h, o, e, p)| (h, o, e, Some(p)))
        });
    let Some((entry_home, entry_name, entry, prepend)) = selected else {
        return Ok(match index_owner_hint(name).await {
            Some(hint) => Some(hint),
            None => removed_builtin(name).map(str::to_string),
        });
    };
    if !enabled(&entry_home, &entry_name, &entry) {
        anyhow::bail!(
            "plugin '{entry_name}' is disabled — {}",
            disabled_hint(&home, &entry_home, project.as_ref(), &entry_name)
        );
    }
    let argv = entry.cli_argv.as_ref().context("empty plugin command")?;
    let (program, base) = argv.split_first().context("empty plugin command")?;
    let launch = plugin_launch(program, base)?;
    let mut command = tokio::process::Command::new(&launch.program);
    command.args(&launch.args);
    if let Some((key, value)) = launch.path {
        command.env(key, value);
    }
    if let Some(arg0) = prepend {
        command.arg(arg0);
    }
    command
        .args(args)
        .env("GRAY_BIN", crate::update::exe_watch::on_disk_exe()?);
    let ran = capture_output(command, std::time::Duration::from_secs(10)).await;
    let ran = ran.and_then(|output| match output.refusal() {
        Some(said) => Ok(said.into_bytes()),
        None => output.checked(),
    });
    let bytes = match ran {
        Ok(bytes) => bytes,
        Err(e) => match &conflict_note {
            Some(note) => anyhow::bail!("{note}\n{e:#}"),
            None => return Err(e),
        },
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(Some(match (conflict_note, text.trim().is_empty()) {
        (Some(note), false) => format!("{note}\n{text}"),
        (Some(note), true) => note,
        (None, _) => text,
    }))
}

pub(crate) struct PluginOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: std::process::ExitStatus,
}

impl PluginOutput {
    fn refusal(&self) -> Option<String> {
        if self.status.success() || !self.stdout.trim_ascii().is_empty() {
            return None;
        }
        let said = String::from_utf8_lossy(&self.stderr);
        let said = said.trim().strip_prefix("Error: ")?;
        let mut chars = said.chars();
        let first = chars.next().filter(|_| !said.contains('\n'))?;
        Some(first.to_uppercase().chain(chars).collect())
    }

    fn checked(self) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(self.status.success(), "{}", self.failure());
        Ok(self.stdout)
    }

    pub(crate) fn failure(&self) -> String {
        fn tail(bytes: &[u8]) -> String {
            let text = String::from_utf8_lossy(bytes);
            let text = text.trim_end();
            let mut start = text.len().saturating_sub(500);
            while start < text.len() && !text.is_char_boundary(start) {
                start += 1;
            }
            text.get(start..).unwrap_or(text).to_string()
        }
        let stderr = tail(&self.stderr);
        let stdout = tail(&self.stdout);
        let said = match (stderr.is_empty(), stdout.is_empty()) {
            (false, false) => format!("{stderr} (stdout: {stdout})"),
            (false, true) => stderr,
            (true, false) => stdout,
            (true, true) => return format!("plugin exited {}", self.status),
        };
        format!("plugin exited {} — last output: {said}", self.status)
    }
}

const STDERR_TAIL: usize = 4096;

async fn read_tail<R>(reader: &mut R, keep: usize) -> std::io::Result<Vec<u8>>
where
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::AsyncReadExt;
    let mut buf = vec![0u8; 8192];
    let mut tail: Vec<u8> = Vec::new();
    loop {
        let n = reader.read(&mut buf[..]).await?;
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > keep * 2 {
            tail.drain(..tail.len() - keep);
        }
    }
    if tail.len() > keep {
        tail.drain(..tail.len() - keep);
    }
    Ok(tail)
}

pub(crate) async fn capture_output(
    mut command: tokio::process::Command,
    ttl: std::time::Duration,
) -> anyhow::Result<PluginOutput> {
    use tokio::io::AsyncReadExt;
    #[cfg(windows)]
    command.creation_flags(0x0000_0200);
    let mut child = command
        .env("GRAY_HOME", gray_core::paths::gray_home_or_temp())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdout = child.stdout.take().context("missing stdout")?.take(65537);
    let mut stderr = child.stderr.take().context("missing stderr")?;
    let result = tokio::time::timeout(ttl, async {
        let mut bytes = Vec::new();
        let (out, err) = tokio::join!(
            stdout.read_to_end(&mut bytes),
            read_tail(&mut stderr, STDERR_TAIL)
        );
        out?;
        let errors = err?;
        anyhow::ensure!(bytes.len() <= 65536, "plugin output exceeds 64 KiB");
        let status = child.wait().await?;
        Ok::<_, anyhow::Error>(PluginOutput {
            stdout: bytes,
            stderr: errors,
            status,
        })
    })
    .await;
    match result {
        Ok(Ok(output)) => Ok(output),
        other => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            match other {
                Ok(Err(e)) => Err(e),
                Err(_) => anyhow::bail!("plugin request timed out"),
                _ => unreachable!(),
            }
        }
    }
}

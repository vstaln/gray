use std::path::Path;
use std::process::Command;

use anyhow::Context as _;

use crate::composer::SharedTui;
use crate::repl::picker::{ListPicker, run_list_picker};

fn proper(machine: &str) -> bool {
    let letters = |c: char| c.is_ascii_alphanumeric() || "._-@:%[]+".contains(c);
    !machine.is_empty()
        && machine.chars().all(letters)
        && machine
            .split('@')
            .all(|part| !part.is_empty() && !part.starts_with('-'))
}

fn saved() -> Vec<String> {
    let dir = std::env::var_os("GRAY_GUI_HOME")
        .map(Into::into)
        .or_else(|| gray_core::paths::gray_user_home().map(|home| home.join("gui")));
    let text = dir.and_then(|dir| std::fs::read_to_string(dir.join("machines.json")).ok());
    let kept: serde_json::Value =
        serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default();
    let names = kept["machines"].as_object().into_iter().flatten();
    names
        .map(|(name, _)| name.clone())
        .filter(|name| proper(name))
        .collect()
}

fn hosts(ssh: &Path, file: &Path, depth: usize, found: &mut Vec<String>) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut block = found.len();
    for line in text.lines() {
        let mut words = line.split([' ', '\t', '=']).filter(|w| !w.is_empty());
        let key = words.next().unwrap_or_default().to_lowercase();
        if ["host", "match", "include"].contains(&key.as_str()) {
            block = found.len();
        }
        for word in words.map(|w| w.trim_matches('"')) {
            if key == "host" && proper(word) && !found.iter().any(|f| f == word) {
                found.push(word.to_string());
            }
            if key == "hostname" && !word.contains('%') {
                found.truncate(block + 1);
            }
            if key == "include" && depth < 4 {
                let path = match word.strip_prefix("~/") {
                    Some(rest) => ssh.parent().unwrap_or(ssh).join(rest),
                    None => ssh.join(word),
                };
                match path.to_str().and_then(|p| p.strip_suffix("/*")) {
                    Some(dir) => {
                        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
                        let mut files: Vec<_> = entries.map(|e| e.path()).collect();
                        files.sort();
                        files.iter().for_each(|f| hosts(ssh, f, depth + 1, found));
                    }
                    None => hosts(ssh, &path, depth + 1, found),
                }
            }
        }
    }
}

pub(crate) fn known() -> Vec<(String, bool)> {
    let saved = saved();
    let mut found = Vec::new();
    if let Some(home) = gray_core::paths::user_home() {
        let ssh = home.join(".ssh");
        hosts(&ssh, &ssh.join("config"), 0, &mut found);
    }
    found.retain(|name| !saved.contains(name));
    let kept = saved.into_iter().map(|name| (name, true));
    kept.chain(found.into_iter().map(|name| (name, false)))
        .collect()
}

pub fn list() {
    let known = known();
    if known.is_empty() {
        println!("No machines yet. Open one with: gray machines user@host");
    }
    for (name, _) in known {
        println!("{name}");
    }
}

pub fn open(machine: &str) -> anyhow::Result<()> {
    anyhow::ensure!(proper(machine), "'{machine}' is not a name or user@host");
    let find = "PATH=\"$PATH:$HOME/.local/bin:$HOME/.cargo/bin\"; export PATH; \
        command -v gray >/dev/null 2>&1 || exit 127; exec gray resume --all";
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let inner = format!("exec sh -c {}", quoted(find));
    let outer = format!("exec \"${{SHELL:-/bin/sh}}\" -lc {}", quoted(&inner));
    let status = Command::new("ssh")
        .args(["-t", "-o", "ConnectTimeout=10"])
        .args(["-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"])
        .args(["-o", "LogLevel=ERROR", "--", machine])
        .arg(format!("sh -c {}", quoted(&outer)))
        .status()
        .context("ssh could not start")?;
    match status.code() {
        Some(127) => anyhow::bail!(
            "Gray is not installed on {machine}. Install it with: ssh {machine} 'curl -fsSL https://gray.alignment.id/install.sh | sh'"
        ),
        Some(255) => anyhow::bail!("The connection to {machine} failed or was lost."),
        _ => Ok(()),
    }
}

pub(crate) fn pick(shared: &SharedTui) -> anyhow::Result<Option<String>> {
    let items = known();
    anyhow::ensure!(
        !items.is_empty(),
        "No machines yet. Open one with /machines user@host"
    );
    let bg = shared.lock().expect("tui lock").snapshot();
    let mut picker = ListPicker {
        title: "Machines",
        items: &items,
        label: Box::new(|(name, _): &(String, bool)| name.as_str()),
        trailing: None,
        footer: None,
        on_highlight: None,
        gap_before: Some(Box::new(|(_, saved): &(String, bool)| !saved)),
        selected: 0,
        current: None,
    };
    let picked = run_list_picker(&mut picker, &bg)?;
    Ok(picked.map(|i| items[i].0.clone()))
}

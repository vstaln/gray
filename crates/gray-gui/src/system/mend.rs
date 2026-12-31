use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Map, Value, json};

use crate::config::prefs;
use crate::system::remote::{Cure, hang_up, ssh};

pub const PASSWORD: &str = "GRAY_GUI_SSH_PASSWORD";
const PLACES: &str = "PATH=\"$PATH:$HOME/.local/bin:$HOME/.cargo/bin\"; export PATH\n";
const WORKS: &str = "gray serve --help </dev/null >/dev/null 2>&1";
const LACKING: i32 = 90;

pub struct Next {
    pub text: String,
    pub cures: Vec<Cure>,
}

pub fn mend(machine: &str, cure: &Cure) -> Result<Option<Next>, String> {
    match cure {
        Cure::Trust(print) => trust(machine, print).map(|()| None),
        Cure::SignIn(password) => sign_in(machine, password).map(|()| None),
        Cure::Install => install(machine),
        Cure::Share => share(machine).map(|()| None),
        Cure::Password | Cure::Skip => Ok(None),
    }
}

pub fn doing(machine: &str, cure: &Cure) -> String {
    match cure {
        Cure::SignIn(_) => format!("Signing in to {machine}"),
        Cure::Install => format!("Installing Gray on {machine}. This can take a few minutes"),
        Cure::Share => format!("Copying your API keys to {machine}"),
        _ => format!("Connecting to {machine}"),
    }
}

fn last(out: &Output) -> String {
    let said = String::from_utf8_lossy(&out.stderr);
    let line = said.lines().rev().find(|l| !l.trim().is_empty());
    line.unwrap_or("It gave no reason.").trim().to_string()
}

fn run(mut command: Command, input: &[u8]) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ssh did not start: {e}"))?;
    let stdin = child.stdin.take();
    std::thread::scope(|scope| {
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input)));
        child.wait_with_output()
    })
    .map_err(|e| format!("ssh did not finish: {e}"))
}

fn script(machine: &str, text: &str) -> Result<Output, String> {
    let mut command = ssh(machine);
    command.arg("sh -s");
    run(command, format!("{PLACES}{text}").as_bytes())
}

fn greet(machine: &str, checking: &str) -> Option<String> {
    let out = crate::command("ssh")
        .args(["-v", "-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"])
        .args(["-o", "ControlMaster=no", "-o", "ControlPath=none"])
        .args(["-o", &format!("StrictHostKeyChecking={checking}")])
        .args(["--", machine, "true"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let said = String::from_utf8_lossy(&out.stderr);
    let mut keys = said
        .lines()
        .filter_map(|l| l.split_once("Server host key: "));
    Some(keys.next_back()?.1.trim().to_string())
}

pub fn fingerprint(machine: &str) -> Option<String> {
    greet(machine, "yes")
}

fn trust(machine: &str, print: &str) -> Result<(), String> {
    if fingerprint(machine).as_deref() != Some(print) {
        return Err(format!(
            "{machine} showed a different key this time, so nothing was saved."
        ));
    }
    greet(machine, "accept-new")
        .map(drop)
        .ok_or_else(|| format!("{machine} did not answer."))
}

fn public_key() -> Result<String, String> {
    let dir = crate::app::home().join(".ssh");
    let open = |path: &Path| {
        let out = crate::command("ssh-keygen")
            .args(["-y", "-P", "", "-f"])
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let key = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (out.status.success() && !key.is_empty()).then_some(key)
    };
    let names = ["id_ed25519", "id_ecdsa", "id_rsa"];
    if let Some(key) = names.iter().find_map(|name| open(&dir.join(name))) {
        return Ok(key);
    }
    let held = crate::command("ssh-add").arg("-L").output();
    if let Some(key) = held.ok().filter(|o| o.status.success()).and_then(|o| {
        Some(
            String::from_utf8(o.stdout)
                .ok()?
                .lines()
                .next()?
                .to_string(),
        )
    }) {
        return Ok(key);
    }
    let fresh = dir.join("id_ed25519");
    if fresh.exists() {
        return Err(
            "Your SSH key has a passphrase. Unlock it with ssh-add, then try again.".into(),
        );
    }
    let mut folder = std::fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    let _ = folder.create(&dir);
    let _ = crate::command("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&fresh)
        .stdin(Stdio::null())
        .output();
    open(&fresh).ok_or_else(|| "An SSH key could not be made on this machine.".into())
}

fn sign_in(machine: &str, password: &str) -> Result<(), String> {
    let key = public_key()?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let add = "umask 077; mkdir -p ~/.ssh && IFS= read -r key && f=~/.ssh/authorized_keys && \
        { grep -qxF \"$key\" \"$f\" 2>/dev/null || printf '\\n%s\\n' \"$key\" >> \"$f\"; }";
    let mut command = crate::command("ssh");
    command.arg("-T");
    for option in [
        "BatchMode=no",
        "StrictHostKeyChecking=yes",
        "ConnectTimeout=10",
        "NumberOfPasswordPrompts=1",
        "PubkeyAuthentication=no",
        "PreferredAuthentications=password,keyboard-interactive",
        "ControlMaster=no",
        "ControlPath=none",
        "ClearAllForwardings=yes",
    ] {
        command.args(["-o", option]);
    }
    command
        .args(["--", machine])
        .arg(format!("sh -c {}", crate::system::remote::quote(add)))
        .env("SSH_ASKPASS", me)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env(PASSWORD, password);
    let out = run(command, format!("{key}\n").as_bytes())?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(255) if last(&out).contains("Permission denied") => Err(format!(
            "{machine} did not accept that password, or does not allow passwords."
        )),
        _ => Err(format!("Signing in to {machine} failed. {}", last(&out))),
    }
}

fn install(machine: &str) -> Result<Option<Next>, String> {
    let official = format!(
        "if {WORKS}; then exit 0; fi\n\
        t=$(mktemp) || exit 1\n\
        u=https://gray.alignment.id/install.sh\n\
        if command -v curl >/dev/null 2>&1; then curl -fsSL $u -o \"$t\"; else wget -qO \"$t\" $u; fi && \
        sh \"$t\" </dev/null >&2\n\
        said=$?; rm -f \"$t\"\n\
        [ $said = 0 ] || exit $said\n\
        {WORKS} || exit {LACKING}\n"
    );
    let out = script(machine, &official)?;
    if out.status.code() == Some(255) {
        return Err(format!("Lost the connection to {machine}. {}", last(&out)));
    }
    if !out.status.success() && !send(machine)? {
        return Err(match out.status.code() {
            Some(LACKING) => format!(
                "Gray on {machine} is too old to run chats from here. Update it to 0.3 or newer."
            ),
            _ => format!("Gray could not be installed on {machine}. {}", last(&out)),
        });
    }
    hang_up(machine);
    let bare = script(
        machine,
        "[ -s ~/.gray/auth.json ] || grep -q '\"api_key\"' ~/.gray/config.json 2>/dev/null || echo bare\n",
    )?;
    if !String::from_utf8_lossy(&bare.stdout).contains("bare") || keys().is_empty() {
        return Ok(None);
    }
    Ok(Some(Next {
        text: format!(
            "Gray is installed on {machine}, but it has no model to use there. You can copy the API keys saved on this machine. Subscription logins are not copied."
        ),
        cures: vec![Cure::Share, Cure::Skip],
    }))
}

fn engine() -> Option<PathBuf> {
    crate::system::update::find_binary(&crate::system::engine::binary())
}

fn fitting(there: &str) -> Option<PathBuf> {
    let engine = engine()?;
    let (system, chip) = there.split_once(' ')?;
    let chip = if chip == "arm64" { "aarch64" } else { chip };
    let carried = format!("gray-{chip}-{}", system.to_lowercase());
    let carried = engine.parent()?.join("machines").join(carried);
    if carried.is_file() {
        return Some(carried);
    }
    if cfg!(windows) {
        return None;
    }
    let here = Command::new("uname").arg("-sm").output().ok()?;
    let same = String::from_utf8_lossy(&here.stdout).trim() == there;
    same.then_some(engine)
}

fn send(machine: &str) -> Result<bool, String> {
    let kind = |out: Output| String::from_utf8_lossy(&out.stdout).trim().to_string();
    let there = kind(script(machine, "uname -sm\n")?);
    let Some(program) = fitting(&there).and_then(|p| std::fs::read(p).ok()) else {
        return Ok(false);
    };
    let put = format!(
        "{PLACES}to=$(command -v gray || echo \"$HOME/.local/bin/gray\"); \
        mkdir -p \"$(dirname \"$to\")\" && cat > \"$to.new\" && chmod 755 \"$to.new\" && \
        \"$to.new\" serve --help </dev/null >/dev/null 2>&1 && mv -f \"$to.new\" \"$to\" || \
        {{ rm -f \"$to.new\"; exit 1; }}"
    );
    let mut command = crate::command("ssh");
    command
        .args(["-C", "-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"])
        .args(["-o", "ControlMaster=no", "-o", "ControlPath=none"])
        .args(["-o", "StrictHostKeyChecking=yes", "--", machine])
        .arg(format!("sh -c {}", crate::system::remote::quote(&put)));
    Ok(run(command, &program)?.status.success())
}

pub fn add_plugin(machine: &str, name: &str) -> Result<(), String> {
    let name = crate::system::remote::quote(name);
    let out = script(
        machine,
        &format!("gray plugin install {name} </dev/null >&2\n"),
    )?;
    match out.status.success() {
        true => Ok(()),
        false => Err(last(&out)),
    }
}

pub fn saved_key(id: &str) -> Option<String> {
    let text = std::fs::read_to_string(prefs::gray_home().join("auth.json")).ok()?;
    let saved: Value = serde_json::from_str(&text).ok()?;
    saved[id].as_str().map(str::to_string)
}

pub fn nearby(text: &str) -> bool {
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|own| text.contains(own))
}

fn keys() -> Vec<(&'static str, Value)> {
    let home = prefs::gray_home();
    let read = |name: &str| {
        let text = std::fs::read_to_string(home.join(name)).unwrap_or_default();
        serde_json::from_str::<Value>(&text).unwrap_or_default()
    };
    let mut found = Vec::new();
    if let Value::Object(saved) = read("auth.json") {
        let keys: Map<String, Value> = saved
            .into_iter()
            .filter(|(name, key)| key.is_string() && !nearby(name))
            .collect();
        if !keys.is_empty() {
            found.push(("auth.json", Value::Object(keys)));
        }
    }
    let config = read("config.json");
    let text = |name: &str| config[name].as_str().unwrap_or_default();
    if text("auth_mode") == "api_key" && !text("api_key").is_empty() && !nearby(text("base_url")) {
        let names = ["api_key", "auth_mode", "base_url", "model", "provider_id"];
        let kept: Map<String, Value> = names
            .iter()
            .filter(|name| !config[**name].is_null())
            .map(|name| (name.to_string(), config[*name].clone()))
            .collect();
        found.push(("config.json", Value::Object(kept)));
    }
    if found.is_empty() {
        return found;
    }
    if let Value::Array(all) = read("custom_endpoints.json") {
        let kept: Vec<Value> = all
            .into_iter()
            .filter(|e| !nearby(e["base_url"].as_str().unwrap_or_default()))
            .collect();
        if !kept.is_empty() {
            found.push(("custom_endpoints.json", json!(kept)));
        }
    }
    found
}

fn share(machine: &str) -> Result<(), String> {
    for (name, value) in keys() {
        let put = format!(
            "umask 077; mkdir -p ~/.gray && cd ~/.gray && if [ -s {name} ]; then cat >/dev/null; else cat > {name}; fi"
        );
        let mut command = ssh(machine);
        command.arg(format!("sh -c {}", crate::system::remote::quote(&put)));
        let out = run(command, value.to_string().as_bytes())?;
        if !out.status.success() {
            return Err(format!("Your keys were not copied. {}", last(&out)));
        }
    }
    Ok(())
}

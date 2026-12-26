#[cfg(unix)]
use std::path::PathBuf;

#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) enum Desktop {
    Absent,
    Current,
    Unpublished,
    Updated,
}

#[cfg(not(unix))]
pub(crate) async fn follow() -> anyhow::Result<Desktop> {
    Ok(Desktop::Absent)
}

#[cfg(unix)]
fn installed() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    let app = PathBuf::from(home).join(".local/lib/gray-gui/gray-gui");
    app.is_file().then_some(app)
}

#[cfg(unix)]
async fn fetch(name: &str) -> anyhow::Result<Vec<u8>> {
    let url = format!("{}/{name}", super::base_url());
    Ok(reqwest::get(&url)
        .await?
        .error_for_status()?
        .bytes()
        .await?
        .to_vec())
}

#[cfg(unix)]
pub(crate) async fn follow() -> anyhow::Result<Desktop> {
    use anyhow::Context as _;
    use std::os::unix::fs::PermissionsExt as _;

    let Some(app) = installed() else {
        return Ok(Desktop::Absent);
    };
    let channel = super::CHANNEL;
    let latest = super::latest_version().await?;
    let mark = app.with_file_name("release");
    let release = std::fs::read_to_string(&mark).unwrap_or_default();
    let version = super::binary_version(&app).unwrap_or_else(|| "0.0.0".into());
    if !super::update_available(channel, &latest, &version, &release) {
        return Ok(Desktop::Current);
    }
    let system = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let name = format!(
        "gray-gui-{channel}-{}-{system}.tar.gz",
        std::env::consts::ARCH
    );
    let sums = String::from_utf8(fetch(&format!("SHA256SUMS-{channel}")).await?)?;
    if !sums.contains(&name) {
        return Ok(Desktop::Unpublished);
    }
    let want = super::sums_digest(&sums, &name)?;
    let archive = fetch(&name).await?;
    let got = super::sha256_hex(&archive);
    anyhow::ensure!(
        got == want,
        "checksum mismatch (expected {want}, got {got}) — refusing to install"
    );
    let dir = app.parent().context("no install folder")?;
    let stage = tempfile::tempdir_in(dir)?;
    let packed = stage.path().join(&name);
    std::fs::write(&packed, &archive)?;
    super::run_step(
        std::process::Command::new("tar")
            .arg("-xzf")
            .arg(&packed)
            .arg("-C")
            .arg(stage.path())
            .arg("gray-gui"),
        true,
        "archive extraction",
    )?;
    let fresh = stage.path().join("gray-gui");
    anyhow::ensure!(
        std::fs::symlink_metadata(&fresh)?.is_file(),
        "the archive has no gray-gui program"
    );
    std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o755))?;
    anyhow::ensure!(
        super::binary_version(&fresh).is_some(),
        "the downloaded app does not start"
    );
    std::fs::rename(&fresh, &app)?;
    std::fs::write(&mark, &latest)?;
    Ok(Desktop::Updated)
}

use std::path::Path;
use std::time::Duration;

use crate::images::MediaError;

const SHEET_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const DECODERS: [&str; 2] = ["smear", "ffmpeg"];
const PROBERS: [&str; 2] = ["smear-probe", "ffprobe"];

pub const DEFAULT_FRAMES: usize = 16;
const MAX_FRAMES: usize = 64;

fn candidates(names: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(names.len() * 2);
    for name in names {
        out.push((*name).to_string());
        if let Some(home) = std::env::var_os("HOME") {
            out.push(
                Path::new(&home)
                    .join(".local/bin")
                    .join(name)
                    .display()
                    .to_string(),
            );
        }
    }
    out
}

pub(crate) fn run(
    cmd: &str,
    args: &[&str],
    limit: Duration,
) -> Result<std::process::Output, MediaError> {
    run_first(&candidates(&[cmd]), args, limit)
}

fn run_first(
    programs: &[String],
    args: &[&str],
    limit: Duration,
) -> Result<std::process::Output, MediaError> {
    let mut unavailable = None;
    for program in programs {
        let name = program.clone();
        let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(std::process::Command::new(&name).args(&argv).output());
        });
        match rx.recv_timeout(limit) {
            Ok(Ok(out)) => return Ok(out),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                if !program.contains('/') || unavailable.is_none() {
                    unavailable = Some(format!("{program} not available: {e}"));
                }
            }
            Ok(Err(e)) => {
                return Err(MediaError::Extract(format!("{program} not available: {e}")))
            }
            Err(_) => {
                return Err(MediaError::Extract(format!(
                    "{program} timed out after {}s",
                    limit.as_secs()
                )))
            }
        }
    }
    Err(MediaError::Extract(
        unavailable.unwrap_or_else(|| "no media decoder found".to_string()),
    ))
}

pub(crate) fn detail(out: &std::process::Output, fallback: &str) -> MediaError {
    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if text.is_empty() {
        MediaError::Extract(fallback.to_string())
    } else {
        MediaError::Extract(text.chars().take(200).collect())
    }
}

fn duration_secs(path: &Path) -> Option<f64> {
    let p = path.display().to_string();
    let out = run_first(
        &candidates(&PROBERS),
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            &p,
        ],
        PROBE_TIMEOUT,
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

pub fn video_sheet(path: &Path, frames: usize) -> Result<Vec<u8>, MediaError> {
    let frames = frames.clamp(1, MAX_FRAMES);
    let p = path.display().to_string();

    if !path.is_file() {
        return Err(MediaError::Extract(format!(
            "{}: no such file",
            path.display()
        )));
    }

    let fps = match duration_secs(path) {
        Some(d) if d > 0.0 => format!("{:.6}", frames as f64 / d),
        _ => format!("{:.6}", frames as f64 / 30.0),
    };

    let cols = if frames <= 4 { frames } else { 4 };

    let rows = frames.div_ceil(cols);

    let vf = format!("fps={fps},scale='min(640,iw)':-2,tile={cols}x{rows}");
    let out = run_first(
        &candidates(&DECODERS),
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &p,
            "-vf",
            &vf,
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "-",
        ],
        SHEET_TIMEOUT,
    )?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(detail(&out, "no video frame decoded"));
    }
    Ok(out.stdout)
}

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, RgbaImage};

fn players() -> Vec<String> {
    let mut out = Vec::new();
    let home = crate::user_home();
    for name in ["smear", "ffmpeg"] {
        out.push(name.to_string());
        if let Some(home) = &home {
            out.push(
                home.join(".local/bin")
                    .join(name)
                    .display()
                    .to_string(),
            );
        }
    }
    for path in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
        out.push(path.to_string());
    }
    out
}
const LARGEST: f32 = 1920.;
const KEPT: usize = 6;
const SETTLED: u32 = 300;
const PATIENCE: Duration = Duration::from_secs(120);
pub const MISSING: &str = "Moving wallpapers are played by smear or ffmpeg, neither of which could open this one. Install one and try again.";

pub struct Film {
    child: Child,
    out: ChildStdout,
    wide: u32,
    high: u32,
    shown: u32,
    fitted: Option<Fitted>,
}

struct Fitted {
    from: PathBuf,
    shape: String,
    to: PathBuf,
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn is(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default().to_ascii_lowercase();
    ["mp4", "m4v", "webm", "mov", "mkv", "gif"]
        .iter()
        .any(|e| end == *e)
}

pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.get(4..8) == Some(b"ftyp") {
        return Some("mp4");
    }
    bytes
        .starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
        .then_some("webm")
}

fn run(path: &Path, before: &[&str], after: &[&str]) -> Option<Child> {
    let mut from = std::ffi::OsString::from("file:");
    from.push(path);
    players().into_iter().find_map(|player| {
        crate::command(&player)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-filter_threads",
                "1",
            ])
            .args(before)
            .args(["-protocol_whitelist", "file", "-i"])
            .arg(&from)
            .args(["-an", "-sn"])
            .args(after)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    })
}

pub fn still(path: &Path) -> Option<DynamicImage> {
    let after = [
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "pipe:1",
    ];
    let out = run(path, &[], &after)?.wait_with_output().ok()?;
    image::load(Cursor::new(out.stdout), ImageFormat::Png).ok()
}

fn cut(wide: u32, high: u32) -> String {
    format!("crop={wide}:{high}:0:0:exact=1")
}

fn play(path: &Path, shape: &str) -> Option<(Child, ChildStdout)> {
    let after = ["-vf", shape, "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1"];
    let mut child = run(path, &["-stream_loop", "-1"], &after)?;
    let out = child.stdout.take()?;
    Some((child, out))
}

fn ready(clip: &Path) -> bool {
    clip.metadata().is_ok_and(|m| m.len() > 0)
}

fn fitted(path: &Path, shape: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    let meta = path.metadata().ok();
    let made = meta.as_ref().and_then(|m| m.modified().ok());
    (path, made, meta.map(|m| m.len()), shape).hash(&mut hasher);
    crate::prefs::gray_home()
        .join("cache/wallpaper")
        .join(format!("{:016x}.mp4", hasher.finish()))
}

fn fit(from: &Path, shape: &str, to: &Path) {
    let Some(dir) = to.parent() else { return };
    let part = to.with_extension("part");
    let Some(name) = part.to_str() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let even = format!("{shape},pad=ceil(iw/2)*2:ceil(ih/2)*2");
    let after = [
        "-vf",
        &even,
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-tune",
        "fastdecode",
        "-crf",
        "18",
        "-pix_fmt",
        "yuv420p",
        "-threads",
        "1",
        "-f",
        "mp4",
        "-y",
        name,
    ];
    let done = run(from, &[], &after).is_some_and(|mut child| {
        let began = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(end)) => return end.success(),
                Ok(None) if began.elapsed() < PATIENCE => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    });
    if done {
        let _ = std::fs::rename(&part, to);
    } else {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::write(to, []);
    }
    let mut clips: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    clips.sort();
    for (_, old) in clips.iter().rev().skip(KEPT) {
        let _ = std::fs::remove_file(old);
    }
}

impl Film {
    pub fn open(
        path: &Path,
        whole: (u32, u32),
        screen: (u32, u32),
        at: (f32, f32),
        fps: f32,
    ) -> Option<Self> {
        let (w, h) = (whole.0 as f32, whole.1 as f32);
        let grow = (screen.0 as f32 / w).max(screen.1 as f32 / h);
        let across = (screen.0 as f32 / grow).round().clamp(1., w);
        let down = (screen.1 as f32 / grow).round().clamp(1., h);
        let (left, top) = ((w - across) * at.0, (h - down) * at.1);
        let less = grow.min(LARGEST / across.max(down)).min(1.);
        let [wide, high] = [(across, screen.0), (down, screen.1)]
            .map(|(v, most)| ((v * less).round() as u32).clamp(1, most));
        let shape = format!(
            "fps={fps},crop={across}:{down}:{left}:{top}:exact=1,\
             scale={wide}:{high}:flags=fast_bilinear:threads=1"
        );
        let to = fitted(path, &shape);
        if ready(&to) {
            let (child, out) = play(&to, &cut(wide, high))?;
            return Some(Self {
                child,
                out,
                wide,
                high,
                shown: 0,
                fitted: None,
            });
        }
        let (child, out) = play(path, &shape)?;
        let fitted = (!to.exists()).then(|| Fitted {
            from: path.to_path_buf(),
            shape,
            to,
        });
        Some(Self {
            child,
            out,
            wide,
            high,
            shown: 0,
            fitted,
        })
    }

    fn settle(&mut self) {
        self.shown = self.shown.saturating_add(1);
        let Some(fitted) = &self.fitted else { return };
        if self.shown == SETTLED {
            let (from, shape, to) = (fitted.from.clone(), fitted.shape.clone(), fitted.to.clone());
            std::thread::spawn(move || fit(&from, &shape, &to));
        } else if self.shown > SETTLED && self.shown.is_multiple_of(15) && fitted.to.exists() {
            if ready(&fitted.to)
                && let Some((child, out)) = play(&fitted.to, &cut(self.wide, self.high))
            {
                let mut old = std::mem::replace(&mut self.child, child);
                self.out = out;
                let _ = old.kill();
                let _ = old.wait();
            }
            self.fitted = None;
        }
    }

    pub fn next(&mut self) -> Option<RgbaImage> {
        self.settle();
        let mut raw = vec![0; self.wide as usize * self.high as usize * 4];
        self.out.read_exact(&mut raw).ok()?;
        RgbaImage::from_raw(self.wide, self.high, raw)
    }
}

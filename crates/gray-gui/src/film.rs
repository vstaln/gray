use std::io::{Cursor, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Stdio};

use image::{DynamicImage, ImageFormat, RgbaImage};

const PLAYERS: [&str; 3] = [
    "ffmpeg",
    "/opt/homebrew/bin/ffmpeg",
    "/usr/local/bin/ffmpeg",
];
const LARGEST: f32 = 1920.;
pub const MISSING: &str = "Moving wallpapers are played by ffmpeg, which could not open this one. Install it and try again.";

pub struct Film {
    child: Child,
    out: ChildStdout,
    wide: u32,
    high: u32,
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
    PLAYERS.iter().find_map(|player| {
        crate::command(player)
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
        let after = [
            "-vf", &shape, "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1",
        ];
        let mut child = run(path, &["-stream_loop", "-1"], &after)?;
        let out = child.stdout.take()?;
        Some(Self {
            child,
            out,
            wide,
            high,
        })
    }

    pub fn next(&mut self) -> Option<RgbaImage> {
        let mut raw = vec![0; self.wide as usize * self.high as usize * 4];
        self.out.read_exact(&mut raw).ok()?;
        RgbaImage::from_raw(self.wide, self.high, raw)
    }
}

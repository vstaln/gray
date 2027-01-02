use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::app::{Act, Gray, complain, home};
use crate::code::git;
use crate::panes::browser;
use crate::system::b64;
use crate::system::remote;

const PLAYED: [&str; 11] = [
    "mp4", "webm", "m4v", "mov", "mp3", "wav", "ogg", "flac", "m4a", "opus", "pdf",
];
const MODELS: [&str; 2] = ["glb", "vrm"];
const LARGEST: u64 = 300_000_000;
const VIEWER: &[u8] = include_bytes!("../../assets/model-viewer.js.gz");
const PLAYER: &str = include_str!("../../assets/player.html");
const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<style>html, body, model-viewer { margin: 0; width: 100%; height: 100%; background: #111 }</style>
<model-viewer camera-controls autoplay interaction-prompt="none"></model-viewer>
<script src="model.js"></script>
<script src="viewer.js"></script>
<script>
const bytes = Uint8Array.from(atob(model), c => c.charCodeAt(0));
const viewer = document.querySelector('model-viewer');
const failed = why => { document.body.textContent = typeof why === 'string' ? why : 'This model cannot be shown here'; document.body.style.cssText = 'display: grid; place-items: center; color: #999; font: 14px sans-serif'; };
try {
    const size = new DataView(bytes.buffer).getUint32(12, true);
    const about = JSON.parse(new TextDecoder().decode(bytes.subarray(20, 20 + size)));
    if (about.extensions && about.extensions.VRM) viewer.cameraOrbit = '180deg 80deg auto';
    viewer.addEventListener('error', failed);
    viewer.src = URL.createObjectURL(new Blob([bytes]));
} catch { failed(); }
if (!document.createElement('canvas').getContext('webgl2')) failed('This browser cannot draw 3D');
</script>
"#;

fn among(path: &Path, kinds: &[&str]) -> bool {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    kinds.contains(&end.to_ascii_lowercase().as_str())
}

pub fn plays(path: &Path) -> bool {
    let fits = || path.metadata().is_ok_and(|m| m.len() <= LARGEST);
    !remote::far(path) && (among(path, &PLAYED) || among(path, &MODELS) && fits()) && shows()
}

fn shows() -> bool {
    browser::find().is_some() && boxed() != Boxed::Snap
}

pub fn page(path: &Path) -> bool {
    !remote::far(path) && among(path, &["html", "htm"]) && shows()
}

fn address(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = match cfg!(windows) {
        true => format!("/{}", path.replace('\\', "/")),
        false => path.into_owned(),
    };
    let mut url = String::from("file://");
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => url.push(byte as char),
            b'/' | b':' | b'-' | b'.' | b'_' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

pub fn label(url: &str) -> Option<String> {
    let name = url.strip_prefix("file://")?.rsplit('/').next()?;
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        let byte = code.and_then(|c| u8::from_str_radix(c, 16).ok());
        bytes.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &after[2..] } else { after };
    }
    let name = String::from_utf8_lossy(&bytes).into_owned();
    let made = url.contains("/model/") || url.contains("/film/");
    let made = made && url.contains("/scratch/");
    Some(match name.strip_suffix(".html").filter(|_| made) {
        Some(name) => name.to_string(),
        None => name,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Boxed {
    No,
    Flatpak,
    Snap,
}

fn boxed() -> Boxed {
    static KIND: OnceLock<Boxed> = OnceLock::new();
    *KIND.get_or_init(kind)
}

fn kind() -> Boxed {
    let Some(browser) = browser::find().filter(|_| cfg!(target_os = "linux")) else {
        return Boxed::No;
    };
    let real = browser.canonicalize().unwrap_or(browser);
    let mut head = Vec::new();
    let read = std::fs::File::open(&real).and_then(|f| f.take(4096).read_to_end(&mut head));
    let said = String::from_utf8_lossy(&head);
    let script = read.is_ok() && said.starts_with("#!");
    let snap = real.starts_with("/snap") || real.ends_with("bin/snap");
    match () {
        _ if snap || script && said.contains("/snap/") => Boxed::Snap,
        _ if script && said.contains("flatpak") => Boxed::Flatpak,
        _ => Boxed::No,
    }
}

fn reachable(path: &Path) -> std::io::Result<PathBuf> {
    let home = home();
    let home = home.canonicalize().unwrap_or(home);
    if boxed() == Boxed::No || path.canonicalize()?.starts_with(home) {
        return Ok(path.to_path_buf());
    }
    let dir = git::scratch().join("shown");
    std::fs::create_dir_all(&dir)?;
    let copy = dir.join(path.file_name().unwrap_or_default());
    std::fs::copy(path, &copy)?;
    Ok(copy)
}

fn own_dir(kind: &str, path: &Path) -> std::io::Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let own = format!("{:016x}", hasher.finish());
    let dir = git::scratch().join(kind).join(own);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn filmed(path: &Path, accent: &str) -> std::io::Result<PathBuf> {
    let source = address(&reachable(path)?);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let given = serde_json::json!([name, source]).to_string();
    let given = given.replace('<', "\\u003c");
    let given = format!("<script>const [NAME, SOURCE] = {given};</script>\n<style>");
    let page = PLAYER.replacen("ACCENT", accent, 1);
    let page = page.replacen("<style>", &given, 1);
    let file = own_dir("film", path)?.join(format!("{name}.html"));
    std::fs::write(&file, page)?;
    Ok(file)
}

fn modelled(path: &Path) -> std::io::Result<PathBuf> {
    let dir = own_dir("model", path)?;
    let mut viewer = Vec::new();
    GzDecoder::new(VIEWER).read_to_end(&mut viewer)?;
    std::fs::write(dir.join("viewer.js"), viewer)?;
    let data = b64::encode(&std::fs::read(path)?);
    std::fs::write(dir.join("model.js"), format!("const model = '{data}';"))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let page = dir.join(format!("{name}.html"));
    std::fs::write(&page, PAGE)?;
    Ok(page)
}

impl Gray {
    pub fn play(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let accent = u32::from(Rgba::from(cx.theme().primary)) >> 8;
        let accent = format!("#{accent:06x}");
        let made = cx.background_executor().spawn(async move {
            match () {
                _ if among(&path, &MODELS) => modelled(&path),
                _ if among(&path, &["pdf"]) => reachable(&path),
                _ => filmed(&path, &accent),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Ok(page) => this.act(Act::Visit(address(&page)), window, cx),
                Err(e) => complain(format!("The file did not open: {e}"), window, cx),
            });
        })
        .detach();
    }
}

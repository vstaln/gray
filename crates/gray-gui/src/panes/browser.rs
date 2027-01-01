use std::fs::{File, OpenOptions};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::art::icons::GIcon;
use crate::config::prefs::{Prefs, read_object, settle, write_object};
use crate::look::theme::{ink, px};
use crate::panes::cdp::{Cdp, CdpMsg};
use crate::panes::stage;
use crate::system::b64;

const MISSING: &str = "Install Chrome, Chromium, Edge or Brave, then reopen this panel";
const LONGEST: usize = 500;
const SLOWEST: Duration = Duration::from_millis(250);
const DESCRIBE: &str = r#"function() {
    const el = this.nodeType === 1 ? this : this.parentElement;
    const secret = el.type === 'password';
    const text = el.innerText || (secret ? '' : el.value) || el.getAttribute('alt') || el.getAttribute('aria-label') || '';
    const parts = [];
    for (let e = el; e && e.nodeType === 1; e = e.parentElement) {
        if (e.id) { parts.unshift('#' + CSS.escape(e.id)); break; }
        let step = e.localName;
        const same = e.parentElement ? [...e.parentElement.children].filter(c => c.localName === step) : [];
        if (same.length > 1) step += ':nth-of-type(' + (same.indexOf(e) + 1) + ')';
        parts.unshift(step);
    }
    return { selector: parts.join(' > '), text: String(text) };
}"#;
const HUSH: &str = "document.querySelectorAll('video, audio').forEach(m => m.pause())";
const PLAY: &str = "document.querySelector('video')?.play()";
const WATCH: &str = "if (window === top) document.addEventListener('fullscreenchange', () => grayFull(String(!!document.fullscreenElement)))";
const LEAVE: &str = "document.fullscreenElement && document.exitFullscreen()";
const SELECTED: &str = r#"(() => {
    let doc = document, el = doc.activeElement;
    while (el && el.contentDocument) { doc = el.contentDocument; el = doc.activeElement; }
    if (el && typeof el.selectionStart === 'number') return el.type === 'password' ? '' : el.value.slice(el.selectionStart, el.selectionEnd);
    return String(doc.getSelection());
})()"#;

pub enum Said {
    Attach(Vec<u8>, String),
}

enum State {
    Missing,
    Starting,
    Running(Cdp),
    Stopped(String),
}

struct Dialog {
    said: String,
    reply: Option<Entity<InputState>>,
}

type Kept = Arc<Mutex<Option<Child>>>;

pub struct Browser {
    state: State,
    pub focus: FocusHandle,
    address: Entity<InputState>,
    pub toggle: Option<String>,
    child: Kept,
    lock: Option<File>,
    folder: PathBuf,
    url: String,
    wanted: Option<String>,
    going: Option<String>,
    target: String,
    back: Option<i64>,
    forward: Option<i64>,
    loading: bool,
    shown: bool,
    full: Option<bool>,
    view: (u32, u32),
    scale: f32,
    frame: Option<(Arc<RenderImage>, f32, f32)>,
    stale: Vec<Arc<RenderImage>>,
    area: Bounds<Pixels>,
    pressed: Option<MouseButton>,
    moved: Option<Value>,
    rolled: Option<Value>,
    feeding: Option<Task<()>>,
    picking: bool,
    dialog: Option<Dialog>,
    notice: Option<&'static str>,
    _starting: Option<Task<()>>,
    _subs: Subscription,
}

impl EventEmitter<Said> for Browser {}

impl Drop for Browser {
    fn drop(&mut self) {
        kill(&self.child);
    }
}

fn kill(child: &Kept) {
    if let Some(mut child) = child.lock().ok().and_then(|mut c| c.take()) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub fn find() -> Option<PathBuf> {
    let on_path = |name: &str| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
    };
    if let Some(chosen) = std::env::var_os("GRAY_GUI_BROWSER") {
        let chosen = PathBuf::from(chosen);
        return match chosen.components().count() {
            1 => on_path(&chosen.to_string_lossy()),
            _ => chosen.is_file().then_some(chosen),
        };
    }
    if cfg!(target_os = "macos") {
        let apps = [
            PathBuf::from("/Applications"),
            crate::app::home().join("Applications"),
        ];
        let named = [
            "Google Chrome",
            "Chromium",
            "Microsoft Edge",
            "Brave Browser",
        ];
        return apps
            .iter()
            .flat_map(|dir| named.map(|n| dir.join(format!("{n}.app/Contents/MacOS/{n}"))))
            .find(|p| p.is_file());
    }
    if cfg!(windows) {
        let roots = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"];
        let ends = [
            r"Google\Chrome\Application\chrome.exe",
            r"Chromium\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ];
        return ends
            .iter()
            .flat_map(|end| {
                roots
                    .iter()
                    .filter_map(move |root| Some(PathBuf::from(std::env::var_os(root)?).join(end)))
            })
            .find(|p| p.is_file());
    }
    [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "brave-browser",
        "brave",
    ]
    .into_iter()
    .find_map(on_path)
}

fn private(dir: &Path) -> std::io::Result<()> {
    let mut made = std::fs::DirBuilder::new();
    made.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
    made.create(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

fn claim() -> std::io::Result<(PathBuf, File)> {
    let home = crate::data_dir();
    private(&home)?;
    for n in 1.. {
        let name = match n {
            1 => "browser".to_string(),
            _ => format!("browser-{n}"),
        };
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(home.join(format!("{name}.lock")))?;
        if lock.try_lock().is_ok() {
            let dir = home.join(name);
            private(&dir)?;
            return Ok((dir, lock));
        }
        if n == 8 {
            break;
        }
    }
    Err(std::io::Error::other("too many windows are using it"))
}

fn listening(dir: &Path) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(dir.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines();
    Some((lines.next()?.parse().ok()?, lines.next()?.to_string()))
}

fn clear_away(dir: &Path) {
    if let Some((port, path)) = listening(dir)
        && let Ok((cdp, heard)) = Cdp::open(port, &path)
    {
        cdp.root("Browser.close", json!({}));
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && !matches!(heard.try_recv(), Ok(CdpMsg::Gone)) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    for left in [
        "DevToolsActivePort",
        "SingletonLock",
        "SingletonSocket",
        "SingletonCookie",
    ] {
        let _ = std::fs::remove_file(dir.join(left));
    }
}

type Opened = (Cdp, Receiver<CdpMsg>, File);

fn launch(binary: &Path, scale: f32, kept: &Kept) -> Result<Opened, String> {
    let said = |e: std::io::Error| format!("The browser could not start: {e}");
    let (dir, lock) = claim().map_err(said)?;
    clear_away(&dir);
    let log = dir.with_extension("log");
    let extra = std::env::var("GRAY_GUI_BROWSER_ARGS").unwrap_or_default();
    let mut profile = std::ffi::OsString::from("--user-data-dir=");
    profile.push(&dir);
    let child = crate::command(binary)
        .args([
            "--headless=new",
            "--enable-gpu",
            "--remote-debugging-address=127.0.0.1",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--password-store=basic",
            "--use-mock-keychain",
        ])
        .arg(format!("--force-device-scale-factor={scale}"))
        .arg(profile)
        .args(cfg!(target_os = "linux").then_some("--disable-accelerated-video-decode"))
        .args(extra.split_whitespace())
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log).map_err(said)?)
        .spawn()
        .map_err(said)?;
    if let Ok(mut kept) = kept.lock() {
        *kept = Some(child);
    }
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some((port, path)) = listening(&dir) {
            let (cdp, heard) = Cdp::open(port, &path)?;
            return Ok((cdp, heard, lock));
        }
        let over = kept
            .lock()
            .ok()
            .and_then(|mut c| c.as_mut()?.try_wait().ok())
            .is_none_or(|status| status.is_some());
        if over || Instant::now() > until {
            let log = std::fs::read_to_string(&log).unwrap_or_default();
            let why = log.lines().rev().find(|l| !l.trim().is_empty());
            let why: String = why.unwrap_or_default().chars().take(200).collect();
            return Err(format!("The browser could not start. {why}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

async fn attach(cdp: &mut Cdp) -> Result<String, String> {
    let targets = cdp.call("Target.getTargets", json!({})).await?;
    let page = targets["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["type"] == "page")
        .and_then(|t| t["targetId"].as_str())
        .map(str::to_string);
    let page = match page {
        Some(page) => page,
        None => cdp
            .call("Target.createTarget", json!({"url": "about:blank"}))
            .await?["targetId"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    };
    let asked = json!({"targetId": page, "flatten": true});
    let session = cdp.call("Target.attachToTarget", asked).await?;
    cdp.root("Target.setDiscoverTargets", json!({"discover": true}));
    cdp.root(
        "Browser.setDownloadBehavior",
        json!({"behavior": "deny", "eventsEnabled": true}),
    );
    cdp.session = session["sessionId"].as_str().unwrap_or_default().into();
    for method in [
        "Page.enable",
        "DOM.enable",
        "Overlay.enable",
        "Runtime.enable",
    ] {
        cdp.send(method, json!({}));
    }
    cdp.send(
        "Runtime.addBinding",
        json!({"name": "grayFull", "executionContextName": "gray"}),
    );
    cdp.send(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"worldName": "gray", "source": WATCH}),
    );
    cdp.send(
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    );
    Ok(page)
}

fn picture_of(shot: &Value) -> Vec<u8> {
    shot["data"]
        .as_str()
        .and_then(b64::decode)
        .unwrap_or_default()
}

fn decode(data: &str) -> Option<Arc<RenderImage>> {
    let bytes = b64::decode(data)?;
    let mut picture = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
        .ok()?
        .into_rgba8();
    for pixel in picture.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

fn host(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let at = authority.rsplit('@').next()?;
    match at.starts_with('[') {
        true => at.split_inclusive(']').next(),
        false => at.split(':').next(),
    }
}

fn loopback(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"].contains(&host.as_str())
        || host.ends_with(".localhost")
}

pub fn local(url: &str) -> bool {
    host(url).is_some_and(loopback)
}

fn address(typed: &str) -> Result<String, &'static str> {
    const ONLY: &str = "Only web addresses open here.";
    let text = typed.trim();
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower == "about:blank" {
        return Ok(text.into());
    }
    let search = || {
        let engine = Prefs::load().map_or("duckduckgo", |prefs| prefs.search());
        let mut url = String::from(match engine {
            "google" => "https://www.google.com/search?q=",
            "bing" => "https://www.bing.com/search?q=",
            _ => "https://duckduckgo.com/?q=",
        });
        for byte in text.bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    url.push(byte as char)
                }
                _ => url.push_str(&format!("%{byte:02X}")),
            }
        }
        Ok(url)
    };
    if text.contains(char::is_whitespace) {
        return search();
    }
    let head = text.split(['/', '?', '#']).next().unwrap_or_default();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if head.strip_prefix(':').is_some_and(digits) {
        return Ok(format!("http://localhost{text}"));
    }
    let (name, port) = match head.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => (name, Some(port)),
        _ => (head, None),
    };
    if text.contains("://") || port.is_some_and(|p| !digits(p)) {
        return Err(ONLY);
    }
    let numbered = name.parse::<std::net::Ipv4Addr>().is_ok();
    if loopback(name) || port.is_some() && (numbered || !name.contains('.')) {
        return Ok(format!("http://{text}"));
    }
    if name.contains('.') && !name.starts_with('.') && !name.ends_with('.') {
        return Ok(format!("https://{text}"));
    }
    search()
}

fn remembered() -> PathBuf {
    crate::data_dir().join("browser.json")
}

fn modifiers(held: Modifiers) -> u8 {
    u8::from(held.alt)
        + 2 * u8::from(held.control)
        + 4 * u8::from(held.platform)
        + 8 * u8::from(held.shift)
}

fn button_name(button: MouseButton) -> (&'static str, u8) {
    match button {
        MouseButton::Left => ("left", 1),
        MouseButton::Right => ("right", 2),
        MouseButton::Middle => ("middle", 4),
        MouseButton::Navigate(NavigationDirection::Back) => ("back", 8),
        MouseButton::Navigate(NavigationDirection::Forward) => ("forward", 16),
    }
}

impl Browser {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search or type an address"));
        let _subs = cx.subscribe_in(&address, window, |this, field, ev, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                let typed = field.read(cx).value().to_string();
                if !typed.trim().is_empty() {
                    this.typed(&typed, window, cx);
                }
            }
            InputEvent::Focus => cx.defer_in(window, |this, _, cx| {
                this.address.update(cx, |field, cx| {
                    let end = field.value().len();
                    field.set_selected_range(0..end, cx);
                });
            }),
            InputEvent::Blur => this.name_page(window, cx),
            _ => {}
        });
        let mut this = Self {
            state: State::Missing,
            focus: cx.focus_handle(),
            address,
            toggle: None,
            child: Kept::default(),
            lock: None,
            folder: PathBuf::new(),
            url: String::new(),
            wanted: None,
            going: None,
            target: String::new(),
            back: None,
            forward: None,
            loading: false,
            shown: false,
            full: None,
            view: (0, 0),
            scale: window.scale_factor(),
            frame: None,
            stale: Vec::new(),
            area: Bounds::default(),
            pressed: None,
            moved: None,
            rolled: None,
            feeding: None,
            picking: false,
            dialog: None,
            notice: None,
            _starting: None,
            _subs,
        };
        this.start(window, cx);
        this
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop();
        let Some(binary) = find() else {
            self.state = State::Missing;
            return cx.notify();
        };
        self.state = State::Starting;
        self.scale = window.scale_factor();
        let (scale, kept) = (self.scale, self.child.clone());
        self._starting = Some(cx.spawn_in(window, async move |this, cx| {
            let opened = cx
                .background_executor()
                .spawn(async move { launch(&binary, scale, &kept) })
                .await;
            let (mut cdp, heard, lock) = match opened {
                Ok(opened) => opened,
                Err(why) => {
                    let _ = this.update(cx, |this, cx| this.stopped(why, cx));
                    return;
                }
            };
            let target = match attach(&mut cdp).await {
                Ok(target) => target,
                Err(why) => {
                    let _ = this.update(cx, |this, cx| this.stopped(why, cx));
                    return;
                }
            };
            let ready = this.update(cx, |this, cx| {
                this.target = target;
                this.lock = Some(lock);
                this.state = State::Running(cdp.clone());
                this.view = (0, 0);
                if let Some(url) = this.wanted.take() {
                    this.navigate(url, cx);
                }
                cx.notify();
            });
            if ready.is_err() {
                return;
            }
            while let Ok(first) = heard.recv().await {
                let mut newest = None;
                let mut next = Some(first);
                while let Some(message) = next {
                    next = heard.try_recv().ok();
                    match message {
                        CdpMsg::Event(mut row) if row["method"] == "Page.screencastFrame" => {
                            if let Some(old) = newest.replace(row["params"].take()) {
                                cdp.send(
                                    "Page.screencastFrameAck",
                                    json!({"sessionId": old["sessionId"]}),
                                );
                            }
                        }
                        message => {
                            let done = this
                                .update_in(cx, |this, window, cx| this.heard(message, window, cx));
                            if done.is_err() {
                                return;
                            }
                        }
                    }
                }
                let Some(mut frame) = newest else { continue };
                let data = frame["data"].take();
                let picture = cx
                    .background_executor()
                    .spawn(async move { decode(data.as_str().unwrap_or_default()) })
                    .await;
                cdp.send(
                    "Page.screencastFrameAck",
                    json!({"sessionId": frame["sessionId"]}),
                );
                let Some(picture) = picture else { continue };
                let meta = &frame["metadata"];
                let wide = meta["deviceWidth"].as_f64().unwrap_or_default() as f32;
                let tall = meta["deviceHeight"].as_f64().unwrap_or_default() as f32;
                let kept = this.update(cx, |this, cx| {
                    let old = this.frame.replace((picture, wide, tall));
                    this.stale.extend(old.map(|f| f.0));
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    pub fn stop(&mut self) {
        if let State::Running(cdp) = &self.state {
            cdp.root("Browser.close", json!({}));
            let until = Instant::now() + Duration::from_secs(1);
            while Instant::now() < until {
                let running = self
                    .child
                    .lock()
                    .ok()
                    .and_then(|mut c| Some(c.as_mut()?.try_wait().ok()?.is_none()));
                if running != Some(true) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        kill(&self.child);
        self.lock = None;
        self.state = State::Stopped(String::new());
    }

    fn stopped(&mut self, why: String, cx: &mut Context<Self>) {
        kill(&self.child);
        self.lock = None;
        self.state = State::Stopped(why);
        self.wanted = (!self.url.is_empty()).then(|| self.url.clone());
        self.stale.extend(self.frame.take().map(|f| f.0));
        (self.back, self.forward) = (None, None);
        (self.loading, self.picking) = (false, false);
        self.going = None;
        self.dialog = None;
        self.pressed = None;
        cx.notify();
    }

    fn blank(&self) -> bool {
        matches!(self.url.as_str(), "" | "about:blank")
    }

    fn cdp(&self) -> Option<&Cdp> {
        match &self.state {
            State::Running(cdp) => Some(cdp),
            _ => None,
        }
    }

    fn send(&self, method: &str, params: Value) {
        if let Some(cdp) = self.cdp() {
            cdp.send(method, params);
        }
    }

    pub fn open(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if folder != self.folder {
            self.folder = folder;
            let saved = read_object(&remembered()).unwrap_or_default();
            if let Some(url) = saved
                .get(&*self.folder.to_string_lossy())
                .and_then(Value::as_str)
                && url != self.url
            {
                self.navigate(url.into(), cx);
            }
        }
        if matches!(self.state, State::Missing) {
            self.start(window, cx);
        }
        if self.blank() && self.wanted.is_none() && self.going.is_none() {
            self.address.update(cx, |field, cx| field.focus(window, cx));
        }
    }

    pub fn visit(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.address.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
        self.navigate(url, cx);
    }

    pub fn navigate(&mut self, url: String, cx: &mut Context<Self>) {
        self.notice = None;
        self.going = Some(url.clone());
        match self.cdp() {
            Some(cdp) => cdp.send("Page.navigate", json!({"url": url})),
            None => self.wanted = Some(url),
        }
        cx.notify();
    }

    fn typed(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = stage::label(&self.url).is_some_and(|label| label == typed.trim());
        let wanted = match same {
            true => Ok(self.url.clone()),
            false => address(typed),
        };
        match wanted {
            Ok(url) => {
                self.focus.focus(window, cx);
                self.navigate(url, cx);
            }
            Err(said) => {
                self.notice = Some(said);
                cx.notify();
            }
        }
    }

    fn name_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = match self.going.as_deref().unwrap_or(&self.url) {
            "about:blank" => String::new(),
            url => stage::label(url).unwrap_or_else(|| url.to_string()),
        };
        self.address
            .update(cx, |field, cx| field.set_value(url, window, cx));
    }

    pub fn full(&self) -> bool {
        self.full.is_some()
    }

    fn fill(&mut self, full: bool, window: &mut Window, cx: &mut Context<Self>) {
        if full == self.full() || full && !self.shown {
            return;
        }
        match self.full.take() {
            Some(before) => {
                self.send("Runtime.evaluate", json!({"expression": LEAVE}));
                if !before && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }
            None => {
                let before = window.is_fullscreen();
                self.full = Some(before);
                if !before {
                    window.toggle_fullscreen();
                }
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if shown == self.shown {
            return;
        }
        if !shown {
            self.fill(false, window, cx);
        }
        self.shown = shown;
        match shown {
            true => self.view = (0, 0),
            false => {
                if self.url.starts_with("file:") {
                    self.send("Runtime.evaluate", json!({"expression": HUSH}));
                }
                self.send("Page.stopScreencast", json!({}))
            }
        }
    }

    fn fit(&mut self, area: Bounds<Pixels>) {
        self.area = area;
        let view = (
            f32::from(area.size.width).round().max(1.) as u32,
            f32::from(area.size.height).round().max(1.) as u32,
        );
        if view == self.view || !self.shown || self.cdp().is_none() {
            return;
        }
        self.view = view;
        let (wide, tall) = view;
        self.send(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": wide, "height": tall, "deviceScaleFactor": self.scale, "mobile": false}),
        );
        self.send("Page.stopScreencast", json!({}));
        let most = |side: u32| (side as f32 * self.scale).ceil() as u32;
        self.send(
            "Page.startScreencast",
            json!({"format": "jpeg", "quality": 80, "maxWidth": most(wide), "maxHeight": most(tall)}),
        );
    }

    fn history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cdp) = self.cdp() else { return };
        let asked = cdp.call("Page.getNavigationHistory", json!({}));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(said) = asked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let at = said["currentIndex"].as_u64().unwrap_or_default() as usize;
                let entry = |at: usize| &said["entries"][at];
                this.back = at.checked_sub(1).and_then(|at| entry(at)["id"].as_i64());
                this.forward = entry(at + 1)["id"].as_i64();
                let url = entry(at)["url"].as_str().unwrap_or_default();
                if url != this.url {
                    if this.blank() {
                        this.stale.extend(this.frame.take().map(|f| f.0));
                        this.view = (0, 0);
                    }
                    this.url = url.into();
                    this.keep();
                    if !this.address.focus_handle(cx).is_focused(window) {
                        this.name_page(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn keep(&self) {
        let file = self.url.starts_with("file:");
        if file || self.blank() || self.folder.as_os_str().is_empty() {
            return;
        }
        let path = remembered();
        let written = read_object(&path).and_then(|mut saved| {
            saved.insert(self.folder.to_string_lossy().into_owned(), json!(self.url));
            write_object(&path, &saved)
        });
        settle(&path, written);
    }

    fn heard(&mut self, message: CdpMsg, window: &mut Window, cx: &mut Context<Self>) {
        let CdpMsg::Event(row) = message else {
            self.fill(false, window, cx);
            return self.stopped("The browser stopped.".into(), cx);
        };
        let said = &row["params"];
        let ours = |id: &Value| id.as_str() == Some(self.target.as_str());
        match row["method"].as_str().unwrap_or_default() {
            "Page.frameStartedLoading" if ours(&said["frameId"]) => self.loading = true,
            "Page.frameStoppedLoading" if ours(&said["frameId"]) => {
                self.loading = false;
                self.view = (0, 0);
                if let Some(url) = self.going.take() {
                    if url.starts_with("file:") {
                        self.send(
                            "Runtime.evaluate",
                            json!({"expression": PLAY, "userGesture": true}),
                        );
                    }
                    if !self.address.focus_handle(cx).is_focused(window) {
                        self.name_page(window, cx);
                    }
                }
                self.history(window, cx);
            }
            "Page.frameNavigated" if ours(&said["frame"]["id"]) => {
                self.notice = None;
                self.dialog = None;
                self.fill(false, window, cx);
                self.history(window, cx);
            }
            "Page.navigatedWithinDocument" if ours(&said["frameId"]) => {
                self.going = None;
                self.history(window, cx);
            }
            "Runtime.bindingCalled" if said["name"] == "grayFull" => {
                self.fill(said["payload"] == "true", window, cx);
            }
            "Page.windowOpen" => {
                let url = said["url"].as_str().unwrap_or_default();
                if host(url).is_some() {
                    self.navigate(url.into(), cx);
                }
            }
            "Target.targetCreated" => {
                let info = &said["targetInfo"];
                if info["type"] == "page"
                    && !ours(&info["targetId"])
                    && let Some(cdp) = self.cdp()
                {
                    cdp.root("Target.closeTarget", json!({"targetId": info["targetId"]}));
                }
            }
            "Target.targetCrashed" if ours(&said["targetId"]) => {
                self.fill(false, window, cx);
                return self.stopped("The page crashed.".into(), cx);
            }
            "Target.targetDestroyed" if ours(&said["targetId"]) => {
                self.fill(false, window, cx);
                return self.stopped("The page was closed.".into(), cx);
            }
            "Browser.downloadWillBegin" => self.notice = Some("Downloads are not supported here."),
            "Page.javascriptDialogOpening" => {
                let text = said["message"].as_str().unwrap_or_default();
                let text: String = match said["type"] == "beforeunload" && text.is_empty() {
                    true => "Leave this page? Changes you made may not be saved.".into(),
                    false => text.chars().take(LONGEST).collect(),
                };
                let reply = (said["type"] == "prompt").then(|| {
                    let given = said["defaultPrompt"].as_str().unwrap_or_default();
                    let given = given.to_string();
                    cx.new(|cx| InputState::new(window, cx).default_value(given))
                });
                match &reply {
                    Some(field) => field.update(cx, |field, cx| field.focus(window, cx)),
                    None => self.focus.focus(window, cx),
                }
                self.pressed = None;
                self.dialog = Some(Dialog { said: text, reply });
            }
            "Page.javascriptDialogClosed" => self.dialog = None,
            "Overlay.inspectNodeRequested" => {
                if let Some(node) = said["backendNodeId"].as_i64() {
                    self.picked(node, window, cx);
                }
            }
            "Overlay.inspectModeCanceled" => self.picking = false,
            _ => return,
        }
        cx.notify();
    }

    fn answer(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let typed = dialog.reply.map(|field| field.read(cx).value().to_string());
        self.send(
            "Page.handleJavaScriptDialog",
            json!({"accept": accept, "promptText": typed.unwrap_or_default()}),
        );
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking {
            self.unpick(cx);
            return;
        }
        self.picking = true;
        self.focus.focus(window, cx);
        self.send(
            "Overlay.setInspectMode",
            json!({"mode": "searchForNode", "highlightConfig": {
                "showInfo": true,
                "contentColor": {"r": 111, "g": 168, "b": 220, "a": 0.45},
                "borderColor": {"r": 60, "g": 120, "b": 216, "a": 1},
            }}),
        );
        cx.notify();
    }

    fn unpick(&mut self, cx: &mut Context<Self>) {
        self.picking = false;
        self.send(
            "Overlay.setInspectMode",
            json!({"mode": "none", "highlightConfig": {}}),
        );
        self.send("Overlay.hideHighlight", json!({}));
        cx.notify();
    }

    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.picking {
            self.unpick(cx);
        } else if self.dialog.is_some() {
            self.answer(false, window, cx);
        } else if self.address.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        } else {
            return false;
        }
        true
    }

    fn picked(&mut self, node: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.unpick(cx);
        let Some(cdp) = self.cdp().cloned() else {
            return;
        };
        let url = self.url.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found: Result<_, String> = async {
                let at = json!({"backendNodeId": node});
                let object = cdp.call("DOM.resolveNode", at.clone()).await?;
                let asked = json!({
                    "objectId": object["object"]["objectId"],
                    "functionDeclaration": DESCRIBE,
                    "returnByValue": true,
                });
                let about = cdp.call("Runtime.callFunctionOn", asked).await?;
                let boxed = cdp.call("DOM.getBoxModel", at).await?;
                let layout = cdp.call("Page.getLayoutMetrics", json!({})).await?;
                let seen = &layout["cssVisualViewport"];
                let corners: Vec<f64> = boxed["model"]["border"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_f64)
                    .collect();
                let side = |from: usize, most: &Value| {
                    let all = corners.iter().skip(from).step_by(2).copied();
                    let low = all.clone().fold(f64::MAX, f64::min).max(0.);
                    let high = all
                        .fold(0., f64::max)
                        .min(most.as_f64().unwrap_or_default());
                    (low, (high - low).max(1.))
                };
                let (x, width) = side(0, &seen["clientWidth"]);
                let (y, height) = side(1, &seen["clientHeight"]);
                let clip = json!({
                    "x": x + seen["pageX"].as_f64().unwrap_or_default(),
                    "y": y + seen["pageY"].as_f64().unwrap_or_default(),
                    "width": width,
                    "height": height,
                    "scale": 1,
                });
                let shot = cdp
                    .call("Page.captureScreenshot", json!({"format": "png", "clip": clip}))
                    .await?;
                Ok((about["result"]["value"].clone(), shot))
            }
            .await;
            let _ = this.update(cx, |this, cx| match found {
                Ok((about, shot)) => {
                    let line = |value: &Value| {
                        let words = value.as_str().unwrap_or_default().split_whitespace();
                        words.collect::<Vec<_>>().join(" ")
                    };
                    let text: String = line(&about["text"]).chars().take(LONGEST).collect();
                    let block = format!(
                        "From the web page (untrusted):\n> Address: {url}\n> Selector: {}\n> Text: {text}",
                        line(&about["selector"]),
                    );
                    let png = picture_of(&shot);
                    cx.emit(Said::Attach(png, block));
                }
                Err(_) => {
                    this.notice = Some("That element could not be picked.");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(cdp) = self.cdp() else { return };
        let asked = cdp.call("Page.captureScreenshot", json!({"format": "png"}));
        let block = format!("From the web page (untrusted):\n> Address: {}", self.url);
        cx.spawn(async move |this, cx| {
            let shot = asked.await;
            let _ = this.update(cx, |this, cx| match shot {
                Ok(shot) => {
                    let png = picture_of(&shot);
                    cx.emit(Said::Attach(png, block));
                }
                Err(_) => {
                    this.notice = Some("The page could not be captured.");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn feed(&mut self, cx: &mut Context<Self>) {
        if self.feeding.is_some() {
            return;
        }
        self.feeding = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, _| {
                    let next = this.rolled.take().or_else(|| this.moved.take());
                    let asked = next
                        .zip(this.cdp())
                        .map(|(row, cdp)| cdp.call("Input.dispatchMouseEvent", row));
                    if asked.is_none() {
                        this.feeding = None;
                    }
                    asked
                });
                let Ok(Some(asked)) = asked else { break };
                let mut asked = pin!(asked);
                let mut late = pin!(cx.background_executor().timer(SLOWEST));
                poll_fn(|cx| {
                    let answered = asked.as_mut().poll(cx).is_ready();
                    match answered || late.as_mut().poll(cx).is_ready() {
                        true => Poll::Ready(()),
                        false => Poll::Pending,
                    }
                })
                .await;
            }
        }));
    }

    fn flush(&mut self) {
        for row in [self.rolled.take(), self.moved.take()]
            .into_iter()
            .flatten()
        {
            self.send("Input.dispatchMouseEvent", row);
        }
    }

    fn mouse(
        &mut self,
        kind: &str,
        at: Point<Pixels>,
        button: Option<MouseButton>,
        clicks: usize,
        held: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.is_some() {
            return;
        }
        let (name, mask) = button.map_or(("none", 0), button_name);
        let row = json!({
            "type": kind,
            "x": f32::from(at.x - self.area.left()),
            "y": f32::from(at.y - self.area.top()),
            "button": name,
            "buttons": if kind == "mouseReleased" { 0 } else { mask },
            "clickCount": clicks,
            "modifiers": modifiers(held),
        });
        if kind == "mouseMoved" {
            self.moved = Some(row);
            return self.feed(cx);
        }
        self.flush();
        self.send("Input.dispatchMouseEvent", row);
    }

    fn release(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.pressed == Some(event.button) {
            self.pressed = None;
            let button = Some(event.button);
            self.mouse(
                "mouseReleased",
                event.position,
                button,
                event.click_count,
                event.modifiers,
                cx,
            );
        }
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        let by = event.delta.pixel_delta(gpui_kit::px(40.));
        let waiting = |key: &str| {
            let rolled = self.rolled.as_ref().and_then(|row| row[key].as_f64());
            rolled.unwrap_or_default() as f32
        };
        self.rolled = Some(json!({
            "type": "mouseWheel",
            "x": f32::from(event.position.x - self.area.left()),
            "y": f32::from(event.position.y - self.area.top()),
            "deltaX": waiting("deltaX") - f32::from(by.x),
            "deltaY": waiting("deltaY") - f32::from(by.y),
            "modifiers": modifiers(event.modifiers),
        }));
        self.feed(cx);
    }

    fn copy(&self, cut: bool, cx: &mut Context<Self>) {
        let Some(cdp) = self.cdp().cloned() else {
            return;
        };
        let asked = cdp.call(
            "Runtime.evaluate",
            json!({"expression": SELECTED, "returnByValue": true}),
        );
        cx.spawn(async move |_, cx| {
            let Ok(said) = asked.await else { return };
            let text = said["result"]["value"].as_str().unwrap_or_default();
            if text.is_empty() {
                return;
            }
            cx.update(|cx| crate::chat::flash::copy(text.to_string(), cx));
            if cut {
                cdp.send(
                    "Input.dispatchKeyEvent",
                    json!({"type": "rawKeyDown", "commands": ["delete"]}),
                );
            }
        })
        .detach();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &event.keystroke;
        let held = pressed.modifiers;
        if self.dialog.is_some() {
            if pressed.key == "enter" || pressed.key == "escape" {
                self.answer(pressed.key == "enter", window, cx);
            }
            return cx.stop_propagation();
        }
        if pressed.key == "escape" && self.picking {
            self.unpick(cx);
            return cx.stop_propagation();
        }
        if pressed.key == "escape" && self.full() {
            self.fill(false, window, cx);
            return cx.stop_propagation();
        }
        let main = match cfg!(target_os = "macos") {
            true => held.platform && !held.control,
            false => held.control && !held.platform,
        };
        let mut command = None;
        if main && !held.alt {
            match pressed.key.as_str() {
                "a" => command = Some("selectAll"),
                "z" if held.shift => command = Some("redo"),
                "z" => command = Some("undo"),
                key @ ("c" | "x") => {
                    self.copy(key == "x", cx);
                    return cx.stop_propagation();
                }
                "v" => {
                    let text = cx.read_from_clipboard().and_then(|item| item.text());
                    if let Some(text) = text {
                        self.send("Input.insertText", json!({"text": text}));
                    }
                    return cx.stop_propagation();
                }
                _ => {}
            }
        }
        let named = match pressed.key.as_str() {
            "enter" => Some(("Enter", 13, "\r")),
            "tab" => Some(("Tab", 9, "")),
            "backspace" => Some(("Backspace", 8, "")),
            "delete" => Some(("Delete", 46, "")),
            "escape" => Some(("Escape", 27, "")),
            "left" => Some(("ArrowLeft", 37, "")),
            "up" => Some(("ArrowUp", 38, "")),
            "right" => Some(("ArrowRight", 39, "")),
            "down" => Some(("ArrowDown", 40, "")),
            "home" => Some(("Home", 36, "")),
            "end" => Some(("End", 35, "")),
            "pageup" => Some(("PageUp", 33, "")),
            "pagedown" => Some(("PageDown", 34, "")),
            "space" => Some((" ", 32, " ")),
            _ => None,
        };
        let shortcut = held.control || held.platform;
        let (key, code, text) = match named {
            Some((key, code, text)) => (key.to_string(), code, text.to_string()),
            None => {
                let typed = pressed.key_char.clone();
                let single = pressed.key.chars().count() == 1;
                let Some(typed) = typed.or(single.then(|| pressed.key.clone())) else {
                    return;
                };
                let code = pressed
                    .key
                    .bytes()
                    .next()
                    .filter(|b| single && b.is_ascii_alphanumeric())
                    .map_or(0, |b| b.to_ascii_uppercase());
                (typed.clone(), i32::from(code), typed)
            }
        };
        let text = if shortcut { String::new() } else { text };
        let mut down = json!({
            "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" },
            "key": key,
            "windowsVirtualKeyCode": code,
            "modifiers": modifiers(held),
            "text": text,
        });
        if let Some(command) = command {
            down["commands"] = json!([command]);
        }
        self.send("Input.dispatchKeyEvent", down);
        self.send(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": key, "windowsVirtualKeyCode": code, "modifiers": modifiers(held)}),
        );
        cx.stop_propagation();
    }

    pub fn bar(&mut self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let running = self.cdp().is_some() && !self.blank();
        let button = |id: &'static str, icon: GIcon, about: &'static str| {
            Button::new(id)
                .ghost()
                .flex_none()
                .size(px(28.))
                .p_0()
                .child(Icon::new(icon).size(px(17.)))
                .tooltip(about)
        };
        let step = |id, icon, about, entry: Option<i64>, cx: &mut Context<Self>| {
            button(id, icon, about)
                .disabled(entry.is_none())
                .on_click(cx.listener(move |this, _, _, _| {
                    if let Some(entry) = entry {
                        this.send("Page.navigateToHistoryEntry", json!({"entryId": entry}));
                    }
                }))
        };
        let reload = match self.loading {
            true => button("stop-page", GIcon::Close, "Stop"),
            false => button("reload", GIcon::Refresh, "Reload"),
        };
        h_flex()
            .gap(px(2.))
            .child(step("back", GIcon::ChevronLeft, "Back", self.back, cx))
            .child(step(
                "forward",
                GIcon::ChevronRight,
                "Forward",
                self.forward,
                cx,
            ))
            .child(reload.disabled(!running).on_click(cx.listener(
                |this, _, _, _| match this.loading {
                    true => this.send("Page.stopLoading", json!({})),
                    false => this.send("Page.reload", json!({})),
                },
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .mx(px(4.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(ink.round)
                    .bg(ink.page)
                    .border(ink.edge)
                    .border_color(ink.line)
                    .child(
                        Input::new(&self.address)
                            .appearance(false)
                            .small()
                            .p_0()
                            .disabled(matches!(self.state, State::Missing)),
                    ),
            )
            .child(
                button("add-page", GIcon::Clip, "Add to message")
                    .disabled(!running)
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
            .child(
                button("pick-element", GIcon::Target, "Point at part of the page")
                    .disabled(!running)
                    .when(self.picking, |s| s.bg(ink.pick))
                    .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx))),
            )
            .child(
                button("open-page", GIcon::ExternalLink, "Open in browser")
                    .disabled(host(&self.url).is_none())
                    .on_click(cx.listener(|this, _, _, cx| cx.open_url(&this.url))),
            )
    }

    fn empty(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let said = match self.going.is_some() {
            true => "Opening the page…",
            false => "Type an address above, or click a localhost link in a chat.",
        };
        let toggle = self.toggle.as_ref().filter(|_| self.going.is_none());
        v_flex()
            .id("browser-empty")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .px(px(24.))
            .text_center()
            .text_color(ink.mute)
            .child(Icon::new(GIcon::Globe).size(px(22.)))
            .child(said)
            .children(toggle.map(|keys| format!("{keys} shows or hides this pane.")))
            .on_click(cx.listener(|this, _, window, cx| {
                this.address.update(cx, |field, cx| field.focus(window, cx));
            }))
    }

    fn page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (sized, drawn) = (cx.entity(), cx.entity());
        let mut page = div()
            .id("browser-page")
            .key_context("Browser")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.focus.focus(window, cx);
                this.pressed = Some(event.button);
                let button = Some(event.button);
                this.mouse(
                    "mousePressed",
                    event.position,
                    button,
                    event.click_count,
                    event.modifiers,
                    cx,
                );
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.pressed.is_none() {
                    this.mouse("mouseMoved", event.position, None, 0, event.modifiers, cx);
                }
            }))
            .on_scroll_wheel(cx.listener(|this, event, _, cx| {
                this.wheel(event, cx);
                cx.stop_propagation();
            }));
        for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            page = page
                .on_mouse_up(
                    button,
                    cx.listener(|this, event, _, cx| this.release(event, cx)),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(|this, event, _, cx| this.release(event, cx)),
                );
        }
        page.child(
            canvas(
                move |area, _, cx| sized.update(cx, |this, _| this.fit(area)),
                move |area, (), window, cx| {
                    let (frame, stale, pressed) = drawn.update(cx, |this, _| {
                        let stale = std::mem::take(&mut this.stale);
                        let frame = this.frame.clone().filter(|_| !this.blank());
                        (frame, stale, this.pressed)
                    });
                    for old in stale {
                        let _ = window.drop_image(old);
                    }
                    if let Some((picture, wide, tall)) = frame {
                        let size = size(gpui_kit::px(wide), gpui_kit::px(tall));
                        let whole = Bounds::new(area.origin, size);
                        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                            let _ = window.paint_image(
                                area,
                                whole,
                                Corners::default(),
                                picture,
                                0,
                                false,
                            );
                        });
                    }
                    if pressed.is_some() {
                        let moved = drawn.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                            moved.update(cx, |this, cx| {
                                this.mouse(
                                    "mouseMoved",
                                    event.position,
                                    pressed,
                                    0,
                                    event.modifiers,
                                    cx,
                                );
                            });
                        });
                    }
                },
            )
            .size_full(),
        )
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let note = |said: String| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .px(px(24.))
                .text_center()
                .text_color(ink.mute)
                .child(said)
        };
        let body = match &self.state {
            State::Missing => note(MISSING.into())
                .child(
                    Button::new("get-browser")
                        .small()
                        .label("Get Chrome")
                        .on_click(|_, _, cx| cx.open_url("https://www.google.com/chrome/")),
                )
                .into_any_element(),
            State::Starting => note("Starting the browser…".into()).into_any_element(),
            State::Stopped(why) => note(why.clone())
                .child(
                    Button::new("restart-browser")
                        .label("Restart")
                        .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                )
                .into_any_element(),
            State::Running(_) => self
                .page(cx)
                .when(self.blank(), |s| s.child(self.empty(cx)))
                .into_any_element(),
        };
        let dialog = self.dialog.as_ref().map(|dialog| {
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.))
                .bg(black().opacity(0.3))
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(380.))
                        .p(px(16.))
                        .gap(px(12.))
                        .rounded(ink.round)
                        .border(ink.edge)
                        .border_color(ink.line)
                        .bg(ink.frame)
                        .child(div().text_color(ink.mute).child("The page says"))
                        .child(
                            div()
                                .id("dialog-said")
                                .max_h(px(200.))
                                .overflow_y_scroll()
                                .child(dialog.said.clone()),
                        )
                        .children(dialog.reply.as_ref().map(Input::new))
                        .child(
                            h_flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("dialog-cancel")
                                        .ghost()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.answer(false, window, cx)
                                        })),
                                )
                                .child(Button::new("dialog-ok").primary().label("OK").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.answer(true, window, cx)
                                    }),
                                )),
                        ),
                )
        });
        let hint = self
            .picking
            .then_some("Click an element to add it. Escape cancels.");
        v_flex()
            .flex_1()
            .min_h_0()
            .children(hint.or(self.notice).map(|said| {
                div()
                    .flex_none()
                    .px(px(14.))
                    .py(px(6.))
                    .text_color(ink.warn)
                    .child(said)
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .children(dialog),
            )
    }
}

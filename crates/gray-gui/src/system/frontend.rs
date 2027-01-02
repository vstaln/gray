use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::Gray;
use crate::config::settings::{row, section};
use crate::extend::plugins::{self, Owner};
use crate::look::theme::{Ink, px};
use crate::panes::browser;
use crate::system::engine;
use crate::system::remote::lock;

const KEY: &str = "custom_frontend";
const LONGEST: usize = 512;

struct Running {
    target: Option<String>,
    launch_url: String,
    http_url: String,
    child: Child,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Default)]
pub struct FrontendBridge {
    running: Arc<Mutex<Option<Running>>>,
}

impl FrontendBridge {
    pub fn running_url(&self) -> Option<String> {
        let mut guard = lock(&self.running);
        if let Some(active) = guard.as_mut() {
            if matches!(active.child.try_wait(), Ok(None)) {
                return Some(active.http_url.clone());
            }
            *guard = None;
        }
        None
    }

    pub fn stop(&self) {
        let mut guard = lock(&self.running);
        *guard = None;
    }

    pub fn launch(&self, target: Option<String>) -> Result<String, String> {
        #[cfg(not(unix))]
        {
            let _ = target;
            return Err("Custom frontends are currently available on Linux and macOS.".into());
        }
        #[cfg(unix)]
        {
            let clean = target
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            {
                let mut guard = lock(&self.running);
                if let Some(active) = guard.as_mut() {
                    if matches!(active.child.try_wait(), Ok(None)) && active.target == clean {
                        return Ok(active.launch_url.clone());
                    }
                    *guard = None;
                }
            }

            let mut cmd = crate::command(engine::binary());
            cmd.args(["serve", "web", "--json"]);
            if let Some(ref t) = clean {
                cmd.arg(t);
            }
            let mut child = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("Gray could not start the custom frontend bridge: {e}"))?;

            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| "Custom frontend bridge produced no output.".to_string())?;
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let read_res = reader.read_line(&mut line);

            let parsed: Result<Value, String> = match read_res {
                Ok(n) if n > 0 => serde_json::from_str::<Value>(line.trim())
                    .map_err(|e| format!("Unexpected output from custom frontend bridge: {e}")),
                Ok(_) => {
                    let mut err_text = String::new();
                    if let Some(mut stderr) = child.stderr.take() {
                        let _ = std::io::Read::read_to_string(&mut stderr, &mut err_text);
                    }
                    let _ = child.wait();
                    let why = err_text
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Custom frontend bridge stopped before starting.")
                        .trim();
                    Err(why.to_string())
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    Err(format!("Custom frontend bridge failed: {e}"))
                }
            };

            let info = parsed?;
            let launch_url = info["launch_url"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Custom frontend bridge did not report a launch URL.".to_string())?
                .to_string();
            let http_url = info["http_url"].as_str().unwrap_or(&launch_url).to_string();

            let mut guard = lock(&self.running);
            *guard = Some(Running {
                target: clean,
                launch_url: launch_url.clone(),
                http_url,
                child,
            });
            Ok(launch_url)
        }
    }
}

fn open_standalone(url: &str, cx: &mut Context<Gray>) {
    if let Some(bin) = browser::find()
        && crate::command(bin)
            .arg(format!("--app={url}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    {
        return;
    }
    cx.open_url(url);
}

impl Gray {
    pub fn ask_custom_frontend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.prefs.custom_frontend().unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("http://localhost:5173 or /path/to/dist")
                .default_value(now)
        });
        let me = cx.weak_entity();
        let field = input.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, field) = (me.clone(), field.clone());
            let about = "Paste a local folder with index.html or a dev server URL such as \
                http://localhost:5173. Leave empty to open the built-in starter. Only use code \
                you trust: a custom frontend can read chats and run commands through Gray.";
            alert
                .confirm()
                .title("Use custom frontend")
                .description(about)
                .child(Input::new(&field))
                .ok_text("Trust and open")
                .on_ok(move |_, window, cx| {
                    let typed: String = field
                        .read(cx)
                        .value()
                        .trim()
                        .chars()
                        .take(LONGEST)
                        .collect();
                    let value: Option<Value> = (!typed.is_empty()).then(|| json!(typed));
                    let target = (!typed.is_empty()).then_some(typed);
                    let _ = me.update(cx, |this, cx| {
                        this.save(&[KEY], value, window, cx);
                        this.launch_custom_frontend(target, false, window, cx);
                    });
                    true
                })
        });
        window.defer(cx, move |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    pub fn launch_custom_frontend(
        &mut self,
        target: Option<String>,
        in_pane: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bridge = self.frontend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { bridge.launch(target) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(url) => {
                        if in_pane && plugins::owned(Owner::Browser) {
                            this.visit_url(url, window, cx);
                        } else {
                            open_standalone(&url, cx);
                        }
                    }
                    Err(err) => {
                        let note = Notification::new().message(err);
                        window.push_notification(note, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop_custom_frontend(&mut self, cx: &mut Context<Self>) {
        self.frontend.stop();
        cx.notify();
    }

    pub fn custom_frontend_rows(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let saved = self.prefs.custom_frontend();
        let running = self.frontend.running_url();
        let label = saved.as_deref().unwrap_or("Built-in starter").to_string();
        let has_saved = saved.is_some();
        let target_open = saved.clone();
        let target_pane = saved;
        let browser_on = plugins::owned(Owner::Browser);

        let choose = Button::new("custom-frontend-choose")
            .ghost()
            .small()
            .label("Choose…")
            .on_click(cx.listener(|this, _, window, cx| this.ask_custom_frontend(window, cx)));
        let open = Button::new("custom-frontend-open")
            .ghost()
            .small()
            .label("Open")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.launch_custom_frontend(target_open.clone(), false, window, cx)
            }));
        let open_pane = Button::new("custom-frontend-pane")
            .ghost()
            .small()
            .label("Open in pane")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.launch_custom_frontend(target_pane.clone(), true, window, cx)
            }));
        let stop = Button::new("custom-frontend-stop")
            .ghost()
            .small()
            .label("Stop")
            .on_click(cx.listener(|this, _, _, cx| this.stop_custom_frontend(cx)));
        let clear = Button::new("custom-frontend-clear")
            .ghost()
            .small()
            .label("Clear")
            .on_click(cx.listener(|this, _, window, cx| {
                this.stop_custom_frontend(cx);
                this.save(&[KEY], None, window, cx);
            }));

        let controls = h_flex()
            .gap(px(4.))
            .child(choose)
            .child(open)
            .when(browser_on, |s| s.child(open_pane))
            .when(running.is_some(), |s| s.child(stop))
            .when(has_saved, |s| s.child(clear));

        v_flex()
            .child(section("Custom frontend", ink))
            .child(row(label, controls, ink))
            .when_some(running, |s, url| {
                s.child(
                    div()
                        .py(ink.gap(4.))
                        .text_size(ink.size(12.))
                        .text_color(ink.mute)
                        .child(format!("Bridge running at {url}")),
                )
            })
    }
}

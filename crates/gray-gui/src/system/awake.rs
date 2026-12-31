use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use gpui_kit::Context;

use crate::app::Gray;
use crate::system::remote;

const GRACE: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(500);

#[derive(Default)]
pub enum Hold {
    #[default]
    Off,
    Held(Option<Child>),
    Ending(Option<Child>, Instant),
}

impl Hold {
    fn step(&mut self, enabled: bool, running: bool) {
        *self = match std::mem::take(self) {
            Self::Off if enabled && running => Self::Held(block()),
            Self::Off => Self::Off,
            Self::Held(held) | Self::Ending(held, _) if !enabled => release(held),
            Self::Held(held) | Self::Ending(held, _) if running => Self::Held(held),
            Self::Held(held) => Self::Ending(held, Instant::now() + GRACE),
            Self::Ending(held, until) if Instant::now() >= until => release(held),
            Self::Ending(held, until) => Self::Ending(held, until),
        }
    }

    pub fn stop(&mut self) {
        self.step(false, false);
    }
}

fn block() -> Option<Child> {
    let pid = std::process::id().to_string();
    let lock = [
        "--what=sleep:idle",
        "--who=Gray",
        "--why=A reply is running",
        "--mode=block",
        "cat",
    ];
    let ways: &[(&str, &[&str])] = if cfg!(target_os = "windows") {
        &[]
    } else if cfg!(target_os = "macos") {
        &[("caffeinate", &["-i", "-w", &pid])]
    } else {
        &[("systemd-inhibit", &lock), ("elogind-inhibit", &lock)]
    };
    ways.iter().find_map(|(program, args)| {
        Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    })
}

fn release(held: Option<Child>) -> Hold {
    if let Some(mut child) = held {
        drop(child.stdin.take());
        let _ = child.kill();
        let _ = child.wait();
    }
    Hold::Off
}

impl Gray {
    pub fn keep_awake(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let there = this.update(cx, |this, _| {
                    let enabled = this.prefs.flag(&["keep_awake"], true);
                    let running = this.convs.iter().any(|c| c.running && !remote::far(&c.cwd));
                    this.awake.step(enabled, running);
                });
                if there.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }
}

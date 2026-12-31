use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Position;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Icon, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value};

use crate::app::{Act, Gray, complain};
use crate::art::icons::GIcon;
use crate::config::prefs::{gray_home, read_object, strokes};
use crate::look::theme::{Ink, px};
use crate::view::{choice, spinner};

const LIMIT: Duration = Duration::from_secs(20);

static ALL: RwLock<Vec<Action>> = RwLock::new(Vec::new());

#[derive(Clone)]
pub struct Action {
    pub id: String,
    pub plugin: String,
    pub title: Option<String>,
    pub keys: Option<String>,
    pub place: &'static str,
    argv: Vec<String>,
    busy: String,
    svg: Option<String>,
}

pub struct Job {
    key: usize,
    plugin: String,
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    pub text: String,
    hint: String,
    levels: Vec<usize>,
    dot: bool,
    ending: bool,
    submit: bool,
    _task: Task<()>,
    _limit: Option<Task<()>>,
}

enum Said {
    Line(String),
    Send,
    Done(Result<String, String>),
}

impl Action {
    fn drawing(&self) -> Option<String> {
        let mut hasher = DefaultHasher::new();
        self.svg.as_ref()?.hash(&mut hasher);
        Some(format!("{}/{:x}.svg", self.id, hasher.finish()))
    }

    pub fn icon(&self) -> Icon {
        match self.drawing() {
            Some(name) => Icon::default().path(format!("icons/plugin/{name}")),
            None => Icon::new(GIcon::Plug),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Job {
    pub fn loud(&self) -> Option<bool> {
        (!self.ending).then(|| self.levels.last().is_some_and(|level| *level > 1))
    }

    fn line(&mut self, line: &str) {
        let (text, hint) = line.split_once('\t').unwrap_or((line, ""));
        self.hint = hint.trim().into();
        let bar = |c: &char| ('\u{2581}'..='\u{2588}').contains(c);
        self.levels = text
            .chars()
            .filter(bar)
            .map(|c| c as usize - 0x2581)
            .collect();
        let text: String = text.chars().filter(|c| !bar(c)).collect();
        self.dot = text.starts_with('\u{25cf}');
        self.text = text.trim_start_matches('\u{25cf}').trim().into();
    }
}

pub fn texts(value: &Value) -> Vec<String> {
    let one = value.as_str().into_iter();
    let many = value.as_array().into_iter().flatten();
    one.chain(many.filter_map(Value::as_str))
        .map(Into::into)
        .collect()
}

pub fn all() -> Vec<Action> {
    ALL.read().map(|all| all.clone()).unwrap_or_default()
}

pub fn drawing(name: &str) -> Option<Vec<u8>> {
    let all = ALL.read().ok()?;
    let action = all.iter().find(|a| a.drawing().as_deref() == Some(name))?;
    action.svg.clone().map(String::into_bytes)
}

pub fn reload(cx: &App) {
    let home = gray_home();
    let object =
        |path: &str| -> Map<String, Value> { read_object(&home.join(path)).unwrap_or_default() };
    let draws = |svg: &String| {
        let renderer = cx.svg_renderer();
        svg.len() <= 262_144
            && renderer
                .parse_svg(svg.as_bytes())
                .and_then(|svg| renderer.render_parsed(&svg, 1.))
                .is_ok()
    };
    let lock = object("plugins/lock.json");
    let own = object("keybindings.json");
    let mut found = Vec::new();
    for (plugin, entry) in lock
        .get("plugins")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let cli = texts(&entry["cli_argv"]);
        if entry["enabled"] == false || cli.is_empty() {
            continue;
        }
        let manifest = object(&format!("plugins/{plugin}-manifest.json"));
        let listed = manifest.get("composer_actions").and_then(Value::as_array);
        for action in listed.into_iter().flatten() {
            let text = |key: &str| action[key].as_str().map(str::to_string);
            let Some(id) = text("id") else { continue };
            let id = format!("plugin.{plugin}.{id}");
            let title = text("title");
            let keys = texts(own.get(&id).unwrap_or(&action["keys"]))
                .into_iter()
                .map(|k| k.replace('+', "-"))
                .find(|k| strokes(k).is_some());
            if title.is_none() && keys.is_none() {
                continue;
            }
            found.push(Action {
                id,
                plugin: plugin.clone(),
                title,
                keys,
                place: ["message", "command"]
                    .into_iter()
                    .find(|p| action["place"] == *p)
                    .unwrap_or_default(),
                argv: cli.iter().cloned().chain(texts(&action["argv"])).collect(),
                busy: text("busy").unwrap_or_else(|| plugin.clone()),
                svg: text("icon").filter(draws),
            });
        }
    }
    if let Ok(mut all) = ALL.write() {
        *all = found;
    }
}

impl Gray {
    fn job_side(&self) -> Option<usize> {
        let job = self.job.as_ref()?;
        Some(self.side_of(job.key).unwrap_or(self.at))
    }

    pub fn start_job(
        &mut self,
        id: &str,
        side: usize,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.finish_job(false, cx) {
            return;
        }
        let asked = self.conv_at(side).ask.is_some();
        if self.settings.is_some() || self.home && !self.boxed || asked {
            return;
        }
        let Some(action) = all().into_iter().find(|a| a.id == id) else {
            return;
        };
        let quiet = !action.place.is_empty();
        let mut command = crate::command(&action.argv[0]);
        if let Some(session) = self.conv_at(side).session.as_ref().filter(|_| quiet) {
            command.env("GRAY_SESSION_ID", session);
        }
        let started = command
            .args(&action.argv[1..])
            .env("GRAY_ACTION_INSERT", "1")
            .env("GRAY_ACTION_PRESS", "1")
            .env("GRAY_ACTION_SUBMIT", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match started {
            Ok(child) => child,
            Err(e) => return complain(format!("{} did not start: {e}", action.plugin), window, cx),
        };
        let mut stdin = child.stdin.take();
        if quiet && let Some(mut stdin) = stdin.take() {
            std::thread::spawn(move || stdin.write_all(text.unwrap_or_default().as_bytes()));
        }
        let (Some(mut stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return;
        };
        let child = Arc::new(Mutex::new(child));
        let waiting = child.clone();
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let mut last = String::new();
            let mut heard = String::new();
            let mut send = false;
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(text) = line.strip_prefix("insert\t") {
                    heard.push_str(text);
                } else if line == "submit" {
                    send = true;
                    if tx.send_blocking(Said::Send).is_err() {
                        return;
                    }
                } else if !line.trim().is_empty() {
                    last = line.trim().into();
                    if tx.send_blocking(Said::Line(line)).is_err() {
                        return;
                    }
                }
            }
            let mut out = String::new();
            let _ = stdout.read_to_string(&mut out);
            heard.push_str(out.trim());
            let ended = waiting.lock().ok().and_then(|mut c| c.wait().ok());
            let done = if ended.is_some_and(|s| s.success()) && (quiet || send || !heard.is_empty())
            {
                Ok(heard)
            } else {
                Err(last)
            };
            let _ = tx.send_blocking(Said::Done(done));
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(said) = rx.recv().await {
                let told = this.update_in(cx, |this, window, cx| match said {
                    Said::Line(line) => {
                        if let Some(job) = &mut this.job {
                            job.line(&line);
                        }
                        cx.notify();
                    }
                    Said::Send => {
                        if let Some(job) = &mut this.job {
                            job.submit = true;
                            job.ending = true;
                        }
                        cx.notify();
                    }
                    Said::Done(done) => this.heard(done, window, cx),
                });
                if told.is_err() {
                    break;
                }
            }
        });
        let limit = quiet.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(LIMIT).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let plugin = this.job.as_ref().map(|j| j.plugin.clone());
                    let said = format!("{} did not answer.", plugin.unwrap_or_default());
                    this.heard(Err(said), window, cx)
                });
            })
        });
        self.at = side;
        let mut job = Job {
            key: self.talks[side].key,
            plugin: action.plugin,
            child,
            stdin,
            text: String::new(),
            hint: String::new(),
            levels: Vec::new(),
            dot: false,
            ending: quiet,
            submit: false,
            _task: task,
            _limit: limit,
        };
        job.line(&action.busy);
        self.job = Some(job);
        self.refocus(window, cx);
        self.sync(cx);
    }

    pub fn finish_job(&mut self, submit: bool, cx: &mut Context<Self>) -> bool {
        let Some(job) = &mut self.job else {
            return false;
        };
        job.submit |= submit;
        if !std::mem::replace(&mut job.ending, true)
            && let Some(stdin) = &mut job.stdin
        {
            let _ = stdin.write_all(b"stop\n").and_then(|()| stdin.flush());
        }
        cx.notify();
        true
    }

    fn heard(&mut self, said: Result<String, String>, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.job_side().unwrap_or(self.at);
        let Some(job) = self.job.take() else {
            return;
        };
        let text = match said {
            Ok(text) if text.is_empty() && !job.submit => return self.sync(cx),
            Ok(text) => text,
            Err(problem) => {
                let problem = if problem.is_empty() {
                    format!("{} gave no text.", job.plugin)
                } else {
                    problem
                };
                complain(problem, window, cx);
                return self.sync(cx);
            }
        };
        self.at = side;
        self.talks[side].composer.update(cx, |c, cx| {
            let value = c.value().to_string();
            let (before, after) = value.split_at_checked(c.cursor()).unwrap_or((&value, ""));
            let joins = |c: char| c.is_alphanumeric() || ".,!?;:)".contains(c);
            let gap = if before.ends_with(joins) && text.starts_with(char::is_alphanumeric) {
                " "
            } else {
                ""
            };
            let tail = if after.starts_with(char::is_alphanumeric) {
                " "
            } else {
                ""
            };
            let head = format!("{before}{gap}{text}{tail}");
            let line = head.matches('\n').count() as u32;
            let last = head.rsplit('\n').next().unwrap_or_default();
            let column = last.encode_utf16().count() as u32;
            c.set_value(format!("{head}{after}"), window, cx);
            c.set_selected_range(head.len()..head.len(), cx);
            c.set_cursor_position(Position::new(line, column), window, cx);
        });
        self.remember(side, cx);
        if job.submit {
            self.submit(window, cx);
        }
        self.sync(cx);
    }

    pub fn actions_at(&self, area: &str) -> Vec<Action> {
        let found = all();
        let ids = self.prefs.order(area, &[]).into_iter();
        ids.filter(|id| self.prefs.shows(id))
            .filter_map(|id| {
                let action = found.iter().find(|a| a.place == area && a.id == id)?;
                action.title.is_some().then(|| action.clone())
            })
            .collect()
    }

    pub fn message_menu(
        &self,
        side: usize,
        at: String,
        text: &str,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let found = self.actions_at("message");
        if found.is_empty() || text.is_empty() {
            return None;
        }
        let (me, text) = (cx.weak_entity(), text.to_string());
        let button = Button::new(SharedString::from(at)).ghost().xsmall();
        let button = button.child(Self::dots(ink)).tooltip("More");
        let menu = button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            found.iter().fold(menu, |menu, action| {
                let act = Act::Job(action.id.clone(), side, Some(text.clone()));
                menu.item(choice(&me, action.title.clone().unwrap_or_default(), act))
            })
        });
        Some(menu.into_any_element())
    }

    pub fn job_bar(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.job_side()? != side {
            return None;
        }
        let job = self.job.as_ref()?;
        let count = job.levels.len();
        let wave = job.levels.iter().enumerate().map(|(i, level)| {
            let fade = match count {
                0 | 1 => 1.,
                _ => 0.55 + 0.45 * i as f32 / (count - 1) as f32,
            };
            let loud = (*level as f32 / 4.).min(1.);
            let tall = if *level == 0 {
                2.
            } else {
                3. + *level as f32 * 2.6
            };
            div()
                .flex_1()
                .min_w(px(4.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex_none()
                        .w(px(2.))
                        .h(px(tall))
                        .rounded(px(1.))
                        .bg(ink.text.opacity((0.30 + 0.70 * loud) * fade)),
                )
        });
        let mark = if job.dot && !job.ending {
            div()
                .size(px(8.))
                .rounded(px(2.))
                .bg(ink.text)
                .into_any_element()
        } else {
            spinner(ink.mute).into_any_element()
        };
        let small = |id: &'static str, icon, about: &'static str| {
            Button::new(id)
                .ghost()
                .size(px(28.))
                .p_0()
                .child(Icon::new(icon).size(px(17.)))
                .tooltip(about)
        };
        let mut bar = h_flex().p(px(8.)).gap(px(8.)).child(
            h_flex()
                .flex_none()
                .size(px(28.))
                .justify_center()
                .child(mark),
        );
        if job.levels.is_empty() {
            bar = bar
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.mute)
                        .child(job.text.clone()),
                )
                .child(div().flex_1());
        } else {
            bar = bar.child(
                h_flex()
                    .flex_1()
                    .min_w(px(72.))
                    .h(px(28.))
                    .justify_end()
                    .overflow_hidden()
                    .children(wave),
            );
        }
        if !job.ending && !job.hint.is_empty() {
            bar = bar.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.mute)
                    .child(job.hint.clone()),
            );
        }
        bar = bar
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(6.))
                    .when(job.dot && !job.ending, |s| {
                        s.child(div().size(px(6.)).rounded_full().bg(ink.del))
                    })
                    .when(!job.levels.is_empty(), |s| {
                        s.child(
                            div()
                                .min_w(px(36.))
                                .text_right()
                                .text_color(ink.mute)
                                .child(job.text.clone()),
                        )
                    }),
            )
            .child(div().flex_none().w(px(1.)).h(px(16.)).bg(ink.line))
            .child(
                small("job-cancel", GIcon::Close, "Cancel (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
            );
        if !job.ending {
            bar = bar
                .child(
                    small("job-insert", GIcon::Check, "Insert").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.finish_job(false, cx);
                        },
                    )),
                )
                .child(
                    Button::new("job-send")
                        .size(px(32.))
                        .p_0()
                        .border_0()
                        .rounded(ink.round)
                        .bg(ink.text)
                        .child(Icon::new(GIcon::ArrowUp).size(px(17.)).text_color(ink.page))
                        .tooltip("Send")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.finish_job(true, cx);
                        })),
                );
        }
        Some(crate::art::motion::risen(("job-bar", side), bar, ink.moves).into_any_element())
    }
}

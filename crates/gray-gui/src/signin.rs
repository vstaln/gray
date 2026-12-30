use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use crate::app::{Gray, Kinds, plainly, reading_dir};
use crate::engine::{binary, query};
use crate::icons::GIcon;
use crate::model::text_of;
use crate::remote;
use crate::terminal::{Said, Terminal};
use crate::theme::{ink, px};
use crate::view::spinner;

enum Stage {
    Waiting,
    Checking,
    Done,
    Failed(String),
}

struct SignIn {
    app: WeakEntity<Gray>,
    name: String,
    run: Vec<String>,
    account: Option<(String, String)>,
    terminal: Option<Entity<Terminal>>,
    stage: Stage,
    link: Option<String>,
    opened: Option<String>,
    asks: bool,
    details: bool,
    code: Entity<InputState>,
    focus: FocusHandle,
    heard: Vec<Subscription>,
}

fn link_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .filter_map(|word| word.find("https://").map(|at| &word[at..]))
        .map(|url| url.trim_end_matches(['.', ',', ')', '"', '\'', '>']))
        .max_by_key(|url| url.len())
        .map(str::to_string)
}

fn missing_message(tool: &str) -> String {
    format!(
        "The sign-in needs {tool}, which is not installed or not on your PATH. Install it, then try again."
    )
}

fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return true;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

fn missing_tool(line: &str) -> Option<String> {
    let bare = |tail: &str| {
        let tool = tail.rsplit([':', ' ']).next().unwrap_or_default().trim();
        (!tool.is_empty() && !tool.contains(['/', '\\'])).then(|| tool.to_string())
    };
    if let Some(before) = line.strip_suffix(": command not found") {
        return bare(before);
    }
    if let Some(before) = line.strip_suffix(": not found") {
        return bare(before);
    }
    let mark = "command not found: ";
    line.find(mark)
        .and_then(|at| bare(&line[at + mark.len()..]))
}

fn last_line(text: &str) -> String {
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or("The sign-in stopped before it finished.");
    let line = line
        .trim_start_matches("error: ")
        .trim_start_matches("Error: ");
    if let Some(tool) = missing_tool(line) {
        return missing_message(&tool);
    }
    let mut letters = line.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    plainly(first.chain(letters).collect())
}

impl SignIn {
    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Waiting;
        self.link = None;
        self.opened = None;
        self.asks = false;
        self.heard.clear();
        self.terminal = None;
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let dir = reading_dir(&app.read(cx).conv().cwd);
        let far = remote::split(&dir).is_some();
        self.details = far;
        let mut run = self.run.clone();
        if !far && run.first().is_some_and(|program| program == "gray") {
            run[0] = binary();
        }
        let mut trouble = None;
        let program = run.first().cloned().unwrap_or_default();
        let fresh = cx.new(|cx| match Terminal::running(dir.clone(), run, cx) {
            Ok(terminal) => terminal,
            Err(why) => {
                trouble = Some(why);
                Terminal::new(dir, cx)
            }
        });
        if let Some(why) = trouble {
            let missing =
                !program.is_empty() && !program.contains(['/', '\\']) && !on_path(&program);
            self.stage = Stage::Failed(match missing {
                true => missing_message(&program),
                false => plainly(why),
            });
            return cx.notify();
        }
        self.heard = vec![
            cx.subscribe_in(&self.code, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.enter_code(window, cx);
                }
            }),
            cx.observe(&fresh, |this, terminal, cx| {
                let (text, link) = {
                    let term = terminal.read(cx);
                    let text = term.text();
                    let link = term.link().or_else(|| link_in(&text));
                    (text, link)
                };
                if let Some(url) = &link
                    && this.opened.as_deref() != Some(url.as_str())
                {
                    this.opened = Some(url.clone());
                    cx.open_url(url);
                }
                this.link = link.or(this.link.take());
                let lower = text.to_lowercase();
                this.asks = lower.contains("paste");
                if lower.contains("code") && !this.asks {
                    this.details = true;
                }
                cx.notify();
            }),
            cx.subscribe_in(&fresh, window, |this, terminal, said, window, cx| {
                if let Said::Exited(well) = said {
                    let text = terminal.read(cx).text();
                    this.ended(*well, last_line(&text), window, cx);
                }
            }),
        ];
        self.terminal = Some(fresh);
        cx.notify();
    }

    fn ended(&mut self, well: bool, why: String, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if !well {
            self.stage = Stage::Failed(why);
            return cx.notify();
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Some((id, label)) = self.account.clone() else {
            window.close_dialog(cx);
            return app.update(cx, |app, cx| match app.starting {
                true => app.load_catalog(cx),
                false => app.open_picker(Kinds::Models, window, cx),
            });
        };
        self.stage = Stage::Checking;
        cx.notify();
        let dir = reading_dir(&app.read(cx).conv().cwd);
        let ask = json!({"type": "accounts", "live": false});
        let task = cx
            .background_executor()
            .spawn(async move { query(&dir, &[ask]) });
        cx.spawn(async move |this, cx| {
            let said = task.await;
            let _ = this.update(cx, |this, cx| {
                let there = said.is_ok_and(|(_, answers)| {
                    let listed = answers.first().and_then(|row| row["providers"].as_array());
                    listed.into_iter().flatten().any(|p| {
                        let accounts = p["accounts"].as_array().into_iter().flatten();
                        p["id"] == id.as_str()
                            && accounts.into_iter().any(|a| text_of(a, "label") == label)
                    })
                });
                this.stage = if there {
                    Stage::Done
                } else {
                    Stage::Failed(why)
                };
                let _ = this.app.update(cx, |app, cx| app.load_accounts(cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn enter_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.code.read(cx).value().trim().to_string();
        let Some(terminal) = self.terminal.clone().filter(|_| !code.is_empty()) else {
            return;
        };
        terminal.update(cx, |t, _| t.type_in(code));
        self.code
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            terminal.update(cx, |t, _| t.type_in("\r".into()));
        })
        .detach();
    }
}

impl Render for SignIn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let waiting = matches!(self.stage, Stage::Waiting);
        let (mark, said) = match &self.stage {
            Stage::Waiting => {
                let said = match self.link {
                    Some(_) => "Finish signing in in your browser. This window updates by itself.",
                    None => "Starting the sign-in...",
                };
                (spinner(ink.text).into_any_element(), said.to_string())
            }
            Stage::Checking => (
                spinner(ink.text).into_any_element(),
                "Checking the account...".to_string(),
            ),
            Stage::Done => {
                let label = self.account.as_ref().map(|(_, label)| label.as_str());
                (
                    Icon::new(GIcon::Check).size(px(17.)).into_any_element(),
                    format!("{} is connected.", label.unwrap_or(&self.name)),
                )
            }
            Stage::Failed(why) => (
                Icon::new(GIcon::Close)
                    .size(px(17.))
                    .text_color(ink.warn)
                    .into_any_element(),
                why.clone(),
            ),
        };
        let link = self.link.clone().filter(|_| waiting);
        let failed_link = match &self.stage {
            Stage::Failed(why) => link_in(why),
            _ => None,
        };
        let failed = matches!(self.stage, Stage::Failed(_));
        let running = waiting && self.terminal.is_some();
        let details = self.details && !matches!(self.stage, Stage::Done);
        v_flex()
            .track_focus(&self.focus)
            .pt(px(8.))
            .gap(px(16.))
            .child(
                h_flex()
                    .items_start()
                    .gap(px(10.))
                    .child(div().flex_none().pt(px(3.)).child(mark))
                    .child(div().flex_1().min_w_0().child(said)),
            )
            .when(waiting && self.asks && !details, |s| {
                s.child(
                    v_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(ink.mute)
                                .child("If the page gives you a code, paste it here."),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.))
                                .child(div().flex_1().child(Input::new(&self.code)))
                                .child(Button::new("signin-code").label("Continue").on_click(
                                    cx.listener(|this, _, window, cx| this.enter_code(window, cx)),
                                )),
                        ),
                )
            })
            .when(details, |s| {
                s.children(self.terminal.clone().map(|t| {
                    let shell = t.clone();
                    div()
                        .on_action(move |_: &Confirm, _, cx| {
                            shell.update(cx, |t, _| t.type_in("\r".into()));
                        })
                        .h(px(220.))
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.page)
                        .child(t)
                }))
            })
            .child(
                h_flex()
                    .gap(px(8.))
                    .children(link.map(|url| {
                        Button::new("signin-link")
                            .icon(GIcon::ExternalLink)
                            .label("Open the page again")
                            .on_click(move |_, _, cx| cx.open_url(&url))
                    }))
                    .children(failed_link.map(|url| {
                        Button::new("signin-failed-link")
                            .icon(GIcon::ExternalLink)
                            .label("Open the page")
                            .on_click(move |_, _, cx| cx.open_url(&url))
                    }))
                    .when(running || failed, |s| {
                        let about = if self.details {
                            "Hide details"
                        } else {
                            "Show details"
                        };
                        s.child(Button::new("signin-details").ghost().label(about).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.details = !this.details;
                                cx.notify();
                            }),
                        ))
                    })
                    .child(div().flex_1())
                    .when(failed, |s| {
                        s.child(
                            Button::new("signin-again")
                                .primary()
                                .label("Try again")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.begin(window, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("signin-close")
                            .label(if matches!(self.stage, Stage::Done) {
                                "Done"
                            } else {
                                "Cancel"
                            })
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

impl Gray {
    pub fn start_sign_in(
        &mut self,
        name: String,
        run: Vec<String>,
        account: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.weak_entity();
        let title = format!("Sign in to {name}");
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Code"));
        let view = cx.new(|cx| SignIn {
            app,
            name,
            run,
            account,
            terminal: None,
            stage: Stage::Waiting,
            link: None,
            opened: None,
            asks: false,
            details: false,
            code,
            focus: cx.focus_handle(),
            heard: Vec::new(),
        });
        let held = view.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .w(px(520.))
                .child(held.clone())
        });
        window.defer(cx, move |window, cx| {
            view.update(cx, |view, cx| view.begin(window, cx));
        });
    }
}

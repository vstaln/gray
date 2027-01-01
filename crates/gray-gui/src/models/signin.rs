use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use crate::app::{Gray, Kinds, plainly, reading_dir};
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::look::theme::{ink, px};
use crate::panes::terminal::{Said, Terminal};
use crate::system::engine::{binary, query};
use crate::system::remote;
use crate::view::spinner;

enum Stage {
    Waiting,
    Checking,
    Done,
    Missing,
    Installing,
    InstallFailed(String),
    Failed(String),
}

#[derive(Clone)]
struct Install {
    tool: &'static str,
    name: &'static str,
    vendor: &'static str,
    keys: &'static [&'static str],
    unix: &'static str,
    windows: &'static str,
    page: &'static str,
}

impl Install {
    fn command(&self) -> &'static str {
        match cfg!(windows) {
            true => self.windows,
            false => self.unix,
        }
    }

    fn shell(&self) -> Vec<String> {
        match cfg!(windows) {
            true => vec![
                "powershell".to_string(),
                "-NoProfile".to_string(),
                "-Command".to_string(),
                self.command().to_string(),
            ],
            false => vec![
                "sh".to_string(),
                "-lc".to_string(),
                self.command().to_string(),
            ],
        }
    }
}

const INSTALLS: [Install; 6] = [
    Install {
        tool: "claude",
        name: "Claude Code",
        vendor: "Anthropic",
        keys: &["claude"],
        unix: "curl -fsSL https://claude.ai/install.sh | bash",
        windows: "irm https://claude.ai/install.ps1 | iex",
        page: "https://code.claude.com/docs/en/setup",
    },
    Install {
        tool: "codex",
        name: "Codex CLI",
        vendor: "OpenAI",
        keys: &["codex"],
        unix: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        windows: "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
        page: "https://learn.chatgpt.com/docs/codex/cli",
    },
    Install {
        tool: "cursor-agent",
        name: "Cursor CLI",
        vendor: "Cursor",
        keys: &["cursor-agent", "cursor"],
        unix: "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
        windows: "irm https://x.ai/cli/unified/install.ps1 | iex",
        page: "https://cursor.com/cli",
    },
    Install {
        tool: "agy",
        name: "Antigravity CLI",
        vendor: "Google",
        keys: &["agy", "antigravity"],
        unix: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        windows: "irm https://antigravity.google/cli/install.ps1 | iex",
        page: "https://antigravity.google/cli",
    },
    Install {
        tool: "devin",
        name: "Devin CLI",
        vendor: "Cognition",
        keys: &["devin"],
        unix: "curl -fsSL https://cli.devin.ai/install.sh | bash",
        windows: "irm https://static.devin.ai/cli/setup.ps1 | iex",
        page: "https://docs.devin.ai/cli",
    },
    Install {
        tool: "grok",
        name: "Grok CLI",
        vendor: "xAI",
        keys: &["grok"],
        unix: "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
        windows: "irm https://x.ai/cli/unified/install.ps1 | iex",
        page: "https://docs.grok.com/build/overview",
    },
];

fn tool_names(tool: &str) -> Vec<&str> {
    match tool {
        "cursor-agent" => vec!["cursor-agent", "agent"],
        other => vec![other],
    }
}

fn exe_names(name: &str) -> Vec<String> {
    match cfg!(windows) {
        true => vec![
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
            name.to_string(),
        ],
        false => vec![name.to_string()],
    }
}

pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let Some(home) = &home {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".grok").join("bin"));
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join("agy").join("bin"));
        dirs.push(local.join("devin").join("cli"));
        dirs.push(
            local
                .join("Programs")
                .join("OpenAI")
                .join("Codex")
                .join("bin"),
        );
        dirs.push(local.join("cursor-agent"));
    }
    #[cfg(not(windows))]
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

pub fn path_with_tools() -> Option<std::ffi::OsString> {
    let mut dirs: Vec<PathBuf> = search_dirs()
        .into_iter()
        .filter(|dir| dir.is_dir())
        .collect();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    std::env::join_paths(dirs).ok()
}

pub fn has_tool(tool: &str) -> bool {
    find_tool(tool).is_some()
}

fn find_tool(tool: &str) -> Option<PathBuf> {
    let names = tool_names(tool);
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    dirs.extend(search_dirs());
    for dir in dirs {
        for name in &names {
            for file in exe_names(name) {
                let path = dir.join(&file);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn install_for(run: &[String]) -> Option<Install> {
    for word in run {
        let base = word.rsplit(['/', '\\']).next().unwrap_or(word);
        if let Some(install) = INSTALLS.iter().find(|i| tool_names(i.tool).contains(&base)) {
            return Some(install.clone());
        }
    }
    let all = run.join(" ").to_lowercase();
    INSTALLS
        .iter()
        .find(|i| i.keys.iter().any(|key| all.contains(*key)))
        .cloned()
}

struct SignIn {
    app: WeakEntity<Gray>,
    name: String,
    run: Vec<String>,
    account: Option<(String, String)>,
    terminal: Option<Entity<Terminal>>,
    install: Option<Install>,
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
        let install = install_for(&run);
        if !far
            && let Some(install) = &install
            && find_tool(install.tool).is_none()
        {
            self.install = Some(install.clone());
            self.stage = Stage::Missing;
            return cx.notify();
        }
        self.install = install;
        if let Some(first) = run.first_mut()
            && !first.contains(['/', '\\'])
            && let Some(path) = find_tool(first)
        {
            *first = path.to_string_lossy().into_owned();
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
            let missing = !program.is_empty()
                && !program.contains(['/', '\\'])
                && find_tool(&program).is_none();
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

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(install) = self.install.clone() else {
            return;
        };
        self.link = None;
        self.opened = None;
        self.asks = false;
        self.heard.clear();
        self.terminal = None;
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let dir = reading_dir(&app.read(cx).conv().cwd);
        let mut trouble = None;
        let fresh = cx.new(
            |cx| match Terminal::running(dir.clone(), install.shell(), cx) {
                Ok(terminal) => terminal,
                Err(why) => {
                    trouble = Some(why);
                    Terminal::new(dir, cx)
                }
            },
        );
        if let Some(why) = trouble {
            self.stage = Stage::InstallFailed(plainly(why));
            self.details = true;
            return cx.notify();
        }
        self.stage = Stage::Installing;
        self.details = true;
        self.heard = vec![
            cx.subscribe_in(&fresh, window, |this, terminal, said, window, cx| {
                if let Said::Exited(well) = said {
                    let tool = this.install.as_ref().map(|i| i.tool).unwrap_or_default();
                    if *well && find_tool(tool).is_some() {
                        return this.begin(window, cx);
                    }
                    let text = terminal.read(cx).text();
                    let name = this.install.as_ref().map(|i| i.name).unwrap_or(tool);
                    this.stage = Stage::InstallFailed(match *well {
                        true => format!("The install did not finish. {name} was not found."),
                        false => last_line(&text),
                    });
                    this.details = true;
                    cx.notify();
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
            return app.update(cx, |app, cx| match app.sign_in.starting {
                true if app.sign_in.first_send => {
                    app.load_catalog(cx);
                    app.started(window, cx);
                }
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
        let missing = matches!(self.stage, Stage::Missing);
        let installing = matches!(self.stage, Stage::Installing);
        let install_failed = matches!(self.stage, Stage::InstallFailed(_));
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
            Stage::Missing => {
                let (name, vendor) = self
                    .install
                    .as_ref()
                    .map_or(("the tool", "its maker"), |i| (i.name, i.vendor));
                (
                    Icon::new(GIcon::SquareTerminal)
                        .size(px(17.))
                        .into_any_element(),
                    format!(
                        "This sign-in needs {name}, made by {vendor}. It is not installed yet."
                    ),
                )
            }
            Stage::Installing => {
                let name = self.install.as_ref().map_or("the tool", |i| i.name);
                (
                    spinner(ink.text).into_any_element(),
                    format!("Installing {name}..."),
                )
            }
            Stage::InstallFailed(why) => (
                Icon::new(GIcon::Close)
                    .size(px(17.))
                    .text_color(ink.warn)
                    .into_any_element(),
                why.clone(),
            ),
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
        let running = (waiting || installing || install_failed) && self.terminal.is_some();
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
            .when(missing, |s| {
                let command = self.install.as_ref().map_or("", |i| i.command());
                s.child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(ink.round)
                        .border_1()
                        .border_color(ink.line)
                        .bg(ink.code)
                        .font_family(ink.mono.clone())
                        .text_size(ink.size(12.5))
                        .child(command.to_string()),
                )
            })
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
                    .children(
                        match &self.stage {
                            Stage::InstallFailed(_) => {
                                self.install.as_ref().map(|i| i.page.to_string())
                            }
                            _ => None,
                        }
                        .map(|url| {
                            Button::new("signin-install-page")
                                .icon(GIcon::ExternalLink)
                                .label("Open the install page")
                                .on_click(move |_, _, cx| cx.open_url(&url))
                        }),
                    )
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
                    .when(missing, |s| {
                        s.child(
                            Button::new("signin-install")
                                .primary()
                                .label("Install")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.install(window, cx)),
                                ),
                        )
                    })
                    .when(install_failed, |s| {
                        s.child(
                            Button::new("signin-install-again")
                                .primary()
                                .label("Try again")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.install(window, cx)),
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
            install: None,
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

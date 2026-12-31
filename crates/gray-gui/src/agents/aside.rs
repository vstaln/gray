use std::path::PathBuf;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Conv, Gray, Session, complain, home};
use crate::art::icons::GIcon;
use crate::chat::flash;
use crate::chat::model::{self, text_of};
use crate::config::prefs::gray_home;
use crate::system::engine::{Engine, EngineMsg};
use crate::system::remote;
use crate::view::choice;

const FAILED: &str = "Gray could not do this";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Errand {
    Copy,
    Export,
    Fork,
}

pub struct Aside {
    job: Errand,
    file: PathBuf,
    said: Vec<String>,
    fork: Option<String>,
    error: Option<String>,
    left: usize,
}

impl Aside {
    fn new(job: Errand, id: &str, returns: bool) -> (Self, Vec<Value>) {
        let file = gray_home().join("gui").join(format!("copy-{id}.md"));
        let line = match job {
            Errand::Copy => format!("/export {}", file.display()),
            Errand::Export => "/export md".into(),
            Errand::Fork => "/fork".into(),
        };
        let mut rows = vec![json!({"type": "command", "line": line})];
        if job == Errand::Fork {
            rows.push(json!({"type": "status"}));
            if returns {
                rows.push(json!({"type": "resume", "session": id}));
            }
        }
        let aside = Self {
            job,
            file,
            said: Vec::new(),
            fork: None,
            error: None,
            left: rows.len(),
        };
        (aside, rows)
    }

    fn hear(&mut self, row: &Value) {
        match row["type"].as_str() {
            Some("say") => self.said.push(text_of(row, "text")),
            Some("result") => {
                self.left = self.left.saturating_sub(1);
                if row["ok"].as_bool() == Some(false) {
                    self.error.get_or_insert(text_of(row, "error"));
                }
                if row["status"].is_object() {
                    self.fork = row["session_id"].as_str().map(str::to_string);
                }
            }
            _ => {}
        }
    }

    fn outcome(self, id: &str) -> Result<Done, String> {
        let copied = match self.job {
            Errand::Copy => {
                let text = std::fs::read_to_string(&self.file).ok();
                let _ = std::fs::remove_file(&self.file);
                text
            }
            _ => None,
        };
        if let Some(error) = self.error.filter(|e| !e.is_empty()) {
            return Err(error);
        }
        let done = match self.job {
            Errand::Copy => copied.map(Done::Copied),
            Errand::Export => self
                .said
                .iter()
                .filter(|s| s.starts_with("exported "))
                .find_map(|s| s.split_once(" to "))
                .map(|(_, to)| Done::Exported(to.trim().to_string())),
            Errand::Fork => self.fork.filter(|fork| fork != id).map(Done::Forked),
        };
        let said = self.said.into_iter().find(|s| !s.trim().is_empty());
        done.ok_or_else(|| said.unwrap_or_else(|| FAILED.into()))
    }
}

enum Done {
    Copied(String),
    Exported(String),
    Forked(String),
}

async fn alone(cwd: PathBuf, id: String, job: Errand) -> Result<Done, String> {
    let (mut engine, rx) = Engine::spawn(&cwd, Some(&id))?;
    let (mut aside, rows) = Aside::new(job, &id, false);
    let mut opened = false;
    while let Ok(msg) = rx.recv().await {
        match msg {
            EngineMsg::Died(reason) => {
                let said = aside.said.pop().filter(|_| !opened);
                return Err(said.unwrap_or(match reason.is_empty() {
                    true => FAILED.into(),
                    false => reason,
                }));
            }
            EngineMsg::Row(row) if row["type"] == "hello" => {
                if row["session_id"].as_str() != Some(&id) {
                    let said = aside.said.pop();
                    return Err(said.unwrap_or_else(|| "This chat could not be opened".into()));
                }
                opened = true;
                aside.said.clear();
                for row in &rows {
                    engine.request(row.clone());
                }
            }
            EngineMsg::Row(row) => aside.hear(&row),
            EngineMsg::Link(_) => {}
        }
        if aside.left == 0 {
            engine.end();
            return aside.outcome(&id);
        }
    }
    Err(FAILED.into())
}

fn apart(machine: &str, id: &str, job: Errand) -> Result<Done, String> {
    let op = match job {
        Errand::Fork => "fork",
        _ => "export",
    };
    let asked = json!({"op": op, "session": id});
    let said = remote::ask_once(machine, asked).map_err(|p| p.text)?;
    if job == Errand::Fork {
        return Ok(Done::Forked(text_of(&said, "session")));
    }
    let text = text_of(&said, "markdown");
    if text.is_empty() {
        return Err("There is nothing in this chat yet.".into());
    }
    if job == Errand::Copy {
        return Ok(Done::Copied(text));
    }
    let downloads = home().join("Downloads");
    let dir = if downloads.is_dir() {
        downloads
    } else {
        home()
    };
    let file = dir.join(format!("gray-{id}.md"));
    std::fs::write(&file, text).map_err(|e| format!("The chat could not be saved: {e}"))?;
    Ok(Done::Exported(file.display().to_string()))
}

pub fn items(menu: PopupMenu, me: &WeakEntity<Gray>, id: &str) -> PopupMenu {
    let item = |name, icon: GIcon, job| choice(me, name, Act::Aside(job, id.into())).icon(icon);
    menu.item(item("Copy chat", GIcon::Copy, Errand::Copy))
        .item(item("Export", GIcon::FileText, Errand::Export))
        .item(item("Fork", GIcon::Branch, Errand::Fork))
}

impl Gray {
    pub fn aside(&mut self, id: String, job: Errand, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(conv) = self.of_session(&id) {
            if conv.running {
                return complain("Wait until this chat has finished.".into(), window, cx);
            }
            if conv.aside.is_some() {
                return;
            }
            let key = conv.key;
            let near = |c: &&mut Conv| c.live() && !remote::far(&c.cwd);
            if let Some(conv) = self.by_key(key).filter(near) {
                let (aside, rows) = Aside::new(job, &id, true);
                conv.aside = Some(aside);
                for row in rows {
                    conv.queue("aside", row);
                }
                return;
            }
        }
        let source = self.source_of(&id);
        let there = |(cwd, _): &(PathBuf, String)| cwd.is_dir() || remote::far(cwd);
        let Some((cwd, _)) = source.filter(there) else {
            return complain("The folder of this chat is gone.".into(), window, cx);
        };
        let of = id.clone();
        let task = cx.background_executor().spawn(async move {
            match remote::split(&cwd) {
                Some((machine, _)) => apart(&machine, &of, job),
                None => alone(cwd, of, job).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.aside_done(&id, done, window, cx)
            });
        })
        .detach();
    }

    fn source_of(&self, id: &str) -> Option<(PathBuf, String)> {
        let listed = self.sessions.iter().find(|s| s.id == id);
        let listed = listed.map(|s| (s.cwd.clone(), s.title.clone()));
        let open = self.of_session(id);
        listed.or_else(|| open.map(|c| (c.cwd.clone(), self.title_of(c))))
    }

    pub fn overheard(
        &mut self,
        key: usize,
        row: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(conv) = self.by_key(key) else {
            return false;
        };
        let answer = conv.answers(row);
        let Some(aside) = conv.aside.as_mut() else {
            return false;
        };
        if answer.is_some_and(|kind| kind != "aside") {
            return false;
        }
        aside.hear(row);
        if aside.left > 0 {
            return true;
        }
        let (Some(aside), Some(id)) = (conv.aside.take(), conv.session.clone()) else {
            return true;
        };
        if row["session_id"].as_str() != Some(&id) {
            conv.release();
        }
        self.aside_done(&id, aside.outcome(&id), window, cx);
        true
    }

    fn model_of(&self, id: &str) -> String {
        let open = self.of_session(id).map(|c| c.model.clone());
        let listed = self.sessions.iter().find(|s| s.id == id);
        open.filter(|model| !model.is_empty())
            .or_else(|| listed.map(|s| s.model.clone()))
            .unwrap_or_default()
    }

    fn keep_model(&self, from: &str, to: &str, window: &mut Window, cx: &mut App) {
        if [from, to].iter().any(|id| id.contains(['/', '\\'])) {
            return;
        }
        let dir = gray_home().join("sessions");
        let open = self.of_session(from).filter(|c| !c.model.is_empty());
        let row = match open {
            Some(c) => json!({"model": c.model, "provider_id": c.provider, "effort": c.effort}),
            None => {
                let saved = std::fs::read(dir.join(format!("{from}.system.json"))).ok();
                let saved = saved.and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
                let Some(mut saved) = saved else { return };
                if let Some(row) = saved.as_object_mut() {
                    row.remove("system");
                }
                saved
            }
        };
        if let Err(e) = std::fs::write(dir.join(format!("{to}.system.json")), row.to_string()) {
            let said = format!("The fork did not keep the model of this chat: {e}");
            complain(said, window, cx);
        }
    }

    fn aside_done(
        &mut self,
        id: &str,
        done: Result<Done, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match done {
            Ok(Done::Copied(text)) => flash::copy(text, cx),
            Ok(Done::Exported(to)) => flash::show(format!("Exported to {to}"), cx),
            Ok(Done::Forked(fork)) => {
                if let Some((cwd, title)) = self.source_of(id) {
                    let far = remote::far(&cwd);
                    if !far {
                        self.keep_model(id, &fork, window, cx);
                    }
                    let model = self.model_of(id);
                    let title: String = title.chars().take(70).collect();
                    let named = format!("{title} (fork)");
                    self.forked_far(&fork, &title, &cwd, cx);
                    self.sessions.insert(
                        0,
                        Session {
                            id: fork.clone(),
                            cwd,
                            title,
                            model,
                            at: model::now(),
                            cut: false,
                        },
                    );
                    if !self.rename_far(&fork, &named, window, cx) {
                        self.rename(&fork, &named, window, cx);
                    }
                    self.act(Act::Tabbed(fork), window, cx);
                    self.refresh_sessions(cx);
                }
                flash::show("Forked", cx);
            }
            Err(error) => complain(error, window, cx),
        }
    }
}

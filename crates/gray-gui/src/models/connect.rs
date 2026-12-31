use std::path::Path;

use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Choice, Gray, Kinds, plainly, reading_dir};
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::models::accounts::rows;
use crate::system::engine::query;
use crate::system::mend;
use crate::system::remote;

pub const OFFERS: &str = "offers";

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Address,
    Key,
    Nothing,
}

pub struct SignIn {
    pub signing: Option<String>,
    pub sign_ins: Vec<String>,
    pub joining: Option<Joining>,
    pub unconfigured: bool,
    pub starting: bool,
    pub first_send: bool,
    pub start_more: bool,
}

pub struct Joining {
    id: String,
    name: String,
    link: Option<String>,
    base: Option<String>,
    model: Option<String>,
    ask: Ask,
    doing: bool,
    wrong: Option<String>,
}

fn kin(id: &str) -> &str {
    match id.split_once(':') {
        Some((plugin, provider)) if plugin != "custom" => provider,
        _ => id,
    }
}

fn listed(catalog: &Value, id: &str) -> Option<String> {
    ["providers", "offers"]
        .iter()
        .filter_map(|part| catalog[part].as_array())
        .flatten()
        .map(|p| text_of(p, "id"))
        .find(|there| kin(there) == kin(id))
}

fn set_up(
    dir: &Path,
    id: &str,
    known: Option<String>,
    mut row: Value,
    lists: bool,
) -> Result<Value, String> {
    let mut there = known;
    if there.is_none()
        && kin(id) != id
        && let Some((machine, _)) = remote::split(dir)
        && let Some((plugin, _)) = id.split_once(':')
    {
        mend::add_plugin(&machine, plugin)?;
        let (_, answers) = query(dir, &[json!({"type": "list_models"})])?;
        there = answers.first().and_then(|a| listed(&a["catalog"], id));
    }
    let there = there.unwrap_or_else(|| id.to_string());
    if !row["provider"].is_null() {
        row["provider"] = json!(there);
    }
    let mut asks = vec![row];
    if lists {
        asks.push(json!({"type": "list_models", "live": true, "provider": there}));
    }
    let (_, mut answers) = query(dir, &asks)?;
    if answers.is_empty() {
        return Err("Gray gave no answer".into());
    }
    let mut said = answers.remove(0);
    if let Some(list) = answers.first_mut() {
        said["catalog"] = list["catalog"].take();
    }
    if said["provider"].is_null() {
        said["provider"] = json!(there);
    }
    Ok(said)
}

fn choice(icon: GIcon, title: String, act: Act) -> Choice {
    Choice {
        icon,
        title,
        detail: String::new(),
        group: "",
        act,
    }
}

impl Gray {
    pub fn offers(&self) -> impl Iterator<Item = &Value> {
        let offers = self.catalog["offers"].as_array().into_iter().flatten();
        offers.filter(|o| !self.providers().any(|p| p["id"] == o["id"]))
    }

    pub fn lent(&self) -> impl Iterator<Item = &Value> {
        let own = self.machines.own["providers"].as_array();
        let away = self.machines.catalog_of.is_some() && self.catalog.is_object();
        own.filter(|_| away).into_iter().flatten().filter(|p| {
            let id = text_of(p, "id");
            let full = |p: &Value| p["models"].as_array().is_some_and(|m| !m.is_empty());
            p["connected"] == true
                && full(p)
                && !mend::nearby(&id)
                && !self
                    .providers()
                    .any(|q| full(q) && kin(&text_of(q, "id")) == kin(&id))
        })
    }

    pub fn load_own(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { query(&crate::app::home(), &[json!({"type": "list_models"})]) });
        cx.spawn(async move |this, cx| {
            let said = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok((_, mut answers)) = said
                    && let Some(answer) = answers.last_mut()
                {
                    this.machines.own = answer["catalog"].take();
                }
                this.refresh_open_picker(cx);
                this.snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn bring_model(
        &mut self,
        id: String,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.lent().find(|p| p["id"] == id.as_str()).cloned() else {
            return;
        };
        let address = text_of(&p, "sublabel");
        let address = address.trim_matches(['(', ')']).to_string();
        let ask = match p["kind"] == "key" {
            true => Ask::Key,
            false => Ask::Nothing,
        };
        self.sign_in.joining = Some(Joining {
            name: text_of(&p, "name"),
            link: None,
            base: id.starts_with("custom:").then_some(address),
            id,
            model: Some(model),
            ask,
            doing: false,
            wrong: None,
        });
        self.picking.picker = None;
        self.open_picker(Kinds::Connect, window, cx);
        if ask == Ask::Nothing {
            self.join(String::new(), window, cx);
        }
    }

    pub fn copy_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self
            .sign_in
            .joining
            .as_ref()
            .and_then(|j| mend::saved_key(&j.id));
        if let Some(key) = key {
            self.join(key, window, cx);
        }
    }

    pub fn removable(&self, id: &str) -> bool {
        self.providers()
            .any(|p| p["id"] == id && p["removable"] == true)
    }

    pub fn has_offers(&self) -> bool {
        self.catalog["offers"].is_array()
    }

    pub fn offer_choices(&self) -> Vec<Choice> {
        if !self.has_offers() {
            return Vec::new();
        }
        let mut out: Vec<Choice> = self
            .offers()
            .map(|o| {
                let mut row = choice(
                    GIcon::Plus,
                    text_of(o, "name"),
                    Act::Connect(text_of(o, "id")),
                );
                row.detail = match o["needs"].as_str() {
                    Some("key") if o["id"] == "fireworks-ai" => "Nexus · API key",
                    Some("key") => "API key",
                    Some("sign_in") => "Sign in",
                    _ => "Connect",
                }
                .into();
                row
            })
            .collect();
        let mut custom = choice(
            GIcon::Globe,
            "Custom server".into(),
            Act::Connect(String::new()),
        );
        custom.detail = "URL".into();
        out.insert(0, custom);
        out
    }

    pub fn connect(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let offer = self.offers().find(|o| o["id"] == id.as_str()).cloned();
        let offer = offer.unwrap_or_default();
        let ask = match offer["needs"].as_str() {
            _ if id.is_empty() => Ask::Address,
            Some("key") => Ask::Key,
            _ => Ask::Nothing,
        };
        self.sign_in.joining = Some(Joining {
            name: match id.is_empty() {
                true => "server".into(),
                false => text_of(&offer, "name"),
            },
            link: offer["key_url"].as_str().map(str::to_string),
            base: None,
            model: None,
            id,
            ask,
            doing: false,
            wrong: None,
        });
        self.picking.picker = None;
        self.open_picker(Kinds::Connect, window, cx);
        if ask == Ask::Nothing {
            self.join(String::new(), window, cx);
        }
    }

    pub fn join_choices(&self) -> Vec<Choice> {
        let Some(j) = &self.sign_in.joining else {
            return Vec::new();
        };
        match j.ask {
            Ask::Key => {
                let copy = (j.model.is_some() && mend::saved_key(&j.id).is_some()).then(|| {
                    choice(
                        GIcon::Plus,
                        "Copy the key from this computer".into(),
                        Act::CopyKey,
                    )
                });
                let link = j.link.clone();
                link.map(|url| choice(GIcon::ExternalLink, "Get a key".into(), Act::Link(url)))
                    .into_iter()
                    .chain(copy)
                    .collect()
            }
            Ask::Nothing if j.wrong.is_some() => {
                let act = Act::Join(String::new());
                vec![choice(GIcon::Undo, "Try again".into(), act)]
            }
            _ => Vec::new(),
        }
    }

    pub fn join_provider(&self) -> Option<(&str, &str)> {
        let j = self.sign_in.joining.as_ref()?;
        Some((
            &j.id,
            if j.id.is_empty() {
                "Custom server"
            } else {
                &j.name
            },
        ))
    }

    pub fn join_hint(&self) -> &'static str {
        match &self.sign_in.joining {
            Some(j) if j.ask == Ask::Address => "https://address/v1",
            Some(j) if j.ask == Ask::Key => "API key",
            _ => "",
        }
    }

    pub fn join_secret(&self) -> bool {
        self.sign_in
            .joining
            .as_ref()
            .is_some_and(|j| j.ask == Ask::Key)
    }

    pub fn join_ready(&self) -> bool {
        self.picking.picker.as_ref().is_some_and(|p| {
            p.kind == Kinds::Connect
                && !self.join_hint().is_empty()
                && matches!(p.shown.as_slice(), [c] if matches!(c.act, Act::Join(_)))
        })
    }

    pub fn join_said(&self) -> Option<String> {
        let j = self.sign_in.joining.as_ref()?;
        match (&j.wrong, j.doing, j.ask) {
            (Some(wrong), ..) => Some(wrong.clone()),
            (_, true, _) if j.model.is_some() => {
                let machine = self.machines.catalog_of.as_deref().unwrap_or_default();
                Some(format!("Setting up {} on {machine}", j.name))
            }
            (_, true, Ask::Nothing) => Some(format!(
                "Connecting to {}. Approve it in your browser if it asks.",
                j.name
            )),
            (_, true, _) => Some(format!("Connecting to {}", j.name)),
            _ => None,
        }
    }

    pub fn typed_join(&mut self, typed: &str) {
        let Some(j) = &self.sign_in.joining else {
            return;
        };
        let Some(picker) = self
            .picking
            .picker
            .as_mut()
            .filter(|p| p.kind == Kinds::Connect)
        else {
            return;
        };
        if j.doing {
            picker.shown.clear();
        } else if j.ask != Ask::Nothing && !typed.trim().is_empty() {
            let title = format!("Connect {}", j.name);
            picker.shown = vec![choice(GIcon::Check, title, Act::Join(typed.trim().into()))];
        }
    }

    pub fn join(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking.picker.is_none() {
            self.open_picker(Kinds::Connect, window, cx);
        }
        let Some(j) = self.sign_in.joining.as_mut().filter(|j| !j.doing) else {
            return;
        };
        let mut row = json!({"type": "connect"});
        match (j.ask, &j.base) {
            (Ask::Address, _) => {
                j.base = Some(typed.clone());
                row["base_url"] = json!(typed);
            }
            (Ask::Key, Some(base)) => {
                row["base_url"] = json!(base);
                row["key"] = json!(typed);
            }
            (Ask::Key, None) => {
                row["provider"] = json!(j.id);
                row["key"] = json!(typed);
            }
            (Ask::Nothing, Some(base)) => row["base_url"] = json!(base),
            (Ask::Nothing, None) => row["provider"] = json!(j.id),
        }
        j.doing = true;
        j.wrong = None;
        let lists = j.model.is_some();
        let id = j.id.clone();
        if let Some(picker) = &mut self.picking.picker {
            picker.shown.clear();
        }
        let dir = reading_dir(&self.conv().cwd);
        let known = listed(&self.catalog, &id);
        let wanted = id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { set_up(&dir, &wanted, known, row, lists) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| this.joined(id, said, window, cx));
        })
        .detach();
        self.sync(cx);
    }

    fn joined(
        &mut self,
        id: String,
        said: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self
            .picking
            .picker
            .as_ref()
            .is_some_and(|p| p.kind == Kinds::Connect);
        let Some(j) = self
            .sign_in
            .joining
            .as_mut()
            .filter(|j| here && j.doing && j.id == id)
        else {
            return self.load_catalog(cx);
        };
        j.doing = false;
        let mut row = match said {
            Ok(row) if row["ok"] == true => row,
            Ok(row) => {
                j.wrong = Some(plainly(text_of(&row, "error")));
                return self.ask_join(window, cx);
            }
            Err(e) => {
                j.wrong = Some(plainly(e));
                return self.ask_join(window, cx);
            }
        };
        if let Some(run) = row["run"].as_array() {
            let run = run.iter().filter_map(Value::as_str).map(str::to_string);
            let run = run.collect::<Vec<_>>();
            let name = j.name.clone();
            self.sign_in.signing = Some(text_of(&row, "provider"));
            self.sign_in.joining = None;
            self.picking.picker = None;
            return self.start_sign_in(name, run, None, window, cx);
        }
        if row["needs"] == "key" {
            j.ask = Ask::Key;
            if let Some(base) = row["base_url"].as_str() {
                j.base = Some(base.to_string());
            }
            return self.ask_join(window, cx);
        }
        let model = j.model.take();
        self.sign_in.joining = None;
        let there = text_of(&row, "provider");
        if let Some(model) = model
            && row["catalog"].is_object()
        {
            self.catalog = row["catalog"].take();
            self.names.take();
            let has = |p: &Value| rows(&p["models"]).any(|m| m["id"] == model.as_str());
            if self
                .providers()
                .any(|p| p["id"] == there.as_str() && has(p))
            {
                self.picking.picker = None;
                self.load_catalog(cx);
                return self.act(Act::Model(there, model), window, cx);
            }
        }
        self.wanted_lane = Some(there);
        if self.sign_in.starting {
            self.picking.picker = None;
            self.load_catalog(cx);
            if self.sign_in.first_send {
                return self.started(window, cx);
            }
            return self.sync(cx);
        }
        self.catalog = Value::Null;
        self.names.take();
        self.picking.picker = None;
        self.open_picker(Kinds::Models, window, cx);
    }

    fn ask_join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picking.picker = None;
        self.open_picker(Kinds::Connect, window, cx);
        let address = self
            .sign_in
            .joining
            .as_ref()
            .filter(|j| j.ask == Ask::Address);
        if let Some(typed) = address.and_then(|j| j.base.clone()) {
            self.search
                .update(cx, |s, cx| s.set_value(typed.clone(), window, cx));
            self.narrow(&typed, cx);
        }
    }

    pub fn disconnect(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let dir = reading_dir(&self.conv().cwd);
        let task = cx
            .background_executor()
            .spawn(async move { query(&dir, &[json!({"type": "disconnect", "provider": id})]) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let wrong = match said {
                    Ok((_, answers)) if answers[0]["ok"] == true => None,
                    Ok((_, answers)) => Some(text_of(&answers[0], "error")),
                    Err(e) => Some(e),
                };
                if let Some(wrong) = wrong {
                    crate::app::complain(wrong, window, cx);
                }
                this.load_catalog(cx);
            });
        })
        .detach();
    }
}

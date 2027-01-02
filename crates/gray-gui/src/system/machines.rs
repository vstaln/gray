use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value, json};

use crate::agents::follow::{self, Relay};
use crate::agents::subagents::Subagent;
use crate::app::{Act, Choice, Conv, Gray, Kinds, Prompt, Session, complain, cut_off, folder_name};
use crate::art::icons::GIcon;
use crate::chat::model::{self, Kind, text_of};
use crate::config::prefs;
use crate::config::settings::{row, section};
use crate::look::theme::Ink;
use crate::system::mend;
use crate::system::parcel::Parcels;
use crate::system::places::{HERE, Places};
use crate::system::remote::{self, Cure};
use crate::view::{lane_row, lanes_column};

const EVERY: Duration = Duration::from_secs(10);
const RESTED: usize = 6;
const ADD: &str = "+";

#[derive(Default)]
pub struct Machine {
    pub sessions: Vec<Value>,
    working: HashMap<String, bool>,
    trouble: Option<String>,
    asking: bool,
    again: bool,
    stamp: Value,
    up: bool,
    skip: usize,
}

pub struct Roam {
    pub machine: String,
    pub path: String,
    pub folders: Option<Result<Vec<String>, String>>,
    pub doing: Option<String>,
    pub cures: Vec<Cure>,
    pub settles: Option<String>,
}

impl Roam {
    pub fn to(machine: String, path: String) -> Self {
        Self {
            machine,
            path,
            folders: None,
            doing: None,
            cures: Vec::new(),
            settles: None,
        }
    }
}

type Catalog = (
    Value,
    Vec<(String, String)>,
    HashMap<String, Vec<(String, String)>>,
);

#[derive(Default)]
pub struct Machines {
    pub list: BTreeMap<String, Machine>,
    pub roam: Option<Roam>,
    pub places: Places,
    pub catalog_of: Option<String>,
    pub own: Value,
    pub unlisted: Option<String>,
    catalogs: HashMap<Option<String>, Catalog>,
    place: Option<String>,
    at: String,
    pub parcels: Parcels,
}

fn file() -> PathBuf {
    crate::data_dir().join("machines.json")
}

impl Machines {
    pub fn load() -> Self {
        let mut saved = prefs::read_object(&file()).unwrap_or_default();
        let list = match saved.remove("machines") {
            Some(Value::Object(list)) => list,
            _ => Map::new(),
        };
        let machine = |sessions: Value| Machine {
            sessions: sessions.as_array().cloned().unwrap_or_default(),
            ..Machine::default()
        };
        let place = saved.remove("place");
        let place = place.and_then(|p| Some(p.as_str()?.to_string()));
        Self {
            places: Places::load(&saved.remove("runs_on").unwrap_or_default()),
            place: place.filter(|p| p.is_empty() || list.contains_key(p)),
            list: list
                .into_iter()
                .filter(|(name, _)| remote::proper(name))
                .map(|(name, sessions)| (name, machine(sessions)))
                .collect(),
            ..Self::default()
        }
    }

    pub fn save(&self) {
        let list = self.list.iter();
        let list: Map<String, Value> = list
            .map(|(name, m)| (name.clone(), json!(m.sessions)))
            .collect();
        let written = prefs::read_object(&file()).and_then(|mut saved| {
            saved.insert("machines".into(), list.into());
            saved.insert("place".into(), json!(self.place));
            saved.insert("runs_on".into(), self.places.saved());
            prefs::write_object(&file(), &saved)
        });
        prefs::settle(&file(), written);
    }

    pub fn show(&mut self, place: Option<String>) {
        self.place = place;
        self.save();
    }

    pub fn shows(&self, cwd: &Path) -> bool {
        let Some(place) = &self.place else {
            return true;
        };
        match remote::split(cwd) {
            Some((machine, _)) => machine == *place,
            None => place.is_empty(),
        }
    }

    pub fn empty(&self) -> Option<String> {
        let place = self.place.as_ref()?;
        let Some(machine) = self.list.get(place) else {
            return Some("Loading chats…".into());
        };
        Some(match &machine.trouble {
            Some(trouble) => trouble.clone(),
            None if machine.asking => format!("Connecting to {place}"),
            None => format!("No chats on {place} yet"),
        })
    }

    pub fn working(&self, id: &str) -> Option<bool> {
        self.list.values().find_map(|m| m.working.get(id).copied())
    }

    pub fn told(&self) -> String {
        match &self.roam {
            Some(roam) => match &roam.folders {
                Some(Err(why)) => why.clone(),
                Some(Ok(_)) => "Nothing matches".into(),
                None => match &roam.doing {
                    Some(doing) => doing.clone(),
                    None => format!("Connecting to {}", roam.machine),
                },
            },
            None => String::new(),
        }
    }

    pub fn trouble(&self, kind: Kinds) -> Option<String> {
        if kind == Kinds::Runs {
            return self.places.trouble.clone();
        }
        if kind == Kinds::Models {
            return self.unlisted.clone();
        }
        if kind == Kinds::Folders {
            return self.list.get(&self.at)?.trouble.clone();
        }
        let offers = |r: &&Roam| !r.cures.is_empty() || r.settles.is_some();
        let roam = self.roam.as_ref().filter(offers)?;
        let shown = roam.folders.as_ref().filter(|_| kind == Kinds::Roam)?;
        shown.as_ref().err().cloned()
    }
}

pub fn named(cwd: &Path) -> Option<String> {
    let (machine, path) = remote::split(cwd)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    Some(format!("{} on {machine}", name.unwrap_or("/".into())))
}

fn title(session: &Value) -> String {
    ["title", "first_user_text", "last_user_text"]
        .iter()
        .filter_map(|k| session[*k].as_str()?.lines().find(|l| !l.trim().is_empty()))
        .map(|l| l.trim().to_string())
        .next()
        .unwrap_or_else(|| "Untitled".into())
}

pub fn choice(icon: GIcon, title: String, detail: String, act: Act) -> Choice {
    Choice {
        icon,
        title,
        detail,
        group: "",
        act,
    }
}

impl Gray {
    pub fn folder_choices(&self) -> Vec<Choice> {
        let at = &self.machines.at;
        let browse = match at.is_empty() {
            true => Act::Browse,
            false => Act::Machine(at.clone()),
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for session in &self.sessions {
            let cwd = &session.cwd;
            let (machine, path) = match remote::split(cwd) {
                Some(there) => there,
                None if cwd.is_dir() => (String::new(), cwd.clone()),
                None => continue,
            };
            if machine != *at || !seen.insert(cwd) {
                continue;
            }
            let name = match (machine.is_empty(), path.file_name()) {
                (false, Some(name)) => name.to_string_lossy().into_owned(),
                (false, None) => "/".into(),
                (true, _) => folder_name(cwd),
            };
            let detail = path.display().to_string();
            out.push(choice(
                GIcon::Folder,
                name,
                detail,
                Act::Folder(cwd.clone()),
            ));
        }
        out.push(choice(
            GIcon::FolderOpen,
            "Browse".into(),
            String::new(),
            browse,
        ));
        out
    }

    pub fn place_kind(kind: Kinds) -> bool {
        matches!(kind, Kinds::Folders | Kinds::Roam | Kinds::Password)
    }

    pub fn place_at(&self, kind: Kinds) -> &str {
        match kind {
            Kinds::Folders => &self.machines.at,
            _ => self.machines.roam.as_ref().map_or("", |r| &r.machine),
        }
    }

    pub fn settle_place(&mut self) {
        let here = remote::split(&self.conv().cwd).map(|(machine, _)| machine);
        let known = here.filter(|m| self.machines.list.contains_key(m));
        self.machines.at = known.unwrap_or_default();
    }

    pub fn show_place(&mut self, place: &str, window: &mut Window, cx: &mut Context<Self>) {
        let kind = match place == ADD {
            true => Kinds::Machines,
            false => Kinds::Folders,
        };
        if kind == Kinds::Folders {
            self.machines.at = place.into();
        }
        if self.picking.picker.as_ref().is_none_or(|p| p.kind != kind) {
            return self.open_picker(kind, window, cx);
        }
        self.search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.refill(kind, cx);
    }

    pub fn step_place(
        &mut self,
        kind: Kinds,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = self.machines.list.keys().map(String::as_str);
        let places: Vec<&str> = [""].into_iter().chain(names).collect();
        let now = self.place_at(kind);
        let at = places.iter().position(|p| *p == now).unwrap_or(0) as isize;
        let next = places[(at + by).rem_euclid(places.len() as isize) as usize].to_string();
        self.show_place(&next, window, cx);
    }

    pub fn place_column(
        &self,
        kind: Kinds,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let now = self.place_at(kind);
        let entry = |place: &str, name: &str, icon: GIcon, state: Option<AnyElement>| {
            let to = place.to_string();
            let icon = Icon::new(icon).size(px(15.)).flex_none();
            lane_row(
                SharedString::from(format!("place-{to}")),
                place == now,
                icon.into_any_element(),
                name.into(),
                ink,
            )
            .children(state)
            .on_click(cx.listener(move |this, _, window, cx| this.show_place(&to, window, cx)))
        };
        let machines = self.machines.list.iter().map(|(name, machine)| {
            let tint = match &machine.trouble {
                Some(_) => Some(ink.warn),
                None => machine.up.then_some(ink.add),
            };
            let state = tint.map(|tint| {
                let dot = div().flex_none().size(px(6.)).rounded_full();
                dot.bg(tint).into_any_element()
            });
            entry(name, name, GIcon::SquareTerminal, state)
        });
        let machines: Vec<_> = machines.collect();
        let here = entry("", HERE, GIcon::SquareTerminal, None);
        let add = entry(ADD, "Add a machine", GIcon::Plus, None);
        lanes_column(ink).child(here).children(machines).child(add)
    }

    pub fn place_menu(&self, ink: &Ink, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let place = self.machines.place.clone();
        let names: Vec<String> = self.machines.list.keys().cloned().collect();
        let me = cx.weak_entity();
        let title = match place.as_deref() {
            None => "All chats".to_string(),
            Some("") => HERE.to_string(),
            Some(name) => name.to_string(),
        };
        let icon = Icon::new(GIcon::ChevronDown);
        let label = h_flex()
            .min_w_0()
            .gap(px(5.))
            .child(div().min_w_0().truncate().child(title))
            .child(icon.size(px(12.)).flex_none().text_color(ink.mute));
        Button::new("place")
            .ghost()
            .px(px(6.))
            .child(label)
            .dropdown_menu(move |menu, _, _| {
                let item = |name: String, act: Act| {
                    let me = me.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let act = act.clone();
                        let _ = me.update(cx, |this, cx| this.act(act, window, cx));
                    })
                };
                let show = |name: &str, to: Option<String>| {
                    let on = place == to;
                    item(name.into(), Act::Place(to)).checked(on)
                };
                let mut menu = menu
                    .item(show("All chats", None))
                    .item(show(HERE, Some(String::new())));
                for name in &names {
                    menu = menu.item(show(name, Some(name.clone())));
                }
                menu = menu.separator();
                for name in &names {
                    menu = menu.item(item(
                        format!("New chat on {name}"),
                        Act::Machine(name.clone()),
                    ));
                }
                menu.item(item("Add a machine".into(), Act::Pick(Kinds::Machines)))
            })
    }

    pub fn roams(&self) -> bool {
        self.prefs.shows("machines") && !self.machines.list.is_empty()
    }

    pub fn machine_choices(&self) -> Vec<Choice> {
        if !self.prefs.shows("machines") {
            return Vec::new();
        }
        remote::configured()
            .into_iter()
            .filter(|name| !self.machines.list.contains_key(name))
            .map(|name| {
                let act = Act::Machine(name.clone());
                choice(GIcon::SquareTerminal, name, String::new(), act)
            })
            .collect()
    }

    pub fn roam_choices(&self) -> Vec<Choice> {
        if !self.prefs.shows("machines") {
            return Vec::new();
        }
        let Some(roam) = &self.machines.roam else {
            return Vec::new();
        };
        let Some(Ok(folders)) = &roam.folders else {
            let name = &roam.machine;
            let offer = |cure: &Cure| {
                let (icon, title) = match cure {
                    Cure::Trust(_) => (GIcon::Check, format!("Trust {name} and connect")),
                    Cure::Password | Cure::SignIn(_) => {
                        (GIcon::SquareTerminal, "Sign in with a password".into())
                    }
                    Cure::Install => (GIcon::Plus, format!("Install Gray on {name}")),
                    Cure::Share => (GIcon::Check, format!("Copy my API keys to {name}")),
                    Cure::Skip => (GIcon::Folder, "Continue without them".into()),
                };
                let detail = match cure {
                    Cure::Password | Cure::SignIn(_) => "Adds this computer's SSH key to it",
                    _ => "",
                };
                let act = Act::Mend(name.clone(), cure.clone());
                choice(icon, title, detail.into(), act)
            };
            let mut out: Vec<Choice> = roam.cures.iter().map(offer).collect();
            if roam.settles.is_some() && roam.folders.is_some() {
                out.push(choice(
                    GIcon::SquareTerminal,
                    HERE.into(),
                    String::new(),
                    Act::RunOn(String::new()),
                ));
            }
            return out;
        };
        let here = remote::join(&roam.machine, &roam.path);
        let go = |path: &Path| Act::Roam(roam.machine.clone(), path.display().to_string());
        let path = Path::new(&roam.path);
        let open = format!("Open {}", folder_name(&here));
        let mut out = vec![choice(
            GIcon::Check,
            open,
            roam.path.clone(),
            Act::Folder(here),
        )];
        out.extend(path.parent().map(|up| {
            choice(
                GIcon::ArrowUp,
                "Up".into(),
                up.display().to_string(),
                go(up),
            )
        }));
        out.extend(folders.iter().map(|name| {
            choice(
                GIcon::Folder,
                name.clone(),
                String::new(),
                go(&path.join(name)),
            )
        }));
        out
    }

    pub fn on_this_computer(&self) -> bool {
        self.machines.at.is_empty()
    }

    pub fn typed_machine(&mut self, typed: &str) {
        let query = typed.trim();
        let at = self.machines.at.clone();
        let roaming = self.machines.roam.as_ref().map(|r| r.machine.clone());
        let Some(picker) = &mut self.picking.picker else {
            return;
        };
        let found = match picker.kind {
            Kinds::Machines if remote::proper(query) => choice(
                GIcon::Plus,
                format!("Connect to {query}"),
                String::new(),
                Act::Machine(query.into()),
            ),
            Kinds::Password if !typed.is_empty() => {
                let Some(machine) = roaming else { return };
                choice(
                    GIcon::Check,
                    format!("Sign in to {machine}"),
                    String::new(),
                    Act::Mend(machine, Cure::SignIn(typed.into())),
                )
            }
            Kinds::Roam if query.starts_with(['/', '~']) => {
                let Some(machine) = roaming else { return };
                choice(
                    GIcon::Folder,
                    format!("Go to {query}"),
                    String::new(),
                    Act::Roam(machine, query.into()),
                )
            }
            Kinds::Folders if !at.is_empty() && query.starts_with(['/', '~']) => choice(
                GIcon::Folder,
                format!("Go to {query}"),
                String::new(),
                Act::Roam(at, query.into()),
            ),
            _ => return,
        };
        let same = |c: &Choice| matches!((&c.act, &found.act), (Act::Machine(a), Act::Machine(b)) if a == b);
        if !picker.shown.iter().any(same) {
            picker.shown.push(found);
        }
    }

    pub fn roam(
        &mut self,
        machine: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.machines.roam = Some(Roam::to(machine.clone(), path.clone()));
        self.open_picker(Kinds::Roam, window, cx);
        self.reach(machine, path, window, cx);
    }

    pub fn mend(
        &mut self,
        machine: String,
        cure: Cure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cure == Cure::Password {
            return self.open_picker(Kinds::Password, window, cx);
        }
        let before = self.machines.roam.take();
        let (settles, path) = before
            .and_then(|r| Some((r.settles?, r.path)))
            .map_or_else(Default::default, |(place, path)| (Some(place), path));
        self.machines.roam = Some(Roam {
            doing: Some(mend::doing(&machine, &cure)),
            settles,
            ..Roam::to(machine.clone(), path.clone())
        });
        self.open_picker(Kinds::Roam, window, cx);
        let (name, wanted) = (machine.clone(), cure.clone());
        let task = cx
            .background_executor()
            .spawn(async move { mend::mend(&name, &wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(roam) = this.machines.roam.as_mut().filter(|r| r.machine == machine)
                else {
                    return;
                };
                let (text, cures) = match said {
                    Ok(None) => {
                        roam.doing = None;
                        return this.reach(machine, path, window, cx);
                    }
                    Ok(Some(next)) => (next.text, next.cures),
                    Err(text) => {
                        let again = match cure {
                            Cure::SignIn(_) => vec![Cure::Password],
                            Cure::Install => vec![Cure::Install],
                            Cure::Share => vec![Cure::Share, Cure::Skip],
                            _ => Vec::new(),
                        };
                        (text, again)
                    }
                };
                roam.folders = Some(Err(text));
                roam.cures = cures;
                this.refill(Kinds::Roam, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reach(
        &mut self,
        machine: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = json!({"op": "folders", "path": path});
        let name = machine.clone();
        let task = cx
            .background_executor()
            .spawn(async move { remote::ask(&name, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let settles = this.settling().map(str::to_string);
                let new = said.is_ok() && !this.machines.list.contains_key(&machine);
                if new {
                    this.machines
                        .list
                        .insert(machine.clone(), Machine::default());
                    this.machines.save();
                    this.ask_machine(machine.clone(), cx);
                }
                let same = |r: &&mut Roam| r.machine == machine && r.path == path;
                let Some(roam) = this.machines.roam.as_mut().filter(same) else {
                    return;
                };
                match said {
                    Ok(said) if settles.is_some() => {
                        let folder = remote::join(&machine, &text_of(&said, "path"));
                        let place = settles.unwrap_or_default();
                        return this.settle_in(&place, folder, window, cx);
                    }
                    Ok(said) => {
                        let names = said["folders"].as_array().into_iter().flatten();
                        let names = names.filter_map(|n| Some(n.as_str()?.to_string()));
                        roam.folders = Some(Ok(names.collect()));
                        roam.path = text_of(&said, "path");
                    }
                    Err(problem) => {
                        roam.folders = Some(Err(problem.text));
                        roam.cures = problem.cure.into_iter().collect();
                    }
                }
                this.refill(Kinds::Roam, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn forget_machine(&mut self, machine: &str, cx: &mut Context<Self>) {
        self.machines.list.remove(machine);
        self.machines.place.take_if(|p| p == machine);
        self.machines.places.forget(machine);
        self.machines.save();
        let name = machine.to_string();
        cx.background_executor()
            .spawn(async move { remote::forget(&name) })
            .detach();
        self.sessions
            .retain(|s| remote::split(&s.cwd).is_none_or(|(m, _)| m != machine));
        self.subagents
            .retain(|s| s.machine.as_deref() != Some(machine));
        self.sync(cx);
    }

    pub fn watch_machines(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let there = this.update(cx, |this, cx| {
                    this.machines.places.read();
                    let names: Vec<String> = this
                        .machines
                        .list
                        .iter_mut()
                        .filter_map(|(name, m)| {
                            m.skip = m.skip.saturating_sub(1);
                            (m.skip == 0).then(|| name.clone())
                        })
                        .collect();
                    for name in names {
                        this.ask_machine(name, cx);
                    }
                });
                if there.is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    fn ask_machine(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(machine) = self.machines.list.get_mut(&name) else {
            return;
        };
        if machine.asking {
            machine.again = true;
            return;
        }
        machine.asking = true;
        let asked = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { remote::ask(&asked, &json!({"op": "sessions", "limit": 200})) });
        cx.spawn(async move |this, cx| {
            let said = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(machine) = this.machines.list.get_mut(&name) else {
                    return;
                };
                machine.asking = false;
                let again = std::mem::take(&mut machine.again);
                machine.up = said.is_ok();
                let up = machine.up;
                let mut changed = false;
                match said {
                    Ok(mut said) => {
                        machine.trouble = None;
                        let open = said["open"].as_object().into_iter().flatten();
                        machine.working =
                            open.map(|(id, busy)| (id.clone(), *busy == true)).collect();
                        if let Value::Array(sessions) = said["sessions"].take() {
                            changed = machine.sessions != sessions;
                            machine.sessions = sessions;
                        }
                    }
                    Err(problem) => {
                        machine.trouble = Some(problem.text);
                        machine.working.clear();
                        machine.skip = RESTED;
                    }
                }
                if changed {
                    this.machines.save();
                }
                this.merge_machines();
                if changed {
                    this.refill(Kinds::Folders, cx);
                }
                if again {
                    this.ask_machine(name, cx);
                } else if up {
                    this.ask_subagents(name, cx);
                }
                this.sync(cx);
            });
        })
        .detach();
    }

    pub fn merge_machines(&mut self) {
        self.sessions.retain(|s| !remote::far(&s.cwd));
        let mut known: HashSet<String> = self.sessions.iter().map(|s| s.id.clone()).collect();
        for (name, machine) in &self.machines.list {
            for session in &machine.sessions {
                let id = text_of(session, "id");
                if known.insert(id.clone()) {
                    self.sessions.push(Session {
                        id,
                        cwd: remote::join(name, &text_of(session, "cwd")),
                        title: title(session),
                        model: text_of(session, "model"),
                        at: session["last_message_at"].as_u64().unwrap_or_default(),
                        cut: cut_off(session),
                    });
                }
            }
        }
        self.sessions.sort_by_key(|s| std::cmp::Reverse(s.at));
    }

    pub fn swap_catalog(&mut self) -> bool {
        let machine = remote::split(&self.conv().cwd).map(|(m, _)| m);
        if machine == self.machines.catalog_of {
            return false;
        }
        let old = std::mem::replace(&mut self.machines.catalog_of, machine.clone());
        self.machines.unlisted = None;
        let now = self.machines.catalogs.remove(&machine);
        let (catalog, commands, command_args) = now.unwrap_or_default();
        let fresh = !catalog.is_object();
        let before = (
            std::mem::replace(&mut self.catalog, catalog),
            std::mem::replace(&mut self.picking.commands, commands),
            std::mem::replace(&mut self.picking.command_args, command_args),
        );
        self.names.take();
        self.machines.catalogs.insert(old, before);
        fresh
    }

    pub fn join_chat(&self, key: usize, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        cx.defer(move |cx| {
            let Some(main) = cx.windows().into_iter().next() else {
                return;
            };
            let _ = main.update(cx, |_, window, cx| {
                let _ = me.update(cx, |this, cx| {
                    if !this.ensure_engine(key, window, cx)
                        && let Some(conv) = this.by_key(key)
                    {
                        conv.loading = false;
                    }
                    this.sync(cx);
                });
            });
        });
    }

    pub fn rejoin_held(&self, cx: &mut Context<Self>) {
        if !crate::system::engine::lasting() {
            return;
        }
        let task = cx.background_executor().spawn(async { remote::held() });
        cx.spawn(async move |this, cx| {
            let held = task.await;
            let _ = this.update(cx, |this, cx| {
                for (session, cwd) in held {
                    let known = |c: &&Conv| c.session.as_ref() == Some(&session);
                    let key = match this.convs.iter().find(known) {
                        Some(conv) if conv.live() => continue,
                        Some(conv) => conv.key,
                        None => {
                            let key = this.token();
                            let mut conv = Conv::default();
                            conv.key = key;
                            conv.cwd = cwd;
                            conv.session = Some(session);
                            conv.loading = true;
                            this.convs.push(conv);
                            key
                        }
                    };
                    this.join_chat(key, cx);
                }
            });
        })
        .detach();
    }

    pub fn adrift(&self, key: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(conv) = self.known(key).filter(|c| c.away.is_some()) else {
            return false;
        };
        conv.hurry();
        let machine = remote::machine(&conv.cwd).unwrap_or_else(|| remote::HERE.into());
        let said = format!("Not connected to {machine}. Try again when it is back.");
        window.push_notification(Notification::new().message(said), cx);
        true
    }

    pub fn rename_far(
        &mut self,
        id: &str,
        said: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let Some((name, _)) = remote::split(&session.cwd) else {
            return false;
        };
        let title: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(80).collect();
        if title == session.title {
            return true;
        }
        if !title.is_empty() {
            session.title = title.clone();
        }
        let machine = self.machines.list.get_mut(&name);
        let saved = machine.and_then(|m| m.sessions.iter_mut().find(|s| s["id"] == id));
        if let Some(saved) = saved {
            saved["title"] = json!(Some(&title).filter(|t| !t.is_empty()));
        }
        let asked = json!({"op": "rename", "session": id, "title": title});
        self.change_far(name, asked, window, cx);
        true
    }

    pub fn change_far(
        &mut self,
        name: String,
        asked: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { remote::ask(&to, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(problem) = done {
                    complain(problem.text, window, cx);
                }
                this.ask_machine(name, cx);
            });
        })
        .detach();
    }

    pub fn forked_far(&mut self, fork: &str, title: &str, cwd: &Path, cx: &mut Context<Self>) {
        let Some((name, path)) = remote::split(cwd) else {
            return;
        };
        if let Some(machine) = self.machines.list.get_mut(&name) {
            machine.sessions.push(json!({
                "id": fork, "cwd": path, "title": format!("{title} (fork)"),
                "last_message_at": model::now(),
            }));
        }
        self.ask_machine(name, cx);
    }

    pub fn ask_subagents(&mut self, name: String, cx: &mut Context<Self>) {
        let there = |cwd: &Path| remote::split(cwd).is_some_and(|(m, _)| m == name);
        if !self.convs.iter().any(|c| there(&c.cwd)) {
            return;
        }
        let far = |s: &&Subagent| s.machine.as_ref() == Some(&name);
        let busy = self.subagents.iter().filter(far).any(|s| s.running);
        let Some(machine) = self.machines.list.get(&name) else {
            return;
        };
        let asked = json!({"op": "subagents", "stamp": machine.stamp, "busy": busy});
        let to = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { remote::ask(&to, &asked) });
        cx.spawn(async move |this, cx| {
            let Ok(said) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(machine) = this.machines.list.get_mut(&name) else {
                    return;
                };
                machine.stamp = said["stamp"].clone();
                this.heard_subagents(&name, &said["entries"], cx);
            });
        })
        .detach();
    }

    pub fn heard_far(&mut self, key: usize, row: &Value, cx: &mut Context<Self>) -> bool {
        let side = self.side_of(key);
        let Some(conv) = self.known(key) else {
            return false;
        };
        let near = conv.near();
        let machine = remote::machine(&conv.cwd);
        if machine.is_none() && !near {
            return false;
        }
        if near && row["type"] == "hello" {
            self.sign_in.unconfigured = row["unconfigured"] == true;
        }
        if let Some(machine) = machine
            && ["turn_start", "turn_end"].contains(&row["type"].as_str().unwrap_or_default())
        {
            self.ask_machine(machine, cx);
        }
        let watched = self.known(key).is_some_and(|c| self.subagent(c).is_some());
        let Some(conv) = self.by_key(key) else {
            return false;
        };
        match row["type"].as_str().unwrap_or_default() {
            "snapshot" => {
                let first = std::mem::take(&mut conv.loading);
                conv.recount(row);
                conv.settle();
                let trouble = conv.trouble.clone();
                conv.welcome(&row["hello"]);
                if watched {
                    conv.trouble = trouble;
                }
                if conv.near() && conv.ready && conv.outbox.is_empty() {
                    if !conv.pending.values().any(|k| *k == "status") {
                        conv.post("status", json!({"type": "status"}));
                    }
                    if !conv.pending.values().any(|k| *k == "jobs") {
                        conv.post("jobs", json!({"type": "jobs"}));
                    }
                }
                self.sync(cx);
                if let Some(side) = side.filter(|_| first) {
                    self.arrive(side, cx);
                }
                true
            }
            "hello" => {
                let unread = std::mem::take(&mut conv.loading) && conv.session.is_some();
                conv.welcome(row);
                if unread {
                    conv.post("history", json!({"type": "history"}));
                }
                true
            }
            "answered" => {
                conv.ask.take_if(|ask| ask.id == row["ask_id"]);
                true
            }
            "turn_start" => {
                conv.ask = None;
                if row["elsewhere"] == true {
                    conv.wait_behind();
                }
                false
            }
            "turn_end" => {
                if let (Some(took), Some(turn)) = (row["took"].as_u64(), conv.turns.last_mut()) {
                    turn.started = model::now().saturating_sub(took);
                }
                false
            }
            _ => false,
        }
    }

    pub fn machine_rows(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        if !self.prefs.shows("machines") {
            return v_flex();
        }
        let rows = self.machines.list.iter().map(|(name, machine)| {
            let (gone, there, new) = (name.clone(), name.clone(), name.clone());
            let show = Button::new(SharedString::from(format!("show-{name}")))
                .ghost()
                .small()
                .label("Show chats")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Place(Some(there.clone())), window, cx)
                }));
            let start = Button::new(SharedString::from(format!("start-{name}")))
                .ghost()
                .small()
                .label("New chat")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(Act::Machine(new.clone()), window, cx)
                }));
            let remove = Button::new(SharedString::from(format!("forget-{name}")))
                .ghost()
                .small()
                .label("Remove")
                .on_click(cx.listener(move |this, _, _, cx| this.forget_machine(&gone, cx)));
            v_flex()
                .child(row(
                    name.clone(),
                    h_flex().gap(px(4.)).child(show).child(start).child(remove),
                    ink,
                ))
                .when_some(machine.trouble.clone(), |s, trouble| {
                    s.child(div().py(ink.gap(6.)).text_color(ink.del).child(trouble))
                })
        });
        let rows: Vec<Div> = rows.collect();
        let add = Button::new("add-machine")
            .ghost()
            .small()
            .icon(GIcon::Plus)
            .label("Add a machine")
            .on_click(
                cx.listener(|this, _, window, cx| this.act(Act::Pick(Kinds::Machines), window, cx)),
            );
        v_flex()
            .child(section("Other machines", ink))
            .children(rows)
            .child(h_flex().py(ink.gap(8.)).ml(px(-8.)).child(add))
    }
}

impl Conv {
    fn recount(&mut self, row: &Value) {
        let waiting = self.turns.pop_if(|t| t.running && !t.confirmed);
        let items = row["items"].as_array().cloned().unwrap_or_default();
        let running = row["running"] == true;
        let mut turns = model::from_history(&items);
        crate::models::limits::restore(self.session.as_deref(), &mut turns);
        if self.near() {
            crate::code::edited::restore(self.session.as_deref(), &mut turns);
            self.bookmarks = crate::chat::bookmarks::load(self.session.as_deref());
        }
        if running {
            follow::resume(&mut turns, &items);
        }
        for (new, old) in turns.iter_mut().zip(&self.turns) {
            new.open = old.open;
            new.changed = old.changed;
            for (a, b) in new.items.iter_mut().zip(&old.items) {
                a.open = b.open;
                a.spread = b.spread;
                a.whole = b.whole;
            }
        }
        let asked = |t: &model::Turn| {
            t.items.iter().find_map(|i| match &i.kind {
                Kind::User { text, .. } => Some(text.trim().to_string()),
                _ => None,
            })
        };
        let taken = !self.owes("prompt")
            && waiting.as_ref().and_then(asked) == turns.last().and_then(asked);
        let waiting = waiting.filter(|_| !taken);
        if let Some(end) = items.iter().rfind(|i| i["usage"].is_object()) {
            self.usage.look(&end["usage"]);
        }
        self.usage.saved(row);
        self.running = running || waiting.is_some();
        model::still(&mut turns);
        self.turns = turns;
        self.turns.extend(waiting);
        self.ask = None;
    }

    fn settle(&mut self) {
        let done = |p: &Prompt| match p.relay {
            Some(Relay::Sent(at)) => {
                follow::arrived(self, &p.text) || model::now().saturating_sub(at) > follow::LINGER
            }
            _ => false,
        };
        let mut done = self.queued.iter().map(done).collect::<Vec<_>>().into_iter();
        self.queued.retain(|_| !done.next().unwrap_or(false));
    }

    fn wait_behind(&mut self) {
        let Some(turn) = self.turns.pop_if(|t| t.running && !t.confirmed) else {
            return;
        };
        for item in turn.items {
            if let Kind::User { text, files } = item.kind {
                self.sent_already(text, files);
            }
        }
    }
}

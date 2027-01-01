use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use gpui_kit::component::button::Button;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{Icon, Sizable, WindowExt as _, h_flex};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::app::{Act, Choice, Gray, Kinds, complain, folder_name, home};
use crate::art::icons::GIcon;
use crate::chat::model::text_of;
use crate::code::worktree;
use crate::config::prefs;
use crate::look::theme::{Ink, ink};
use crate::system::machines::{Machines, Roam, choice};
use crate::system::remote;

pub const HERE: &str = "This computer";
const LOCAL: &str = "local";
const HOME: &str = "~";

struct Spot {
    host: Option<String>,
    dir: String,
    starts: bool,
}

#[derive(Default)]
pub struct Places {
    spots: BTreeMap<String, Spot>,
    default: Option<String>,
    configured: bool,
    chosen: Option<String>,
    pub trouble: Option<String>,
    folders: BTreeMap<String, String>,
}

fn texts(row: &Value) -> BTreeMap<String, String> {
    let rows = row.as_object().into_iter().flatten();
    rows.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .collect()
}

impl Places {
    pub fn load(saved: &Value) -> Self {
        let mut places = Self {
            chosen: saved["place"].as_str().map(str::to_string),
            folders: texts(&saved["folders"]),
            ..Self::default()
        };
        places.read();
        places
    }

    pub fn saved(&self) -> Value {
        json!({
            "place": self.chosen,
            "folders": self.folders,
        })
    }

    pub fn read(&mut self) {
        self.configured = !remote::configured().is_empty();
        let file = prefs::gray_home().join("places.json");
        let read = prefs::read_object(&file);
        self.trouble = read.as_ref().err().cloned();
        let Ok(said) = read else {
            return;
        };
        let default = said.get("default").and_then(Value::as_str);
        let default = default.filter(|d| *d != LOCAL).unwrap_or_default();
        self.default = file.exists().then(|| default.to_string());
        let spots = said.get("places").and_then(Value::as_object);
        let spots = spots.into_iter().flatten();
        self.spots = spots
            .filter(|(name, _)| *name != LOCAL && remote::proper(name))
            .map(|(name, row)| {
                let dir = Some(text_of(row, "dir")).filter(|d| !d.is_empty());
                let spot = Spot {
                    host: row["host"].as_str().map(str::to_string),
                    dir: dir.unwrap_or_else(|| HOME.into()),
                    starts: row["up"].as_str().is_some_and(|up| !up.trim().is_empty()),
                };
                (name.clone(), spot)
            })
            .collect();
        let off = |(name, s): &(&String, &Spot)| s.starts && s.host.as_ref() != Some(*name);
        let off = self.spots.iter().filter(off);
        *remote::lock(&remote::OFF) = off.map(|(name, _)| name.clone()).collect();
    }

    fn standing(&self) -> Option<&str> {
        self.chosen.as_deref().or(self.default.as_deref())
    }

    fn starts(&self, place: &str) -> bool {
        self.spots.get(place).is_some_and(|s| s.starts)
    }

    fn on(&self, place: &str) -> bool {
        self.spots.get(place).is_some_and(|s| s.host.is_some())
    }

    fn host(&self, place: &str) -> Option<String> {
        match self.spots.get(place) {
            Some(spot) if spot.starts => spot.host.clone(),
            Some(Spot {
                host: Some(host), ..
            }) => Some(host.clone()),
            _ => Some(place.to_string()),
        }
    }

    fn dir(&self, place: &str) -> &str {
        self.spots.get(place).map_or(HOME, |s| &s.dir)
    }

    fn of(&self, cwd: &Path) -> String {
        let Some((machine, _)) = remote::split(cwd) else {
            return String::new();
        };
        let there = |place: &&str| self.host(place).as_ref() == Some(&machine);
        let standing = self.standing().filter(|p| !p.is_empty());
        let names = self.spots.keys().map(String::as_str);
        let found = standing.into_iter().chain(names).find(there);
        found.map(str::to_string).unwrap_or(machine)
    }

    fn keep(&mut self, cwd: &Path) {
        let path = match remote::split(cwd) {
            Some((_, path)) if path.parent().is_none() => return,
            Some((_, path)) => path,
            None => cwd.to_path_buf(),
        };
        self.folders
            .insert(self.of(cwd), path.display().to_string());
    }

    pub fn forget(&mut self, machine: &str) {
        self.folders.remove(machine);
        self.chosen.take_if(|c| c == machine);
    }
}

fn ask(args: &[&str]) -> Result<String, String> {
    let out = crate::command(crate::system::engine::binary())
        .args(["subagents", "places"])
        .args(args)
        .current_dir(home())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Gray did not start: {e}"))?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let said = match serde_json::from_str::<Value>(&said) {
        Ok(row) if row.is_object() => text_of(&row, "text").trim().to_string(),
        _ => said,
    };
    if out.status.success() {
        return Ok(said);
    }
    let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if why.is_empty() { said } else { why })
}

fn switch_on(place: &str) -> Result<String, String> {
    let said = ask(&["up", place])?;
    let host = said.lines().last().unwrap_or_default().trim();
    if remote::proper(host) {
        return Ok(host.to_string());
    }
    let why = said.lines().find(|l| !l.trim().is_empty());
    Err(format!(
        "{place} did not start. {}",
        why.unwrap_or("It gave no address.")
    ))
}

impl Machines {
    fn last_folder(&self, place: &str) -> Option<PathBuf> {
        let kept = self.places.folders.get(place);
        if place.is_empty() {
            return kept.map(PathBuf::from).filter(|p| p.is_dir());
        }
        let host = self.places.host(place)?;
        let newest = || {
            let rows = self.list.get(&host)?.sessions.iter();
            let newest = rows.max_by_key(|s| s["last_message_at"].as_u64())?;
            Some(text_of(newest, "cwd")).filter(|cwd| !cwd.is_empty())
        };
        let own = self.places.dir(place) != HOME;
        let path = kept.cloned().or_else(|| newest().filter(|_| !own))?;
        Some(remote::join(&host, &path))
    }

    fn choosable(&self) -> Vec<String> {
        let spots = &self.places.spots;
        let taken = |machine: &&String| {
            let spots = spots.keys();
            let mut hosts = spots.filter_map(|s| self.places.host(s));
            hosts.any(|host| host == **machine)
        };
        let known = self.list.keys().filter(|m| !taken(m));
        spots.keys().chain(known).cloned().collect()
    }
}

impl Gray {
    pub fn runs_choices(&self) -> Vec<Choice> {
        let icon = GIcon::SquareTerminal;
        let mut out = vec![choice(
            icon,
            HERE.into(),
            String::new(),
            Act::RunOn(String::new()),
        )];
        out.extend(self.machines.choosable().into_iter().map(|name| {
            let places = &self.machines.places;
            let detail = match places.starts(&name) {
                true if places.on(&name) => "On, may be costing money",
                true => "Starts when chosen",
                false => "",
            };
            choice(icon, name.clone(), detail.into(), Act::RunOn(name))
        }));
        out.push(choice(
            GIcon::Plus,
            "Add a machine".into(),
            String::new(),
            Act::Pick(Kinds::Machines),
        ));
        out
    }

    pub fn runs_here(&self, place: &str) -> bool {
        self.machines.places.of(&self.conv().cwd) == place
    }

    pub fn runs_on(&self, side: usize, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let places = &self.machines.places;
        if !places.configured
            && places.spots.is_empty()
            && places.trouble.is_none()
            && !self.roams()
        {
            return None;
        }
        let place = Some(places.of(&self.conv_at(side).cwd)).filter(|p| !p.is_empty());
        Some(
            h_flex()
                .id("runs-on")
                .flex_none()
                .h(ink.row(30.))
                .px(px(10.))
                .gap(px(7.))
                .bg(ink.page.opacity(0.6))
                .rounded(ink.round)
                .cursor_pointer()
                .hover(|s| s.bg(ink.hover))
                .child(Icon::new(GIcon::SquareTerminal).size(px(15.)))
                .child(div().text_color(ink.mute).child("Runs on"))
                .child(place.unwrap_or_else(|| HERE.into()))
                .child(Icon::new(GIcon::ChevronDown).size(px(12.)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    this.machines.places.read();
                    this.open_picker(Kinds::Runs, window, cx);
                    this.near = true;
                }))
                .into_any_element(),
        )
    }

    pub fn folder_label(&self, cwd: &Path) -> String {
        match remote::split(cwd) {
            Some((_, path)) => path
                .file_name()
                .map_or("/".into(), |n| n.to_string_lossy().into_owned()),
            None => folder_name(cwd),
        }
    }

    pub fn way_back(&self, side: usize, cx: &mut Context<Self>) -> Option<Div> {
        let conv = self.conv_at(side);
        if !conv.blank() || !remote::far(&conv.cwd) {
            return None;
        }
        let ink = ink(cx);
        let place = self.machines.places.of(&conv.cwd);
        let start = self.machines.places.starts(&place);
        let go = |id: &'static str, said: String, place: String, cx: &mut Context<Self>| {
            Button::new((id, side))
                .outline()
                .small()
                .rounded(ink.round)
                .label(said)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.at = side;
                    this.act(Act::RunOn(place.clone()), window, cx)
                }))
        };
        let mut row = h_flex().pt(ink.gap(6.)).gap(px(6.)).child(go(
            "run-here",
            HERE.into(),
            String::new(),
            cx,
        ));
        let (id, said) = match start {
            true => ("run-start", format!("Start {place}")),
            false => ("run-again", "Try again".into()),
        };
        row = row.child(go(id, said, place, cx));
        Some(row)
    }

    pub fn new_folder(&mut self, here: PathBuf) -> PathBuf {
        let machines = &mut self.machines;
        machines.places.read();
        let known = |p: &&str| {
            p.is_empty() || machines.places.spots.contains_key(*p) || machines.list.contains_key(*p)
        };
        let standing = machines.places.standing().filter(known);
        let Some(place) = standing.map(str::to_string) else {
            return here;
        };
        if machines.places.of(&here) == place {
            return here;
        }
        let host = || machines.places.host(&place).unwrap_or(place.clone());
        machines
            .last_folder(&place)
            .unwrap_or_else(|| match place.is_empty() {
                true => home(),
                false => remote::join(&host(), "/"),
            })
    }

    pub fn find_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let machines = &self.machines;
        if let Some(why) = &machines.places.trouble {
            complain(why.clone(), window, cx);
        }
        let place = machines.places.standing().unwrap_or_default().to_string();
        let known = place.is_empty() || machines.last_folder(&place).is_some();
        if !known && !machines.places.starts(&place) && self.runs_here(&place) {
            self.settle_on(place, window, cx);
        }
    }

    pub fn moved_to(&mut self, cwd: &Path) {
        let place = self.machines.places.of(cwd);
        self.machines.places.keep(cwd);
        self.machines.places.chosen = Some(place);
        self.machines.save();
    }

    pub fn run_on(&mut self, place: String, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = worktree::project_of(&self.conv().cwd);
        self.machines.places.read();
        self.machines.places.keep(&cwd);
        if !self.machines.places.starts(&place) {
            return self.settle_on(place, window, cx);
        }
        let said = format!("Starting {place}. This can take a few minutes");
        self.machines.roam = Some(Roam {
            doing: Some(said),
            settles: Some(place.clone()),
            ..Roam::to(place.clone(), String::new())
        });
        self.open_picker(Kinds::Roam, window, cx);
        let old = self.machines.places.host(&place);
        let name = place.clone();
        let task = cx
            .background_executor()
            .spawn(async move { switch_on(&name) });
        cx.spawn_in(window, async move |this, cx| {
            let said = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let waited = this.settling() == Some(place.as_str());
                this.machines.places.read();
                match said {
                    Ok(host) => {
                        if let Some(spot) = this.machines.places.spots.get_mut(&place) {
                            spot.host = Some(host.clone());
                        }
                        if old.as_ref() != Some(&host) {
                            this.machines.places.folders.remove(&place);
                            if let Some(old) = old {
                                this.forget_machine(&old, cx);
                            }
                        }
                        this.machines.save();
                        if waited {
                            return this.settle_on(place, window, cx);
                        }
                        let said = format!(
                            "{place} is on and may be costing money. \
                             To stop it, run gray subagents places down {place}."
                        );
                        let said = Notification::new().message(said).autohide(false);
                        window.push_notification(said, cx);
                    }
                    Err(why) if waited => {
                        if let Some(roam) = &mut this.machines.roam {
                            roam.folders = Some(Err(why));
                        }
                        this.refill(Kinds::Roam, cx);
                        cx.notify();
                    }
                    Err(why) => {
                        let why = why.lines().last().unwrap_or_default().to_string();
                        let said = Notification::new().message(why).autohide(false);
                        window.push_notification(said.with_type(NotificationType::Error), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn settling(&self) -> Option<&str> {
        self.picking
            .picker
            .as_ref()
            .filter(|p| p.kind == Kinds::Roam)?;
        self.machines.roam.as_ref()?.settles.as_deref()
    }

    fn settle_on(&mut self, place: String, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.machines.last_folder(&place);
        let folder = folder.or_else(|| place.is_empty().then(|| self.newest_here()));
        if let Some(folder) = folder {
            return self.settle_in(&place, folder, window, cx);
        }
        let Some(host) = self.machines.places.host(&place) else {
            return;
        };
        let dir = self.machines.places.dir(&place).to_string();
        self.machines.roam = Some(Roam {
            settles: Some(place),
            ..Roam::to(host.clone(), dir.clone())
        });
        if self
            .picking
            .picker
            .as_ref()
            .is_none_or(|p| p.kind != Kinds::Roam)
        {
            self.open_picker(Kinds::Roam, window, cx);
        }
        self.reach(host, dir, window, cx);
    }

    pub fn settle_in(
        &mut self,
        place: &str,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.machines.places.chosen = Some(place.into());
        self.act(Act::Folder(folder), window, cx);
    }

    fn newest_here(&self) -> PathBuf {
        let mut folders = self.sessions.iter().map(|s| worktree::project_of(&s.cwd));
        folders
            .find(|cwd| !remote::far(cwd) && cwd.is_dir())
            .unwrap_or_else(home)
    }
}

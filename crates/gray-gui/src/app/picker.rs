use super::*;

/// The lane of a slash menu that lists every command.
pub const ALL: &str = "all";
const REMEMBERED: usize = 60;
const BRIEF: usize = 4;
const USUAL: [&str; BRIEF] = ["/models", "/compact", "/resume", "/new"];

pub struct Picking {
    pub picker: Option<Picker>,
    pub command_picker: Option<crate::chat::command_ui::CommandPicker>,
    pub command_panel: Option<crate::chat::command_ui::CommandPanel>,
    pub commands: Vec<(String, String)>,
    pub command_args: HashMap<String, Vec<(String, String)>>,
    pub command_stamps: Vec<(PathBuf, Option<std::time::SystemTime>)>,
    pub dismissed: String,
    /// The commands that plugins brought, without the ones that only sign in.
    pub plugged: HashSet<String>,
    /// The commands run last, the newest first.
    pub used: Vec<String>,
}

impl Gray {
    pub fn refresh_open_picker(&mut self, cx: &mut Context<Self>) {
        if let Some((kind, slash_cmd)) = self
            .picking
            .picker
            .as_ref()
            .map(|p| (p.kind, p.slash_cmd.clone()))
        {
            let all = match kind {
                Kinds::Slash => self.slash_choices(slash_cmd.as_deref()),
                _ => self.choices(kind, cx),
            };
            let mut held = None;
            if let Some(picker) = &mut self.picking.picker {
                picker.all = all;
                held = picker.shown.get(picker.at).map(|c| c.title.clone());
            }
            self.filter(cx);
            if let Some(picker) = &mut self.picking.picker
                && let Some(at) = picker
                    .shown
                    .iter()
                    .position(|c| Some(&c.title) == held.as_ref())
            {
                picker.at = at;
                picker.scroll.scroll_to_item(picker.row());
            }
            return;
        }
        let (value, cursor) = {
            let composer = self.talks[self.at].composer.read(cx);
            (composer.value().to_string(), composer.cursor())
        };
        if let Some((Some(cmd), arg)) = slash::input(&value, cursor)
            && self.picking.dismissed != value
            && self.has_slash_args(&cmd, &arg)
        {
            self.picking.picker = Some(Picker {
                retry_turn: None,
                kind: Kinds::Slash,
                slash_cmd: Some(cmd.clone()),
                all: self.slash_choices(Some(&cmd)),
                shown: Vec::new(),
                at: 0,
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
            self.narrow(&arg, cx);
        }
    }

    pub fn refill(&mut self, kind: Kinds, cx: &mut Context<Self>) {
        if self.picking.picker.as_ref().is_none_or(|p| p.kind != kind) {
            return;
        }
        let all = self.choices(kind, cx);
        let at = self.picking.picker.as_ref().map_or(0, |p| p.at);
        let mut kept = None;
        if let Some(picker) = &mut self.picking.picker {
            picker.all = all;
            if kind == Kinds::Subagents {
                let held = picker.shown.get(picker.at);
                let held = held.map(|c| (c.title.clone(), c.group));
                kept = Some((held, picker.scroll.offset()));
            }
        }
        self.filter(cx);
        if let Some(picker) = self
            .picking
            .picker
            .as_mut()
            .filter(|_| matches!(kind, Kinds::Subagents | Kinds::Accounts))
        {
            picker.at = at.min(picker.shown.len().saturating_sub(1));
            if let Some((held, offset)) = kept {
                let same = |c: &Choice| {
                    held.as_ref()
                        .is_some_and(|(title, group)| *title == c.title && *group == c.group)
                };
                if let Some(found) = picker.shown.iter().position(same) {
                    picker.at = found;
                }
                picker.scroll.set_offset(offset);
            }
        }
    }

    pub fn filter(&mut self, cx: &mut Context<Self>) {
        let query = match self.picking.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Slash) => {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                slash::input(&value, composer.cursor())
                    .map(|(_, query)| query)
                    .unwrap_or_default()
            }
            Some(Kinds::Files) => {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                let before = value.get(..composer.cursor()).unwrap_or_default();
                before.rsplit('@').next().unwrap_or_default().to_string()
            }
            Some(_) => self.search.read(cx).value().to_string(),
            None => return,
        };
        self.narrow(&query, cx);
        self.seek(&query, cx);
    }

    pub fn narrow(&mut self, query: &str, cx: &mut Context<Self>) {
        let recents = self.recents();
        let near = self.on_this_computer();
        let mixed = self.mixed();
        let keys: HashMap<String, String> = self
            .providers()
            .chain(self.lent())
            .map(|p| text_of(p, "id"))
            .map(|id| (id.clone(), self.lane_key(&id)))
            .collect();
        let origin = self.origin(self.conv());
        let part_lanes = match self.picking.picker.as_ref().map(|p| p.kind) {
            Some(Kinds::Part(at)) => self.part_lanes(at),
            _ => Vec::new(),
        };
        let part_provider: Vec<(usize, String)> = match self.picking.picker.as_ref() {
            Some(picker) if matches!(picker.kind, Kinds::Part(_)) && part_lanes.len() > 1 => picker
                .all
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let lane = match &c.act {
                        Act::Part(Some(provider), _, _) => provider.clone(),
                        Act::Part(None, _, id) => self
                            .provider_for_part(id)
                            .map(|p| text_of(p, "id"))
                            .unwrap_or_else(|| origin.clone()),
                        _ => String::new(),
                    };
                    let lane = keys.get(&lane).cloned().unwrap_or(lane);
                    (i, lane)
                })
                .collect(),
            _ => Vec::new(),
        };
        let brief = match self.picking.picker.as_ref() {
            Some(p) if p.brief() && query.trim().is_empty() => Some(self.brief(&p.all)),
            _ => None,
        };
        if let Some(picker) = &mut self.picking.picker {
            picker.at = 0;
            picker.scroll.set_offset(point(px(0.), px(0.)));
            let blend = |provider: &String, id: &String| {
                mixed.iter().any(|(p, m, _)| p == provider && m == id)
            };
            if query.trim().is_empty() && picker.kind == Kinds::Models {
                let lane = |c: &Choice| match &c.act {
                    Act::Model(provider, id) if blend(provider, id) => {
                        format!("{MIXED}{}", c.title)
                    }
                    Act::Model(provider, _) => keys.get(provider).unwrap_or(provider).clone(),
                    Act::RefreshModels(provider) => provider.clone(),
                    Act::Connect(_) => OFFERS.to_string(),
                    _ => String::new(),
                };
                let recent = picker.lane == RECENT && !recents.is_empty();
                if !recent && !picker.all.iter().any(|c| lane(c) == picker.lane) {
                    let used = picker.all.iter().find(|c| c.icon == GIcon::Check);
                    picker.lane = used.or(picker.all.first()).map(lane).unwrap_or_default();
                }
                picker.shown = if recent {
                    let named = |(provider, id): &(String, String)| {
                        let same = |c: &&Choice| matches!(&c.act, Act::Model(p, m) if p == provider && m == id);
                        picker.all.iter().find(same).map(|c| {
                            if blend(provider, id) {
                                Choice {
                                    title: format!("{} · Led by {}", c.title, c.detail),
                                    detail: String::new(),
                                    ..c.clone()
                                }
                            } else {
                                c.clone()
                            }
                        })
                    };
                    recents.iter().filter_map(named).collect()
                } else {
                    let mine = picker.all.iter().filter(|c| lane(c) == picker.lane);
                    let bare = |c: &Choice| Choice {
                        title: match &c.act {
                            Act::Model(provider, id) if blend(provider, id) => {
                                format!("Led by {}", c.detail)
                            }
                            _ => c.title.clone(),
                        },
                        ..c.clone()
                    };
                    mine.map(bare).collect()
                };
                let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                picker.at = used.unwrap_or_default();
                picker.scroll.scroll_to_item(picker.row());
            } else if query.trim().is_empty()
                && matches!(picker.kind, Kinds::Part(_))
                && part_lanes.len() > 1
            {
                let lane_of = |idx: usize| -> &str {
                    part_provider
                        .get(idx)
                        .map(|(_, l)| l.as_str())
                        .unwrap_or("")
                };
                if !part_lanes.iter().any(|(id, _)| id == &picker.lane) {
                    let used = picker
                        .all
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.icon == GIcon::Check)
                        .map(|(i, _)| lane_of(i).to_string());
                    picker.lane = used
                        .filter(|l| !l.is_empty())
                        .unwrap_or_else(|| part_lanes[0].0.clone());
                }
                picker.shown = picker
                    .all
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| lane_of(*i) == picker.lane)
                    .map(|(_, c)| c.clone())
                    .collect();
                let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                picker.at = used.unwrap_or_default();
                picker.scroll.scroll_to_item(picker.row());
            } else if let Some(brief) = brief {
                picker.shown = brief;
            } else if query.trim().is_empty() {
                picker.shown = picker.opening();
                if matches!(picker.kind, Kinds::Part(_)) {
                    let used = picker.shown.iter().position(|c| c.icon == GIcon::Check);
                    picker.at = used.unwrap_or_default();
                    picker.scroll.scroll_to_item(picker.row());
                }
            } else {
                let prefix = picker.slash_cmd.as_deref().map(|cmd| format!("/{cmd} "));
                let multi_arg = prefix.is_some() && query.contains(char::is_whitespace);
                let query_lower = multi_arg.then(|| query.to_lowercase());
                let mut found: Vec<(usize, &Choice)> = picker
                    .all
                    .iter()
                    .filter_map(|c| {
                        let title = prefix
                            .as_deref()
                            .and_then(|p| c.title.strip_prefix(p))
                            .unwrap_or(&c.title);
                        if let Some(q) = &query_lower {
                            return title
                                .to_lowercase()
                                .starts_with(q)
                                .then_some((title.len(), c));
                        }
                        score(query, title)
                            .or_else(|| {
                                score(query, &format!("{title} {}", c.detail))
                                    .filter(|s| *s < LOOSE)
                                    .map(|s| s + 200_000)
                            })
                            .map(|s| (s, c))
                    })
                    .collect();
                if matches!(
                    picker.kind,
                    Kinds::Everything | Kinds::History | Kinds::Stash
                ) && found.iter().any(|(s, _)| *s < LOOSE)
                {
                    found.retain(|(s, _)| *s < LOOSE);
                }
                let mut groups: Vec<&str> = Vec::new();
                for choice in &picker.all {
                    if !groups.contains(&choice.group) {
                        groups.push(choice.group);
                    }
                }
                found.sort_by_key(|(s, c)| {
                    (
                        matches!(c.act, Act::Connect(_)),
                        groups.iter().position(|g| *g == c.group),
                        *s,
                    )
                });
                picker.shown = found
                    .into_iter()
                    .take(200)
                    .map(|(_, c)| match &c.act {
                        Act::Model(provider, id)
                            if picker.kind == Kinds::Models && blend(provider, id) =>
                        {
                            Choice {
                                title: format!("{} · Led by {}", c.title, c.detail),
                                detail: String::new(),
                                ..c.clone()
                            }
                        }
                        _ => c.clone(),
                    })
                    .collect();
                let kind = picker.kind;
                if (matches!(kind, Kinds::Extra | Kinds::Move) || kind == Kinds::Folders && near)
                    && let Some(path) = typed_folder(query)
                {
                    let detail = path.display().to_string();
                    let same = |c: &Choice| match &c.act {
                        Act::Folder(p) | Act::AddFolder(p) => *p == path,
                        Act::Move(to) => *to == detail,
                        _ => false,
                    };
                    picker.shown.retain(|c| !same(c));
                    picker.shown.insert(
                        0,
                        Choice {
                            icon: GIcon::Folder,
                            title: folder_name(&path),
                            group: "",
                            act: match kind {
                                Kinds::Extra => Act::AddFolder(path),
                                Kinds::Move => Act::Move(detail.clone()),
                                _ => Act::Folder(path),
                            },
                            detail,
                        },
                    );
                }
                let name = query.split_whitespace().collect::<Vec<_>>().join("-");
                if picker.kind == Kinds::Branches
                    && self.files_view.branches.is_some()
                    && !picker.all.iter().any(|c| c.title == name)
                {
                    picker.shown.push(Choice {
                        icon: GIcon::Plus,
                        title: format!("Create {name}"),
                        detail: String::new(),
                        group: "",
                        act: Act::Branch(name, true),
                    });
                }
            }
        }
        if query.trim().is_empty() {
            self.start_gallery();
        }
        self.typed_machine(query);
        self.typed_join(query);
        self.sync(cx);
    }

    pub fn slash_choices(&self, cmd: Option<&str>) -> Vec<Choice> {
        let choice = |icon, title: &str, detail: &str, act| Choice {
            icon,
            title: title.into(),
            detail: detail.into(),
            group: "",
            act,
        };
        if let Some(name) = cmd {
            return self
                .picking
                .command_args
                .get(name)
                .into_iter()
                .flatten()
                .map(|(arg, about)| {
                    choice(
                        GIcon::SquareTerminal,
                        &format!("/{name} {arg}"),
                        &sentence(about),
                        Act::Command(name.into(), Box::new(Act::Slash(format!("{name} {arg}")))),
                    )
                })
                .collect();
        }
        let mut out: Vec<Choice> = self
            .picking
            .commands
            .iter()
            .map(|(name, about)| {
                choice(
                    GIcon::SquareTerminal,
                    &format!("/{name}"),
                    &sentence(about),
                    Act::Slash(name.clone()),
                )
            })
            .collect();
        let extras = [
            choice(
                GIcon::Bot,
                "/models",
                "Change model",
                Act::Pick(Kinds::Models),
            ),
            choice(GIcon::Plus, "/new", "New chat", Act::New),
            choice(
                GIcon::Folder,
                "/cd",
                "Move this chat to another folder",
                Act::Pick(Kinds::Move),
            ),
            choice(
                GIcon::Inbox,
                "/resume",
                "Open a chat",
                Act::Pick(Kinds::Everything),
            ),
            choice(
                GIcon::Plug,
                "/plugins",
                "Manage plugins",
                Act::Tab(Tab::Plugins),
            ),
            choice(
                GIcon::Settings,
                "/settings",
                "Open settings",
                Act::Tab(Tab::General),
            ),
            choice(
                GIcon::Account,
                "/accounts",
                "Manage accounts",
                Act::Tab(Tab::Accounts),
            ),
            choice(
                GIcon::Effort,
                "/effort",
                "Change effort",
                Act::Run("effort"),
            ),
            choice(GIcon::Search, "/find", "Find in chat", Act::Run("find")),
            choice(
                GIcon::Working,
                "/restart",
                "Restart Gray",
                Act::Run("restart"),
            ),
            choice(GIcon::Close, "/quit", "Quit Gray", Act::Run("quit")),
        ];
        let mut extras: Vec<Choice> = extras.into_iter().collect();
        if plugins::owned(Owner::Spend) {
            extras.push(choice(
                GIcon::Chart,
                "/spend",
                "What your chats used",
                Act::Tab(Tab::Spend),
            ));
        }
        if self.prefs.limits_shown() {
            extras.push(choice(
                GIcon::Chart,
                "/limits",
                "Subscription use",
                Act::Run("limits"),
            ));
        }
        if self.prefs.shows("machines") {
            extras.push(choice(
                GIcon::ExternalLink,
                "/machines",
                "Open another machine",
                Act::Pick(Kinds::Machines),
            ));
        }
        for extra in extras {
            if !out.iter().any(|c| c.title == extra.title) {
                out.push(extra);
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title));
        let counted = |c: Choice| {
            let name = c.title.trim_start_matches('/').to_string();
            Choice {
                act: Act::Command(name, Box::new(c.act)),
                ..c
            }
        };
        out.into_iter().map(counted).collect()
    }

    /// Counts a command, for the slash menu to put the ones run most first.
    pub fn ran(&mut self, name: String, cx: &mut Context<Self>) {
        self.picking.used.insert(0, name);
        self.picking.used.truncate(REMEMBERED);
        self.save_window(cx);
    }

    /// What the slash menu opens with: a few commands from plugins and a few of
    /// Gray's own, the ones run most first, and a way to all of them.
    fn brief(&self, all: &[Choice]) -> Vec<Choice> {
        let (plugged, own): (Vec<&Choice>, Vec<&Choice>) = all
            .iter()
            .filter(|c| !self.sign_in.sign_ins.contains(&c.title[1..].to_string()))
            .partition(|c| self.picking.plugged.contains(&c.title[1..]));
        let few = |mut of: Vec<&Choice>, group: &'static str| {
            of.sort_by_key(|c| {
                let times = self.picking.used.iter().filter(|u| **u == c.title[1..]);
                let usual = USUAL.iter().position(|u| *u == c.title);
                (std::cmp::Reverse(times.count()), usual.unwrap_or(BRIEF))
            });
            let of = of.into_iter().take(BRIEF).cloned();
            of.map(move |c| Choice { group, ..c })
                .collect::<Vec<Choice>>()
        };
        let mut out = few(plugged, "From plugins");
        out.extend(few(own, "Gray"));
        if out.len() + 1 >= all.len() {
            return all.to_vec();
        }
        out.push(Choice {
            icon: GIcon::ChevronRight,
            title: "All commands".into(),
            detail: String::new(),
            group: "Gray",
            act: Act::AllCommands,
        });
        out
    }

    pub fn choices(&self, kind: Kinds, cx: &App) -> Vec<Choice> {
        let choice = |icon, title: &str, detail: &str, act| Choice {
            icon,
            title: title.into(),
            detail: detail.into(),
            group: "",
            act,
        };
        let twice =
            |name: &str| kind == Kinds::Everything && prefs::COMMANDS.iter().any(|c| c.id == name);
        let commands = self
            .picking
            .commands
            .iter()
            .filter(|(name, _)| !twice(name));
        let commands = commands.map(|(name, about)| {
            choice(
                GIcon::SquareTerminal,
                &format!("/{name}"),
                &sentence(about),
                Act::Slash(name.clone()),
            )
        });
        match kind {
            Kinds::Slash => self.slash_choices(None),
            Kinds::Files => match &self.files_view.files {
                Some((cwd, files)) if *cwd == self.conv().cwd => files
                    .iter()
                    .map(|f| choice(GIcon::File, f, "", Act::Mention(f.clone())))
                    .collect(),
                _ => Vec::new(),
            },
            Kinds::Subagents => self.subagent_choices(),
            Kinds::Machines => self.machine_choices(),
            Kinds::Runs => self.runs_choices(),
            Kinds::Roam => self.roam_choices(),
            Kinds::Password => Vec::new(),
            Kinds::Connect => self.join_choices(),
            Kinds::Folders => {
                let mut out = self.folder_choices();
                out.retain(|c| !matches!(&c.act, Act::Folder(p) if worktree::of(p).is_some()));
                out
            }
            Kinds::Move => {
                let now = &self.conv().cwd;
                self.folder_choices()
                    .into_iter()
                    .filter_map(|c| {
                        let act = match c.act {
                            Act::Folder(p) if !remote::far(&p) && p != *now => {
                                Act::Move(p.display().to_string())
                            }
                            Act::Browse | Act::Machine(_) => Act::BrowseMove,
                            _ => return None,
                        };
                        Some(Choice { act, ..c })
                    })
                    .collect()
            }
            Kinds::Extra => {
                let project = worktree::project_of(&self.conv_at(0).cwd);
                let added = crate::code::projects::extras(&project);
                let fresh =
                    |p: &PathBuf| *p != project && !added.contains(p) && worktree::of(p).is_none();
                self.folder_choices()
                    .into_iter()
                    .filter_map(|c| {
                        let act = match c.act {
                            Act::Folder(p) if !remote::far(&p) && fresh(&p) => Act::AddFolder(p),
                            Act::Browse | Act::Machine(_) => Act::BrowseExtra,
                            _ => return None,
                        };
                        Some(Choice { act, ..c })
                    })
                    .collect()
            }
            Kinds::Branches => {
                let now = self.branch.as_deref();
                let cwd = &self.conv_at(0).cwd;
                let found = self
                    .files_view
                    .branches
                    .iter()
                    .filter(|(dir, _)| dir == cwd);
                let mut out: Vec<Choice> = found
                    .flat_map(|(_, branches)| branches.iter().cloned())
                    .map(|(name, place)| match place {
                        _ if now == Some(&name) => {
                            choice(GIcon::Check, &name, "", Act::Branch(name.clone(), false))
                        }
                        Some(place) => {
                            let detail = place.display().to_string();
                            choice(GIcon::Folder, &name, &detail, Act::Folder(place))
                        }
                        None => choice(GIcon::Branch, &name, "", Act::Branch(name.clone(), false)),
                    })
                    .collect();
                out.sort_by_key(|c| c.icon != GIcon::Check);
                let conv = self.conv_at(0);
                if conv.blank() && worktree::of(&conv.cwd).is_none() {
                    let icon = if conv.isolate {
                        GIcon::Check
                    } else {
                        GIcon::Plus
                    };
                    let about = "Without your edits";
                    out.push(choice(icon, "New worktree", about, Act::Isolate));
                }
                out
            }
            Kinds::Models => {
                let model = self.conv().model.as_str();
                let from = self.origin(self.conv());
                self.providers()
                    .chain(self.lent())
                    .flat_map(|p| {
                        let provider = text_of(p, "id");
                        let name = lane_name(p);
                        let tail = format!(" ({name})");
                        let from = &from;
                        let mates = self.lane_mates(&provider);
                        let full = text_of(p, "name");
                        let way = full
                            .split_once(" (")
                            .map(|(_, way)| way.trim_end_matches(')').to_string());
                        p["models"].as_array().into_iter().flatten().map(move |m| {
                            let id = text_of(m, "id");
                            let twice = mates.iter().any(|q| {
                                q["id"] != provider.as_str()
                                    && q["models"]
                                        .as_array()
                                        .is_some_and(|ms| ms.iter().any(|n| n["id"] == m["id"]))
                            });
                            let title = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id);
                            let title = title.strip_suffix(&tail).unwrap_or(title);
                            let title = Self::fusion_label(&id, &provider).unwrap_or(title);
                            let icon = match id == model && provider == *from {
                                true => GIcon::Check,
                                false => GIcon::Bot,
                            };
                            let title = match way.as_ref().filter(|_| twice) {
                                Some(way) => format!("{title} \u{b7} {way}"),
                                None => title.to_string(),
                            };
                            choice(
                                icon,
                                &title,
                                &name,
                                Act::Model(provider.clone(), id.clone()),
                            )
                        })
                    })
                    .chain(self.providers().filter_map(|p| {
                        let id = text_of(p, "id");
                        if !p["models"].as_array().is_some_and(Vec::is_empty)
                            || self.lent().any(|q| q["id"] == p["id"])
                        {
                            return None;
                        }
                        Some(choice(
                            GIcon::Refresh,
                            "Retry loading models",
                            &lane_name(p),
                            Act::RefreshModels(id),
                        ))
                    }))
                    .chain(self.offer_choices())
                    .collect()
            }
            Kinds::Part(at) => {
                let conv = self.conv();
                let Some(slot) = self.slots(conv).get(at) else {
                    return Vec::new();
                };
                let key = text_of(slot, "key");
                if at == 0 && self.is_shared_composite(conv) {
                    let origin = self.origin(conv);
                    let model = conv.model.as_str();
                    let cur = slot["value"].as_str().unwrap_or_default();
                    let mut out = Vec::new();
                    for p in self.providers() {
                        let provider = text_of(p, "id");
                        let models = p["models"].as_array();
                        let offers = models.is_some_and(|ms| ms.iter().any(|m| m["id"] == model));
                        if !offers {
                            continue;
                        }
                        let name = lane_name(p);
                        let tail = format!(" ({name})");
                        if provider == origin {
                            for option in slot["options"].as_array().into_iter().flatten() {
                                let id = text_of(option, "id");
                                let title = option["name"]
                                    .as_str()
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or(&id);
                                let title = title.strip_suffix(&tail).unwrap_or(title);
                                let icon = match cur == id.as_str() {
                                    true => GIcon::Check,
                                    false => GIcon::Bot,
                                };
                                out.push(choice(
                                    icon,
                                    title,
                                    &name,
                                    Act::Part(None, key.clone(), id.clone()),
                                ));
                            }
                        } else {
                            for m in models.into_iter().flatten() {
                                if m["group"] == "composite" {
                                    continue;
                                }
                                let id = text_of(m, "id");
                                let title =
                                    m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id);
                                let title = title.strip_suffix(&tail).unwrap_or(title);
                                out.push(choice(
                                    GIcon::Bot,
                                    title,
                                    &name,
                                    Act::Part(Some(provider.clone()), key.clone(), id.clone()),
                                ));
                            }
                        }
                    }
                    return out;
                }
                let options = slot["options"].as_array().into_iter().flatten();
                options
                    .map(|option| {
                        let id = text_of(option, "id");
                        let title = option["name"].as_str().filter(|n| !n.is_empty());
                        let icon = match slot["value"] == id.as_str() {
                            true => GIcon::Check,
                            false => GIcon::Bot,
                        };
                        let from = self.part_origin(&id);
                        let act = Act::Part(None, key.clone(), id.clone());
                        choice(icon, title.unwrap_or(&id), &from, act)
                    })
                    .collect()
            }
            Kinds::Efforts => self
                .efforts()
                .iter()
                .map(|e| choice(GIcon::Effort, &effort_name(e), "", Act::Effort(e.clone())))
                .collect(),
            Kinds::TextFonts | Kinds::CodeFonts => {
                let code = kind == Kinds::CodeFonts;
                let (key, own) = match code {
                    true => ("code_font", prefs::CODE_FONT),
                    false => ("text_font", prefs::TEXT_FONT),
                };
                let mono = |name: &str| {
                    let name = name.to_lowercase();
                    ["mono", "code", "courier", "consol"]
                        .iter()
                        .any(|w| name.contains(w))
                };
                let mut names = cx.text_system().all_font_names();
                names.retain(|n| {
                    !n.starts_with('.')
                        && n != own
                        && !["D050000L", "Standard Symbols PS"].contains(&n.as_str())
                });
                names.sort_by_key(|n| (code && !mono(n), n != prefs::SERIF_FONT, n.to_lowercase()));
                names.dedup();
                std::iter::once((own.to_string(), None))
                    .chain(names.into_iter().map(|n| (n.clone(), Some(json!(n)))))
                    .map(|(name, value)| {
                        choice(GIcon::FileText, &name, "", Act::Set(vec![key], value))
                    })
                    .collect()
            }
            Kinds::Accounts => self.account_choices(),
            Kinds::Fallbacks => self.fallback_choices(cx),
            Kinds::Undo => self.undo_choices(),
            Kinds::History => self.recall_choices(),
            Kinds::Stash => self.stash_choices(),
            Kinds::Themes => self.theme_choices(cx),
            Kinds::Bindable => self
                .picking
                .commands
                .iter()
                .map(|(name, about)| {
                    let id = format!("/{name}");
                    choice(GIcon::SquareTerminal, &id, about, Act::Record(id.clone()))
                })
                .collect(),
            Kinds::Placeable => {
                let items = self.prefs.items();
                self.picking
                    .commands
                    .iter()
                    .map(|(name, about)| (format!("/{name}"), about))
                    .filter(|(id, _)| !items.contains(id))
                    .map(|(id, about)| {
                        let mut items = items.clone();
                        items.push(id.clone());
                        let act = Act::Set(vec!["sidebar", "items"], Some(json!(items)));
                        choice(GIcon::SquareTerminal, &id, about, act)
                    })
                    .collect()
            }
            Kinds::Looks => {
                let worn = self.prefs.look().map(str::to_string);
                let icon = |name: Option<&String>| match name == worn.as_ref() {
                    true => GIcon::Check,
                    false => GIcon::Theme,
                };
                let own = [choice(icon(None), "No look", "", Act::Look(None))];
                let saved = prefs::looks();
                own.into_iter()
                    .chain(
                        saved
                            .into_iter()
                            .map(|n| choice(icon(Some(&n)), &n, "", Act::Look(Some(n.clone())))),
                    )
                    .collect()
            }
            Kinds::Split => {
                let mut out = vec![choice(GIcon::Plus, "New chat", "", Act::BesideNew)];
                let grouped = |group, mut c: Choice| {
                    c.group = group;
                    c
                };
                out.extend(
                    views::at(Place::Pane)
                        .filter(|v| v.id != "widget" || self.widget.is_some())
                        .filter(|v| v.id != "browser" || plugins::owned(Owner::Browser))
                        .map(|v| {
                            let plugin = plugins::widget_name().filter(|_| v.id == "widget");
                            let detail = plugin.unwrap_or_default();
                            grouped("Panels", choice(v.icon, v.title, &detail, v.open()))
                        }),
                );
                let beside = self
                    .sessions
                    .iter()
                    .filter(|s| self.session_side(&s.id).is_none());
                out.extend(beside.map(|s| {
                    let act = Act::Beside(s.id.clone());
                    let project = folder_name(&s.cwd);
                    grouped("Chats", choice(GIcon::FileText, &s.title, &project, act))
                }));
                out
            }
            Kinds::Everything => {
                let shortcuts = self.prefs.shortcuts();
                let grouped = |group, mut c: Choice| {
                    c.group = group;
                    c
                };
                let chats = self.sessions.iter().map(|s| {
                    choice(
                        GIcon::Message,
                        &s.title,
                        &folder_name(&s.cwd),
                        Act::Open(s.id.clone()),
                    )
                });
                let mut out: Vec<Choice> = chats.map(|c| grouped("Chats", c)).collect();
                out.extend(pages::all().into_iter().map(|p| {
                    let page = choice(p.icon, &p.title, &p.about, Act::Page(p.id));
                    grouped("Pages", page)
                }));
                out.extend(self.parts("pane").into_iter().map(|p| {
                    let page = choice(p.icon, &p.title, &p.about, Act::PagePane(p.id));
                    grouped("Pages", page)
                }));
                let own = COMMANDS
                    .iter()
                    .filter_map(|c| Some((c, shortcuts.iter().find(|s| s.id == c.id)?)))
                    .filter(|(c, _)| match c.id {
                        "search" | "next" | "previous" => false,
                        "effort" => self.tunes(self.conv()),
                        "stop" => {
                            self.conv().running
                                || self.stoppable_elsewhere(self.at)
                                || self.subagent(self.conv()).is_some_and(|s| s.running)
                        }
                        "background" => !self.home && self.conv().waits(),
                        "subagents" => !self.subagent_choices().is_empty(),
                        "usage" => self.conv().usage.known() && !self.home,
                        "limits" => self.metered(self.at),
                        "steps" => self.last_steps().is_some(),
                        _ => true,
                    })
                    .map(|(c, s)| {
                        let keys = s.keys.as_deref().map(prefs::label).unwrap_or_default();
                        choice(c.icon, c.title, &keys, Act::Run(c.id))
                    });
                let plugins = choice(GIcon::Plug, "Plugins", "", Act::Tab(Tab::Plugins));
                let chatting = !self.home && self.settings.is_none();
                let turns = &self.conv().turns;
                let said = chatting && !turns.is_empty();
                let idle = said && !self.conv().running;
                let run = |shown: bool, icon, title, id| {
                    shown.then(|| choice(icon, title, "", Act::Run(id)))
                };
                let others = (self.tabs.len() > 1).then(|| {
                    let act = Act::CloseOtherTabs(self.front());
                    choice(GIcon::Close, "Close other tabs", "", act)
                });
                let open = self.settings.is_none() && (!self.home || self.boxed);
                let added = self.actions_at("command").into_iter().filter(|_| open);
                let added = added.map(|a| {
                    let keys = a.keys.as_deref().map(prefs::label).unwrap_or_default();
                    let title = a.title.unwrap_or_default();
                    choice(GIcon::Plug, &title, &keys, Act::Job(a.id, self.at, None))
                });
                let more = [
                    run(idle, GIcon::Undo, "Retry last message", "retry"),
                    run(idle, GIcon::Rows, "Compact chat", "compact"),
                    run(
                        !self.home,
                        GIcon::FileText,
                        "Open project rules",
                        "project-rules",
                    ),
                    run(said, GIcon::ArrowDown, "Find next", "find-next"),
                    run(said, GIcon::ArrowUp, "Find previous", "find-previous"),
                    run(said, GIcon::ChevronRight, "Next turn", "next-turn"),
                    run(said, GIcon::ChevronLeft, "Previous turn", "previous-turn"),
                    others,
                ];
                out.extend(
                    own.chain(more.into_iter().flatten())
                        .chain([plugins])
                        .chain(added)
                        .chain(commands)
                        .map(|c| grouped("Commands", c)),
                );
                out
            }
        }
    }

    pub fn same_pick(&self, conv: &Conv, act: &Act) -> bool {
        let provider_same =
            |picked: &str| picked.is_empty() || conv.provider.is_empty() || conv.provider == picked;
        match act {
            Act::Model(provider, model) => conv.model == *model && provider_same(provider),
            Act::Part(provider, key, option) => {
                let current = self
                    .slots(conv)
                    .iter()
                    .find(|slot| slot["key"].as_str() == Some(key.as_str()))
                    .and_then(|slot| slot["value"].as_str());
                current == Some(option.as_str())
                    && provider
                        .as_ref()
                        .is_none_or(|provider| provider_same(provider))
            }
            _ => false,
        }
    }

    pub fn pick_label(&self, conv: &Conv, act: &Act) -> String {
        match act {
            Act::Model(provider, model) => self.model_called(model, provider),
            Act::Part(_, key, option) => {
                let Some(slot) = self
                    .slots(conv)
                    .iter()
                    .find(|slot| slot["key"].as_str() == Some(key.as_str()))
                else {
                    return option.clone();
                };
                let mut picked = slot.clone();
                picked["value"] = json!(option);
                Self::slot_name(&picked).1
            }
            _ => String::new(),
        }
    }

    pub fn choose_model_part(
        &mut self,
        key: usize,
        act: Act,
        retry_turn: Option<(usize, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.known(key) else { return };
        if self.same_pick(conv, &act) {
            if retry_turn.is_some() {
                return self.apply_model_part(key, act, retry_turn, window, cx);
            }
            if conv.pending_pick.is_some() {
                return self.cancel_pick(key, &act, window, cx);
            }
            return;
        }
        let original = Lane::of(conv);
        let chat = conv.slot();
        let amount = conv.usage.used();
        let nonempty = conv.turns.iter().any(|turn| !turn.items.is_empty());
        let running = conv.running;
        let warn = nonempty
            && amount > 0.
            && self.prefs.flag(&["warn_cold"], true)
            && self.subagent(conv).is_none()
            && !self.held_elsewhere(key);
        if !warn {
            return self.apply_model_part(key, act, retry_turn, window, cx);
        }
        let me = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (me, act, original, chat) =
                (me.clone(), act.clone(), original.clone(), chat.clone());
            let mut about = format!(
                "Switching may resend up to {} tokens from this chat.",
                tokens(amount)
            );
            if running {
                about.push_str(" The switch takes effect at the next step.");
            }
            alert
                .confirm()
                .title("Switch model?")
                .description(about)
                .ok_text("Switch model")
                .on_ok(move |_, window, cx| {
                    let act = act.clone();
                    let _ = me.update(cx, |this, cx| {
                        let stale = this
                            .known(key)
                            .is_none_or(|conv| conv.slot() != chat || Lane::of(conv) != original);
                        if stale {
                            return;
                        }
                        this.apply_model_part(key, act, retry_turn, window, cx);
                    });
                    true
                })
        });
    }

    pub fn apply_model_part(
        &mut self,
        key: usize,
        act: Act,
        retry_turn: Option<(usize, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conv) = self.known(key) else { return };
        let label = self.pick_label(conv, &act);
        let (kind, row) = match act {
            Act::Model(provider, model) => {
                let (old, retry) = {
                    let conv = self.known(key).expect("checked above");
                    let old = (conv.provider.clone(), conv.model.clone());
                    let retry = retry_turn.is_some_and(|(target, started)| {
                        target == key
                            && conv
                                .turns
                                .last()
                                .is_some_and(|t| t.started == started && t.broke())
                    });
                    (old, retry)
                };
                for used in [old, (provider.clone(), model.clone())] {
                    self.recent.retain(|m| *m != used);
                    if !used.0.is_empty() && !used.1.is_empty() {
                        self.recent.insert(0, used);
                    }
                }
                self.recent.truncate(6);
                self.save_window(cx);
                let row = json!({"type": "set_model", "provider": provider, "model": model});
                (if retry { "retry-model" } else { "pick-model" }, row)
            }
            Act::Part(provider, slot, option) => {
                let row = match provider {
                    Some(provider) => {
                        let (model, mut parts) = {
                            let conv = self.known(key).expect("checked above");
                            let mut parts = serde_json::Map::new();
                            for s in self.slots(conv) {
                                let k = text_of(s, "key");
                                if let Some(v) = s["value"].as_str() {
                                    parts.insert(k, json!(v));
                                }
                            }
                            (conv.model.clone(), parts)
                        };
                        parts.insert(slot, json!(option));
                        json!({
                            "type": "set_model",
                            "provider": provider,
                            "model": model,
                            "parts": parts,
                        })
                    }
                    None => json!({"type": "set_model", "parts": {slot: option}}),
                };
                ("pick-model", row)
            }
            _ => return,
        };
        if !self.ensure_engine(key, window, cx) {
            if let Some(conv) = self.by_key(key) {
                conv.pending_pick = None;
                conv.pending_pick_id = None;
            }
            return;
        }
        let id = match self.by_key(key) {
            Some(conv) if conv.ready => conv.post(kind, row),
            Some(conv) => {
                conv.outbox.push((kind, row));
                None
            }
            None => None,
        };
        if let Some(conv) = self.by_key(key) {
            conv.pending_pick = Some(label);
            conv.pending_pick_id = id;
        }
    }

    fn cancel_pick(&mut self, key: usize, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conv) = self.known(key) else { return };
        let row = match act {
            Act::Model(provider, _) => {
                json!({"type": "set_model", "provider": provider, "model": conv.model})
            }
            Act::Part(provider, ..) => {
                let mut parts = serde_json::Map::new();
                for slot in self.slots(conv) {
                    let k = text_of(slot, "key");
                    if let Some(v) = slot["value"].as_str() {
                        parts.insert(k, json!(v));
                    }
                }
                match provider {
                    Some(provider) => json!({
                        "type": "set_model",
                        "provider": provider,
                        "model": conv.model,
                        "parts": parts,
                    }),
                    None => json!({"type": "set_model", "parts": parts}),
                }
            }
            _ => return,
        };
        if !self.ensure_engine(key, window, cx) {
            return;
        }
        let id = match self.by_key(key) {
            Some(conv) if conv.ready => conv.post("pick-model", row),
            Some(conv) => {
                conv.outbox.push(("pick-model", row));
                None
            }
            None => None,
        };
        if let Some(conv) = self.by_key(key) {
            conv.pending_pick = None;
            conv.pending_pick_id = id;
        }
    }

    pub fn move_pick(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.command_picker_move(by, cx) {
            return true;
        }
        if self.step_gallery(0, by, cx) {
            return true;
        }
        let Some(picker) = self.picking.picker.as_mut().filter(|p| !p.shown.is_empty()) else {
            return false;
        };
        let n = picker.shown.len() as isize;
        picker.at = (picker.at as isize + by).rem_euclid(n) as usize;
        picker.scroll.scroll_to_item(picker.row());
        self.sync(cx);
        true
    }

    pub(crate) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let act = self
            .picking
            .picker
            .as_ref()
            .and_then(|p| p.shown.get(p.at))
            .map(|c| c.act.clone());
        match act {
            Some(act) => {
                self.act(act, window, cx);
                true
            }
            None => false,
        }
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_lens_menu(cx) || self.put_down(window, cx) {
            return;
        }
        if self.command_modal_dismiss(window, cx) {
            return;
        }
        if self.undo_dismiss(window, cx) {
            return;
        }
        if self.settings.is_some()
            && self.picking.picker.is_none()
            && self.plugin_page.confirm.is_some()
        {
            self.act(Act::Confirm(None), window, cx);
            return;
        }
        if self.picking.picker.is_none()
            && self.sidebar_view.renaming.is_none()
            && self.find_close(window, cx)
        {
            return;
        }
        use crate::panes::float::Showing;
        let shown = [Showing::Subagent, Showing::Pictures, Showing::Job];
        if let Some(what) = shown.into_iter().find(|what| self.in_front(*what)) {
            self.close_float(what, cx);
            self.refocus(window, cx);
            cx.notify();
            return;
        }
        if self.job.take().is_some() {
            self.sync(cx);
        } else if self.sidebar_view.renaming.take().is_some()
            || self.detail.take().is_some()
            || self.limits.take().is_some()
        {
            self.refocus(window, cx);
            cx.notify();
        } else if self.files_view.review.open() && self.picking.picker.is_none() {
            self.close_note(window, cx);
        } else if self.search_inside() {
            self.shut(window, cx);
        } else if let Some(picker) = self.picking.picker.take() {
            if picker.kind.inline() {
                let composer = self.talks[self.at].composer.read(cx);
                let value = composer.value();
                self.picking.dismissed = if picker.kind == Kinds::Slash {
                    value.to_string()
                } else {
                    let before = value.get(..composer.cursor()).unwrap_or_default();
                    before
                        .rsplit(char::is_whitespace)
                        .next()
                        .unwrap_or_default()
                        .into()
                };
            }
            self.refocus(window, cx);
            self.sync(cx);
        } else if let Some((studio, _)) = self
            .studio
            .as_ref()
            .filter(|s| s.0.read(cx).holds_focus(window, cx))
        {
            studio
                .clone()
                .update(cx, |studio, cx| studio.escape(window, cx));
        } else if let Some(open) = self
            .swatches
            .iter()
            .map(|s| &s.1)
            .find(|s| s.read(cx).is_open())
        {
            open.update(cx, |state, cx| state.set_open(false, cx));
            self.refocus(window, cx);
        } else if let Some(browser) = &self.pane_view.browser
            && self.pane_view.pane == Some("browser")
            && !self.home
            && self.settings.is_none()
            && browser.update(cx, |browser, cx| browser.escape(window, cx))
        {
        } else if self.settings.is_some() {
            self.act(Act::Shut, window, cx);
        } else if !self.home && self.conv().warned.is_some() && self.cold(self.at).is_some() {
            self.conv_mut().warned = None;
            cx.notify();
        } else if self.conv().running && !self.home {
            self.act(Act::Stop, window, cx);
        } else if self.pane_view.drawer {
            self.pane_view.drawer = false;
            cx.notify();
        } else if self.pane_view.pane.is_some() && !self.home {
            self.act(Act::Unpane, window, cx);
        } else if self.zen {
            self.zen = false;
            cx.notify();
        }
    }

    pub fn open_picker(&mut self, kind: Kinds, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            Kinds::Subagents if !plugins::owned(Owner::Subagents) => return,
            Kinds::Machines | Kinds::Roam if !self.prefs.shows("machines") => return,
            _ => {}
        }
        if self.picking.picker.as_ref().is_some_and(|p| p.kind == kind) {
            return self.dismiss(window, cx);
        }
        if kind == Kinds::Split {
            self.home = false;
            self.settings = None;
        }
        self.pane_view.drawer = false;
        self.near = false;
        if matches!(kind, Kinds::Efforts | Kinds::Part(_)) {
            self.settings = None;
        }
        if matches!(kind, Kinds::Efforts | Kinds::Models | Kinds::Part(_)) {
            self.home = self.home && self.boxed;
        }
        if kind == Kinds::Efforts {
            if !self.tunes(self.conv()) {
                return self.sync(cx);
            }
            let at = self.efforts().iter().position(|e| *e == self.conv().effort);
            self.picking.picker = Some(Picker {
                retry_turn: None,
                kind,
                slash_cmd: None,
                all: Vec::new(),
                shown: Vec::new(),
                at: at.unwrap_or(usize::MAX),
                scroll: ScrollHandle::new(),
                seek: None,
                lane: String::new(),
                level: usize::MAX,
            });
            self.dial_focus.focus(window, cx);
            return self.sync(cx);
        }
        if kind == Kinds::Everything {
            self.load_older(cx);
        }
        if kind == Kinds::Folders && self.picking.picker.is_none() {
            self.settle_place();
        }
        if kind == Kinds::Branches {
            self.load_branches(cx);
        }
        let all = self.choices(kind, cx);
        let level = self.efforts().iter().position(|e| *e == self.conv().effort);
        self.picking.picker = Some(Picker {
            retry_turn: None,
            kind,
            slash_cmd: None,
            shown: Vec::new(),
            all,
            at: 0,
            scroll: ScrollHandle::new(),
            seek: None,
            lane: String::new(),
            level: level.unwrap_or(usize::MAX),
        });
        if let Some(picker) = &mut self.picking.picker {
            picker.shown = picker.opening();
        }
        if kind == Kinds::Models {
            self.load_catalog_live(cx);
        } else if matches!(kind, Kinds::Everything | Kinds::Fallbacks) {
            self.load_catalog(cx);
        }
        if kind == Kinds::Accounts {
            self.load_accounts(cx);
            self.load_catalog(cx);
            self.refill(kind, cx);
        }
        let secret = kind == Kinds::Connect && self.join_secret();
        self.search.update(cx, |s, cx| {
            let hint = match kind {
                Kinds::Connect => self.join_hint(),
                Kinds::Models => "Search models and providers",
                Kinds::Fallbacks | Kinds::Part(_) => "Search models",
                Kinds::Accounts => "Account",
                Kinds::Efforts => "Effort",
                Kinds::Folders => "Folder",
                Kinds::Extra => "Folder to add",
                Kinds::Move => "Move this chat to",
                Kinds::Branches => "Branch",
                Kinds::Machines => "user@host",
                Kinds::Runs => "Runs on",
                Kinds::Roam => "Folder on the machine",
                Kinds::Password => "Password",
                Kinds::TextFonts | Kinds::CodeFonts => "Font",
                Kinds::Themes => "Theme",
                Kinds::Bindable | Kinds::Placeable => "Command",
                Kinds::Looks => "Look",
                Kinds::Split => "Chat or panel",
                Kinds::Subagents => "Search subagents",
                Kinds::Undo => "Undo to",
                Kinds::History => "Earlier messages",
                Kinds::Stash => "Stashed messages",
                Kinds::Everything => "Search chats and commands",
                _ => "Search",
            };
            s.set_placeholder(hint.to_string(), window, cx);
            s.set_value("", window, cx);
            s.set_masked(kind == Kinds::Password || secret, window, cx);
            s.focus(window, cx);
        });
        match kind {
            Kinds::Models | Kinds::Themes | Kinds::Part(_) => self.narrow("", cx),
            _ => self.sync(cx),
        }
    }
}

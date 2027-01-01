use super::*;

#[derive(Clone)]
pub enum Act {
    /// A row of the slash menu: the command, and what it does.
    Command(String, Box<Act>),
    AllCommands,
    New,
    Main,
    Repo(PathBuf),
    AddFolder(PathBuf),
    Move(String),
    BrowseMove,
    DropFolder(PathBuf),
    BrowseExtra,
    Open(String),
    Home,
    Show(usize),
    Pane(&'static str),
    Visit(String),
    Page(String),
    PageDo(String, Vec<String>, bool),
    PageEdit(String, Vec<String>, String, String),
    PageSub(String, Vec<String>),
    PagePick(String, Vec<String>, bool),
    PageRun(String, String),
    PageTerminal(String),
    PageFold(String),
    PageAgain(String),
    Draft(String),
    Subagent(String),
    StopSubagents(Vec<String>),
    Unfold(PathBuf),
    File(PathBuf),
    Play(PathBuf),
    Enlarge(PathBuf),
    Keep(PathBuf),
    Line(PathBuf, usize),
    Reveal(PathBuf),
    Edit(PathBuf),
    Add(PathBuf),
    Beside(String),
    Below(String),
    BesideNew,
    Split(Way),
    Leave(usize),
    Placeable,
    Unpane,
    Go(isize),
    Folder(PathBuf),
    Branch(String, bool),
    Isolate,
    Browse,
    Machine(String),
    RunOn(String),
    Place(Option<String>),
    Roam(String, String),
    Mend(String, Cure),
    Model(String, String),
    Connect(String),
    RefreshModels(String),
    Join(String),
    CopyKey,
    Disconnect(String),
    Link(String),
    Effort(String),
    Fast(bool),
    Part(Option<String>, String, String),
    Pick(Kinds),
    Sidebar,
    Pin(String),
    Tabbed(String),
    CloseTab(usize),
    CloseOtherTabs(usize),
    Jump(usize),
    Rename(String),
    Renamed,
    Archive(String),
    Archived,
    Snooze(String, Option<u64>),
    Snoozed,
    RemoveWorktree(String),
    Settings,
    Shut,
    Plugin(String),
    Tab(Tab),
    Account(Account),
    Fallback(Fallback),
    Set(Vec<&'static str>, Option<Value>),
    Shown(String, bool),
    Job(String, usize, Option<String>),
    PagePane(String),
    PageJump(usize),
    Wear(String, bool),
    Theme(Do),
    Basic(&'static str, bool),
    Look(Option<String>),
    SaveLook,
    Clear,
    Uncolor,
    Record(String),
    Unset(String),
    Options(String),
    Change(&'static str, String),
    Shelf(bool),
    Aisle(&'static str),
    Goods(Goods),
    Details(Option<String>),
    Unfind,
    Confirm(Option<(&'static str, String)>),
    Choose(String, String, Value),
    Run(&'static str),
    Stop,
    StopJob(String),
    Background,
    Slash(String),
    Mention(String),
    Attach,
    Undo(usize, usize),
    Aside(Errand, String),
    Recall(String, Vec<PathBuf>),
    Unstash(String),
    Zen,
}

pub struct PaneView {
    pub pane: Option<&'static str>,
    pub pane_width: f32,
    pub drawer: bool,
    pub drawer_height: f32,
    pub jobs_side: usize,
    pub browser: Option<Entity<Browser>>,
    pub _browser_heard: Option<Subscription>,
    pub inspector: Option<crate::agents::inspector::Inspector>,
}

impl Gray {
    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prefs.allowed(id) {
            return;
        }
        if let Some(name) = id.strip_prefix('/') {
            self.settings = None;
            return self.act(Act::Slash(name.into()), window, cx);
        }
        if let Some(target) = id.strip_prefix("menu:") {
            return self.ask_link(target, window, cx);
        }
        if let Some((line, path)) = id.strip_prefix("show:").and_then(|s| s.split_once(':')) {
            let path = PathBuf::from(path);
            if let Some(there) = named::app_for(&path) {
                return self.act(Act::Reveal(there), window, cx);
            }
            return match line.parse() {
                Ok(line) if line > 0 => self.act(Act::Line(path, line), window, cx),
                _ => self.act(Act::File(path), window, cx),
            };
        }
        if let Some(path) = id.strip_prefix("enlarge:") {
            return self.act(Act::Enlarge(path.into()), window, cx);
        }
        if let Some(url) = id.strip_prefix("visit:") {
            let outside = !self.prefs.links_here() && !browser::local(url);
            if outside || self.pane_view.browser.is_none() && browser::find().is_none() {
                return cx.open_url(url);
            }
            return self.act(Act::Visit(url.into()), window, cx);
        }
        let act = match id {
            "search" => Act::Pick(Kinds::Everything),
            "new" => Act::New,
            "close" if self.grid.many() && !self.home && self.settings.is_none() => {
                Act::Leave(self.at)
            }
            "close" => Act::CloseTab(self.front()),
            "next-tab" | "previous-tab" => {
                let tabs = self.tabs_shown();
                let front = self.front();
                let Some(at) = tabs.iter().position(|k| *k == front) else {
                    return;
                };
                let by = if id == "next-tab" { 1 } else { tabs.len() - 1 };
                Act::Show(tabs[(at + by) % tabs.len()])
            }
            _ if id.starts_with("tab-") => {
                let at = id[4..].parse::<usize>().unwrap_or(1) - 1;
                let tabs = self.tabs_shown();
                let last = tabs.len().saturating_sub(1);
                let Some(key) = tabs.get(if at == 8 { last } else { at }) else {
                    return;
                };
                Act::Show(*key)
            }
            "folder" => Act::Pick(Kinds::Folders),
            "editor" => Act::Edit(self.conv().cwd.clone()),
            "model" => Act::Pick(Kinds::Models),
            "effort" if !self.tunes(self.conv()) => {
                let said = match self.cataloguing {
                    true => "Models are still loading.",
                    false => "This model has no effort or speed setting.",
                };
                return window.push_notification(Notification::new().message(said), cx);
            }
            "effort" => Act::Pick(Kinds::Efforts),
            "accounts" => Act::Pick(Kinds::Accounts),
            "spend" => Act::Tab(Tab::Spend),
            "theme" => Act::Pick(Kinds::Themes),
            "start" => return self.start(window, cx),
            "inbox" => Act::Home,
            "main" => Act::Main,
            "split" => Act::Split(Way::Right),
            "split-down" => Act::Split(Way::Down),
            "changes" => Act::Pane("changes"),
            "live" => Act::Pane("live"),
            "browser" => Act::Pane("browser"),
            "jobs" => Act::Pane("jobs"),
            "add-folder" => Act::Pick(Kinds::Extra),
            "move-chat" if !self.home && self.settings.is_none() => Act::Pick(Kinds::Move),
            "setup" => return self.ask_setup(self.conv().cwd.clone(), window, cx),
            "usage" => {
                self.detail = self.conv().usage.known().then_some(self.at);
                return cx.notify();
            }
            "limits" => {
                self.settings = None;
                self.show_limits(self.at, cx);
                return cx.notify();
            }
            "sidebar" => Act::Sidebar,
            "settings" => Act::Settings,
            "next" => return self.step_session(1, window, cx),
            "previous" => return self.step_session(-1, window, cx),
            "stop" if self.conv().running => Act::Stop,
            "stop" if self.stop_subagent(window, cx) => return,
            "subagents" if self.subagent_choices().is_empty() => {
                let said = Notification::new().message("This chat has no subagents.");
                return window.push_notification(said, cx);
            }
            "subagents" => Act::Pick(Kinds::Subagents),
            "background" if !self.home && self.conv().waits() => Act::Background,
            "stop" if self.stoppable_elsewhere(self.at) => Act::Stop,
            "stop" if self.working_elsewhere(self.at) => {
                self.refuse(self.conv().key, "Stop it", window, cx);
                return;
            }
            "steps" if !self.home && self.settings.is_none() => {
                if let Some(row) = self.last_steps() {
                    self.toggle(self.at, row, cx);
                    let talk = &self.talks[self.at];
                    if let Some(ix) = talk.rows.iter().position(|r| *r == row) {
                        talk.list.scroll_to_reveal_item(ix);
                    }
                }
                return;
            }
            "terminal" if self.settings.is_none() => {
                return self.toggle_terminal(window, cx);
            }
            "history" if (!self.home || self.boxed) && self.settings.is_none() => {
                Act::Pick(Kinds::History)
            }
            "stash" if (!self.home || self.boxed) && self.settings.is_none() => {
                return self.stash(window, cx);
            }
            "stashed" if (!self.home || self.boxed) && self.settings.is_none() => {
                Act::Pick(Kinds::Stash)
            }
            "find" if !self.home && self.settings.is_none() => {
                return self.find_open(window, cx);
            }
            "find-next" if !self.home && self.settings.is_none() => {
                return self.find_move(1, window, cx);
            }
            "find-previous" if !self.home && self.settings.is_none() => {
                return self.find_move(-1, window, cx);
            }
            "retry" | "compact" if !self.home && self.settings.is_none() => Act::Slash(id.into()),
            "next-turn" | "previous-turn" if !self.home && self.settings.is_none() => {
                let Some(turn) = self.turn_beside(id == "next-turn", false) else {
                    return;
                };
                Act::Jump(turn)
            }
            "fold-steps" if !self.home && self.settings.is_none() => {
                return self.toggle_all_steps(cx);
            }
            "copy-chat" | "export-chat" | "fork-chat" if !self.home && self.settings.is_none() => {
                let job = match id {
                    "copy-chat" => Errand::Copy,
                    "export-chat" => Errand::Export,
                    _ => Errand::Fork,
                };
                let Some(session) = self.conv().session.clone() else {
                    return complain("There is nothing in this chat yet.".into(), window, cx);
                };
                Act::Aside(job, session)
            }
            "undo" if !self.home && self.settings.is_none() => Act::Pick(Kinds::Undo),
            "project-rules" => return self.open_rules(window, cx),
            "system-prompt" if remote::far(&self.conv().cwd) => {
                return complain(remote::NOT_YET.into(), window, cx);
            }
            "system-prompt" => Act::File(prefs::gray_home().join("AGENTS.md")),
            "zoom-in" => return self.zoom(10., window, cx),
            "zoom-out" => return self.zoom(-10., window, cx),
            "zoom-reset" => Act::Set(vec!["zoom"], None),
            "full-screen" => return window.toggle_fullscreen(),
            "zen" => Act::Zen,
            "reopen" => {
                let known = |id: &String| self.sessions.iter().any(|s| s.id == *id);
                let Some(at) = self.closed.iter().rposition(known) else {
                    return;
                };
                Act::Tabbed(self.closed.remove(at))
            }
            "update" => return self.update_gray(window, cx),
            "restart" => {
                if let Some(said) = self.losable() {
                    return window.push_notification(Notification::new().message(said), cx);
                }
                return self.restart(window, cx);
            }
            "quit" => return cx.quit(),
            _ if id.starts_with("plugin.") => return self.start_job(id, self.at, None, window, cx),
            _ => return,
        };
        self.act(act, window, cx);
    }

    pub fn zoom(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let to = (self.prefs.zoom() + by).clamp(ZOOM.0, ZOOM.1);
        self.act(Act::Set(vec!["zoom"], Some(prefs::number(to))), window, cx)
    }

    pub fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Browser> {
        let browser = match &self.pane_view.browser {
            Some(browser) => browser.clone(),
            None => {
                let browser = cx.new(|cx| Browser::new(window, cx));
                self.pane_view._browser_heard = Some(cx.subscribe_in(
                    &browser,
                    window,
                    |this, _, said, window, cx| match said {
                        browser::Said::Attach(png, block) => {
                            this.attach_page(png, block, window, cx)
                        }
                    },
                ));
                self.pane_view.browser = Some(browser.clone());
                browser
            }
        };
        let folder = worktree::project_of(&self.conv().cwd);
        let keys = self.prefs.shortcuts().into_iter();
        let keys = keys.filter(|s| s.id == "browser").find_map(|s| s.keys);
        browser.update(cx, |browser, cx| {
            browser.toggle = keys.map(|keys| prefs::label(&keys));
            browser.open(folder, window, cx)
        });
        browser
    }

    pub fn attach_page(
        &mut self,
        png: &[u8],
        block: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = crate::data_dir().join("pasted");
        let path = dir.join(format!("page-{}-{}.png", model::now(), png.len()));
        let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, png));
        if let Err(e) = written {
            return complain(format!("The picture could not be saved: {e}"), window, cx);
        }
        self.attach(&[path], window, cx);
        let typed = self.typed_in(self.at, cx);
        let gap = if typed.trim().is_empty() { "" } else { "\n\n" };
        let text = format!("{}{gap}{block}\n\n", typed.trim_end());
        self.fill(&text, window, cx);
        self.sync(cx);
    }

    pub fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let act = match act {
            Act::Command(name, act) => {
                self.ran(name, cx);
                *act
            }
            Act::AllCommands => {
                if let Some(picker) = &mut self.picking.picker {
                    picker.lane = picker::ALL.into();
                }
                return self.filter(cx);
            }
            act => act,
        };
        if let Act::StopSubagents(runs) = act {
            return self.stop_subagents(self.at, runs, cx);
        }
        let mut split = self.split.take();
        let retry_turn = self.picking.picker.as_ref().and_then(|p| p.retry_turn);
        let picked = self.picking.picker.as_ref().map(|p| p.kind);
        if let Some(picker) = self.picking.picker.take() {
            if picker.kind == Kinds::Slash {
                self.fill("", window, cx);
            }
            split = split.filter(|_| picker.kind == Kinds::Split);
            self.refocus(window, cx);
        }
        self.recording = None;
        if self.guarded(&act) {
            let said = "Save or cancel the theme you are editing first.";
            return complain(said.into(), window, cx);
        }
        self.undo.take_if(|u| u.asking());
        if !matches!(
            act,
            Act::Sidebar
                | Act::Pin(_)
                | Act::Pick(_)
                | Act::Rename(_)
                | Act::Renamed
                | Act::Archive(_)
                | Act::Archived
                | Act::Place(_)
        ) {
            self.pane_view.drawer = false;
        }
        let key = self.talks[self.at].key;
        match act {
            Act::Home if self.prefs.shows("inbox") => self.go_home(window, cx),
            Act::Home => {}
            Act::Show(key) => return self.show_tab(key, window, cx),
            Act::Pane("browser") if !plugins::owned(Owner::Browser) => return,
            Act::Pane(id) => self.toggle_pane(id, window, cx),
            Act::Visit(url) if !plugins::owned(Owner::Browser) => return cx.open_url(&url),
            Act::Visit(url) => self.visit_url(url, window, cx),
            Act::Page(id) => self.show_page(id, window, cx),
            Act::PagePane(id) => {
                self.pages.pane = Some(id);
                self.pane_view.pane = None;
                self.act(Act::Pane("plugin"), window, cx);
            }
            Act::PageJump(n) => self.page_jump(n, cx),
            Act::Job(id, side, text) => self.start_job(&id, side, text, window, cx),
            Act::Shown(id, on) => {
                let off = (!on).then(|| json!(false));
                self.save(&["show", &id], off, window, cx)
            }
            Act::PageDo(id, argv, sure) => self.page_do(id, argv, sure, window, cx),
            Act::PageEdit(id, argv, text, hint) => self.page_edit(id, argv, text, hint, window, cx),
            Act::PageTerminal(line) => self.type_in_terminal(format!("{line}\r"), window, cx),
            Act::PageSub(id, argv) => self.page_sub(id, argv, window, cx),
            Act::PagePick(id, argv, folder) => self.page_pick(id, argv, folder, window, cx),
            Act::PageRun(chat, line) => self.page_run_in(chat, line, window, cx),
            Act::PageFold(id) => self.page_fold(id, cx),
            Act::PageAgain(id) => self.page_again(id, cx),
            Act::Draft(text) => {
                self.act(Act::New, window, cx);
                self.fill(&text, window, cx);
                self.typed(window, cx);
            }
            Act::Unfold(path) => self.unfold(path, cx),
            Act::Enlarge(path) => {
                let shown = crate::panes::lens::sized(&[path]);
                if !shown.is_empty() {
                    self.magnify(shown, 0, window, cx);
                }
            }
            Act::Keep(path) => self.keep_picture(path, cx),
            Act::Play(path) => self.play(path, window, cx),
            Act::File(path) => return self.open_file(path, window, cx),
            Act::Line(path, line) => {
                self.act(Act::File(path), window, cx);
                self.files_view.goto = Some(line);
            }
            Act::Reveal(path) if remote::far(&path) => {
                complain(remote::NOT_YET.into(), window, cx);
            }
            Act::Reveal(path) => cx.open_with_system(&path),
            Act::Edit(path) => self.edit(&path, window, cx),
            Act::Add(path) => {
                self.at = 0;
                self.attach(&[path], window, cx);
            }
            Act::Placeable => self.open_picker(Kinds::Placeable, window, cx),
            Act::Unpane => {
                self.pane_view.pane = None;
                self.unfollow(true);
                self.refocus(window, cx);
            }
            Act::Beside(id) => self.open_split(Some(id), Way::Right, split, window, cx),
            Act::Below(id) => self.open_split(Some(id), Way::Down, split, window, cx),
            Act::BesideNew => self.open_split(None, Way::Right, split, window, cx),
            Act::Split(way) => {
                self.split = Some((self.at, way));
                if self.pane_view.pane.take().is_some() {
                    self.unfollow(true);
                }
                return self.open_picker(Kinds::Split, window, cx);
            }
            Act::Leave(side) => self.close_side(side, window, cx),
            Act::Subagent(_) if !plugins::owned(Owner::Subagents) => {}
            Act::Subagent(run)
                if picked == Some(Kinds::Subagents)
                    && self.subagents.iter().any(|s| s.running && s.run == run) =>
            {
                self.inspect_subagent(&run, window, cx)
            }
            Act::Subagent(run) => self.open_subagent(&run, window, cx),
            Act::Main => return self.open_main(window, cx),
            Act::New => self.start_chat(window, cx),
            Act::Open(id) => self.open_chat(id, window, cx),
            Act::Go(by) => self.follow_trail(by, window, cx),
            Act::Isolate => {
                let key = self.talks[0].key;
                if let Some(conv) = self.by_key(key) {
                    conv.isolate = !conv.isolate;
                }
                cx.notify();
            }
            Act::Branch(name, create) => return self.switch_branch(name, create, window, cx),
            Act::Folder(cwd) => return self.switch_folder(key, cwd, window, cx),
            Act::Browse => self.browse(true, window, cx),
            Act::BrowseExtra => self.browse_extra(false, window, cx),
            Act::BrowseMove => self.browse_extra(true, window, cx),
            Act::Move(to) => return self.move_chat(&to, window, cx),
            Act::Repo(top) => self.repo_picked(top, cx),
            Act::AddFolder(folder) => self.set_folder(folder, true, window, cx),
            Act::DropFolder(folder) => self.set_folder(folder, false, window, cx),
            Act::Machine(_) | Act::RunOn(_) | Act::Roam(..) | Act::Mend(..)
                if !self.prefs.shows("machines") => {}
            Act::Machine(name) => return self.roam(name, String::new(), window, cx),
            Act::RunOn(place) => return self.run_on(place, window, cx),
            Act::Roam(name, path) => return self.roam(name, path, window, cx),
            Act::Mend(name, cure) => return self.mend(name, cure, window, cx),
            Act::Connect(id) => return self.connect(id, window, cx),
            Act::RefreshModels(id) => {
                self.wanted_lane = Some(id.clone());
                self.open_picker(Kinds::Models, window, cx);
                return self.show_lane(id, window, cx);
            }
            Act::Join(typed) => return self.join(typed, window, cx),
            Act::CopyKey => return self.copy_key(window, cx),
            Act::Disconnect(id) => return self.disconnect(id, window, cx),
            Act::Link(url) => cx.open_url(&url),
            Act::Attach => self.browse(false, window, cx),
            Act::Model(ref provider, ref model)
                if self.tune(key, Some((provider, model)), None, window, cx) => {}
            Act::Effort(ref effort) if self.tune(key, None, Some(effort), window, cx) => {}
            Act::Model(..) if self.refuse(key, "Change the model", window, cx) => {}
            Act::Effort(_) if self.refuse(key, "Change the effort", window, cx) => {}
            Act::Fast(_) if self.refuse(key, "Change the speed", window, cx) => {}
            Act::Part(..) if self.refuse(key, "Change the model", window, cx) => {}
            Act::Model(provider, model) if self.lent().any(|p| p["id"] == provider.as_str()) => {
                return self.bring_model(provider, model, window, cx);
            }
            Act::Model(provider, model) => {
                self.choose_model_part(key, Act::Model(provider, model), retry_turn, window, cx)
            }
            Act::Effort(effort) => self.set_effort(key, effort, window, cx),
            Act::Part(provider, slot, option) => self.choose_model_part(
                key,
                Act::Part(provider, slot, option),
                retry_turn,
                window,
                cx,
            ),
            Act::Fast(on) => self.set_fast(key, on, window, cx),
            Act::Pick(kind) => return self.open_picker(kind, window, cx),
            Act::Sidebar => self.toggle_sidebar(window, cx),
            Act::Zen => {
                self.zen = !self.zen;
                cx.notify();
            }
            Act::Tabbed(id) => {
                self.apart = true;
                return self.act(Act::Open(id), window, cx);
            }
            Act::CloseTab(key) => return self.close_tab(key, window, cx),
            Act::CloseOtherTabs(keep) => return self.close_other_tabs(keep, window, cx),
            Act::Jump(turn) => {
                if let Some(item_ix) = self.turn_start(turn) {
                    self.scroll_row(item_ix);
                }
            }
            Act::Rename(id) => self.begin_rename(id, window, cx),
            Act::Renamed => self.finish_rename(window, cx),
            Act::Aside(job, id) => return self.aside(id, job, window, cx),
            Act::Archive(id) => self.toggle_archive(id, cx),
            Act::RemoveWorktree(id) => self.remove_worktree(&id, window, cx),
            Act::Archived => {
                self.sidebar_view.show_archived = !self.sidebar_view.show_archived;
                self.sidebar_view.show_snoozed = false;
            }
            Act::Snooze(id, until) if self.prefs.shows("snooze") => self.snooze(id, until, cx),
            Act::Snooze(..) => {}
            Act::Snoozed => {
                self.sidebar_view.show_snoozed = !self.sidebar_view.show_snoozed;
                self.sidebar_view.show_archived = false;
            }
            Act::Place(place) => {
                self.machines.show(place);
                self.settings = None;
                self.pane_view.drawer = window.viewport_size().width < px(NARROW);
                self.sidebar_view.sidebar = true;
            }
            Act::Pin(id) => self.toggle_pin(id, cx),
            Act::Settings => {
                let act = match self.settings {
                    None | Some(Tab::Plugins) => Act::Tab(self.settled),
                    Some(_) => Act::Shut,
                };
                return self.act(act, window, cx);
            }
            Act::Shut => return self.shut(window, cx),
            Act::Plugin(name) => self.show_plugin(name, window, cx),
            Act::Account(what) => self.account(what, window, cx),
            Act::Fallback(what) => self.change_fallbacks(what, cx),
            Act::Tab(Tab::Spend) if !plugins::owned(Owner::Spend) => return,
            Act::Tab(tab) => self.open_settings_tab(tab, window, cx),
            Act::Set(at, value) => self.change_setting(at, value, window, cx),
            Act::Wear(id, dark) => self.wear(&id, dark, window, cx),
            Act::Theme(what) => self.themed(what, window, cx),
            Act::Basic(key, on) => self.set_basic(key, on, window, cx),
            Act::Look(name) => {
                self.save(&["look"], name.map(|n| json!(n)), window, cx);
            }
            Act::SaveLook => self.save_named_look(window, cx),
            Act::Clear => match self.prefs.clone().clear() {
                Ok(()) => self.reload(window, cx),
                Err(e) => complain(e, window, cx),
            },
            Act::Uncolor => self.recolor(Map::new(), window, cx),
            Act::Record(id) => {
                self.recording = Some(id);
                self.refocus(window, cx);
            }
            Act::Unset(id) => self.save(&["keys", &id], None, window, cx),
            Act::Options(name) => self.toggle_plugin_options(name, window, cx),
            Act::Change(verb, name) => self.change_plugin(verb, name, window, cx),
            Act::Shelf(on) => {
                self.shelf = on;
                self.goods = Goods::Plugins;
                self.plugin_page.details = None;
                cx.notify();
            }
            Act::Aisle(id) => {
                self.aisle = id;
                cx.notify();
            }
            Act::Goods(goods) => {
                self.shelf = true;
                self.goods = goods;
                self.plugin_page.details = None;
                cx.notify();
            }
            Act::Unfind => self
                .plugin_page
                .finder
                .update(cx, |i, cx| i.set_value("", window, cx)),
            Act::Details(name) => {
                self.plugin_page.details = name.map(|n| plugins::details(&n));
                cx.notify();
            }
            Act::Confirm(what) => {
                self.plugin_page.confirm = what;
                cx.notify();
            }
            Act::Choose(plugin, option, value) => {
                match plugins::choose(&plugin, &option, value) {
                    Ok(()) => self.renew(window, cx),
                    Err(e) => complain(e, window, cx),
                }
                self.reload(window, cx);
            }
            Act::Run(id) => return self.run(id, window, cx),
            Act::Stop if self.stop_subagent(window, cx) => {}
            Act::Stop if self.stoppable_elsewhere(self.at) => {
                self.stop_elsewhere(self.at, window, cx)
            }
            Act::Stop => self.stop_chat(key, window, cx),
            Act::StopSubagents(_) | Act::Command(..) | Act::AllCommands => {}
            Act::Background => {
                self.conv_mut()
                    .post("background", json!({"type": "background"}));
            }
            Act::StopJob(id) => {
                self.at = self.pane_view.jobs_side;
                self.conv_mut().stop_job(&id);
            }
            Act::Slash(line) if line == "btw" && picked == Some(Kinds::Slash) => {
                self.fill("/btw ", window, cx);
            }
            Act::Slash(line) => match self.route(&line) {
                Some(Route::Window(act)) => return self.act(act, window, cx),
                Some(Route::Terminal) => {
                    let said = slash::needs_terminal(&line);
                    window.push_notification(Notification::new().message(said), cx);
                }
                Some(Route::Engine) | None => {
                    if !self.holds_cold(&format!("/{line}"), cx) {
                        self.run_command(&line, window, cx);
                    }
                }
            },
            Act::Mention(path) => self.mention(&path, window, cx),
            Act::Recall(text, files) => self.bring(text, files, window, cx),
            Act::Unstash(line) => self.unstash(&line, window, cx),
            Act::Undo(t, i) => self.undo_to(self.at, (t, i), window, cx),
        }
        self.sync(cx);
    }

    fn show_tab(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.known(key).map(|c| c.session.clone()) {
            Some(Some(id)) => return self.act(Act::Open(id), window, cx),
            Some(None) => match self.side_of(key) {
                Some(side) => {
                    self.home = false;
                    self.settings = None;
                    self.at = side;
                    self.refocus(window, cx);
                }
                None => self.show(0, key, window, cx),
            },
            None => {
                if let Some(leaf) = self.leaf_of(key).cloned() {
                    return self.show_leaf(leaf, window, cx);
                }
            }
        }
        self.sync(cx);
    }

    fn toggle_pane(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let mut open = !self.home && self.settings.is_none() && self.pane_view.pane == Some(id);
        if id == "jobs" {
            open &= self.pane_view.jobs_side == self.at;
            self.pane_view.jobs_side = self.at;
        }
        self.home = false;
        self.settings = None;
        self.pane_view.pane = (!open).then_some(id);
        self.unfollow(open);
        self.files_view.review.pr.stale = true;
        self.files_view.review.reading = None;
        self.refresh_changes(cx);
        self.refocus(window, cx);
        if id == "browser" && !open {
            self.open_browser(window, cx);
        }
    }

    fn visit_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.home = false;
        self.settings = None;
        self.pane_view.pane = Some("browser");
        self.refocus(window, cx);
        let browser = self.open_browser(window, cx);
        browser.update(cx, |browser, cx| browser.visit(url, window, cx));
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = remote::placed(&self.conv().cwd, path);
        if stage::plays(&path) {
            return self.play(path, window, cx);
        }
        self.home = false;
        self.settings = None;
        self.pane_view.pane = Some("file");
        self.view_file(path, cx);
        self.refocus(window, cx);
        self.sync(cx);
    }

    fn open_split(
        &mut self,
        id: Option<String>,
        way: Way,
        split: Option<(usize, Way)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (from, way) = split.unwrap_or((self.at, way));
        self.home = false;
        self.settings = None;
        if let Some(side) = id.as_ref().and_then(|id| self.session_side(id)) {
            self.at = side;
            self.refocus(window, cx);
        } else if let Some(side) = self.widen(from, way, window, cx) {
            let cwd = self.conv_at(from).cwd.clone();
            match id {
                Some(id) => self.show_session(side, &id, window, cx),
                None => self.open_blank(side, cwd, window, cx),
            }
            if self.talks[side].key == 0 {
                self.vacate(side);
            }
        }
    }

    fn open_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self
            .main
            .clone()
            .filter(|id| self.of_session(id).is_some() || kept(id))
        {
            return self.act(Act::Open(id), window, cx);
        }
        if let Some(key) = self.making.filter(|key| self.known(*key).is_some()) {
            return self.act(Act::Show(key), window, cx);
        }
        self.apart = true;
        let cwd = reading_dir(&home());
        self.show_new(0, cwd, window, cx);
        self.making = Some(self.talks[0].key);
        self.sync(cx);
    }

    fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apart = true;
        let cwd = reading_dir(&worktree::project_of(&self.conv_at(0).cwd));
        let cwd = self.new_folder(cwd);
        self.show_new(0, cwd, window, cx);
        self.find_folder(window, cx);
    }

    fn open_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.trail.truncate(self.place + 1);
        for next in self
            .conv_at(0)
            .session
            .clone()
            .into_iter()
            .chain([id.clone()])
        {
            if self.trail.last() != Some(&next) {
                self.trail.push(next);
            }
        }
        self.place = self.trail.len() - 1;
        self.show_session(0, &id, window, cx)
    }

    fn follow_trail(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(to) = self.onward(by) {
            if let Some(here) = self.conv_at(0).session.clone()
                && self.trail.get(self.place) != Some(&here)
            {
                self.trail.truncate(self.place + 1);
                self.trail.push(here);
            }
            self.place = to;
            let id = self.trail[to].clone();
            self.show_session(0, &id, window, cx)
        }
    }

    fn switch_branch(
        &mut self,
        name: String,
        create: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.branch.as_ref() == Some(&name) {
            return;
        }
        let cwd = self.conv_at(0).cwd.clone();
        if self.convs.iter().any(|c| c.running && c.cwd == cwd) {
            window.push_notification(
                Notification::new()
                    .message("A chat is working in this folder. Switch when it is done.")
                    .with_type(NotificationType::Warning),
                cx,
            );
            return;
        }
        let task = cx
            .background_executor()
            .spawn(async move { git::switch(&cwd, &name, create) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    window.push_notification(
                        Notification::new()
                            .message(e)
                            .with_type(NotificationType::Error),
                        cx,
                    );
                }
                this.refresh_changes(cx);
                cx.notify();
            });
        })
        .detach();
        self.sync(cx);
    }

    fn switch_folder(
        &mut self,
        key: usize,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.moved_to(&cwd);
        if !self.conv().blank() {
            self.open_blank(self.at, cwd, window, cx);
            return self.sync(cx);
        }
        let side = self.at;
        let conv = self.conv_mut();
        let old = conv.slot();
        conv.release();
        conv.session = None;
        if remote::machine(&conv.cwd) != remote::machine(&cwd) {
            conv.model.clear();
            conv.provider.clear();
            conv.effort.clear();
            conv.account = Value::Null;
        }
        conv.cwd = cwd;
        conv.trouble = None;
        self.redraft(old, String::new(), cx);
        self.remember(side, cx);
        self.refresh_changes(cx);
        self.save_window(cx);
        self.reread(key, cx);
        self.sync(cx);
    }

    fn set_fast(&mut self, key: usize, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let row = json!({"type": "set_model", "fast": on});
        if self.send(key, "set_model", row, window, cx)
            && let Some(conv) = self.by_key(key)
        {
            conv.fast = on;
        }
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.viewport_size().width < px(NARROW) {
            self.pane_view.drawer = !self.pane_view.drawer;
        } else {
            self.sidebar_view.sidebar = !self.sidebar_view.sidebar;
            self.save_window(cx);
        }
    }

    fn close_tab(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.tabs.iter().position(|k| *k == key) else {
            return;
        };
        let front = self.front();
        self.tabs.remove(at);
        self.unpark(key);
        let near = self.tabs.get(at).or(self.tabs.last()).copied();
        if let Some(leaf) = self.leaf_of(key).cloned() {
            self.drop_leaf(&leaf);
            if let Some(near) = near.filter(|_| front == key) {
                self.act(Act::Show(near), window, cx);
            }
            return self.save_window(cx);
        }
        let session = self.by_key(key).and_then(|conv| {
            conv.drawer = None;
            conv.session.clone()
        });
        if let Some(id) = session {
            self.closed.retain(|c| *c != id);
            self.closed.push(id);
        }
        if let Some(side) = self.side_of(key).filter(|_| self.grid.many()) {
            self.close_side(side, window, cx);
            if front == key {
                return self.save_window(cx);
            }
        } else if self.talks[0].key == key {
            let (left, right) = self.tabs.split_at(at);
            let next =
                (right.iter().chain(left.iter().rev()).copied()).find(|k| self.known(*k).is_some());
            self.at = 0;
            match next {
                Some(next) => self.act(Act::Show(next), window, cx),
                None => {
                    self.apart = true;
                    let cwd = self.conv_at(0).cwd.clone();
                    self.show_new(0, cwd, window, cx);
                }
            }
        }
        let then = if front == key { near } else { Some(front) };
        if let Some(then) = then.filter(|k| self.leaf_of(*k).is_some()) {
            self.act(Act::Show(then), window, cx);
        }
        self.save_window(cx);
        self.sync(cx);
    }

    fn close_other_tabs(&mut self, keep: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.contains(&keep) {
            return;
        }
        let others: Vec<usize> = self.tabs.iter().copied().filter(|k| *k != keep).collect();
        for other in others {
            let session = self.by_key(other).and_then(|conv| {
                conv.drawer = None;
                conv.session.clone()
            });
            if let Some(id) = session {
                self.closed.retain(|c| *c != id);
                self.closed.push(id);
            }
        }
        self.tabs.retain(|k| *k == keep);
        self.parked.clear();
        self.leaves.retain(|l| l.0 == keep);
        if self.front() != keep || self.talks[0].key != keep {
            if let Some(side) = self.side_of(keep) {
                self.close_side(side, window, cx);
            }
            self.at = 0;
            self.act(Act::Show(keep), window, cx);
        }
        self.save_window(cx);
        self.sync(cx);
    }

    fn begin_rename(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.sessions.iter().find(|s| s.id == id);
        let title = title.map(|s| s.title.clone()).unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let heard = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.act(Act::Renamed, window, cx),
                InputEvent::Blur => this.act(Act::Renamed, window, cx),
                _ => {}
            },
        );
        self.sidebar_view.renaming = Some((id, input.clone(), heard));
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let _ = cx.update(|window, cx| {
                input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    let end = input.value().len();
                    input.set_selected_range(0..end, cx);
                })
            });
        })
        .detach();
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, input, _)) = self.sidebar_view.renaming.take() {
            let said = input.read(cx).value().to_string();
            if !self.rename_far(&id, &said, window, cx) {
                self.rename(&id, &said, window, cx);
            }
            self.refocus(window, cx);
        }
    }

    fn toggle_archive(&mut self, id: String, cx: &mut Context<Self>) {
        let back = self.archived.remove(&id);
        if !back {
            self.snoozed.remove(&id);
            self.archived.insert(id);
        }
        flash::show(if back { "Restored" } else { "Archived" }, cx);
        self.save_window(cx);
    }

    fn toggle_pin(&mut self, id: String, cx: &mut Context<Self>) {
        match self.sidebar_view.pinned.iter().position(|p| *p == id) {
            Some(at) => {
                self.sidebar_view.pinned.remove(at);
            }
            None => self.sidebar_view.pinned.push(id),
        }
        self.save_window(cx);
    }

    fn show_plugin(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let plugin = self.plugin_page.plugins.iter().find(|p| p.name == name);
        let title = plugin.map_or(name.clone(), |p| p.title.clone());
        self.plugin_page
            .finder
            .update(cx, |i, cx| i.set_value(title, window, cx));
        self.shelf = false;
        self.goods = Goods::Plugins;
        self.plugin_page.details = None;
        self.plugin_page.optioned = BTreeSet::from([name]);
        self.act(Act::Tab(Tab::Plugins), window, cx);
    }

    fn open_settings_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = Some(tab);
        if matches!(tab, Tab::Accounts | Tab::Plugins) {
            self.load_accounts(cx);
        }
        if tab == Tab::Accounts {
            self.load_fallbacks(cx);
        }
        if tab == Tab::Spend {
            self.load_spend(cx);
        }
        self.refocus(window, cx);
    }

    fn change_setting(
        &mut self,
        at: Vec<&'static str>,
        value: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save(&at, value, window, cx);
        if at == ["art"] || at == ["art_every"] {
            crate::look::pictures::turned();
        }
        if at == ["isolate"] {
            let on = self.prefs.flag(&["isolate"], false);
            for conv in self.convs.iter_mut().filter(|c| c.blank()) {
                conv.isolate = on && worktree::of(&conv.cwd).is_none();
            }
        }
    }

    fn set_basic(
        &mut self,
        key: &'static str,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = basics::save(key, on) {
            complain(e, window, cx);
        } else if key == "intro" {
            self.intro.play_intro = on && plugins::owned(Owner::Intro);
            if !self.intro.play_intro {
                self.intro.intro_done = true;
            }
        }
    }

    fn save_named_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.look_name.read(cx).value().trim().to_string();
        match self.prefs.clone().save_look(&name) {
            Ok(()) => {
                self.look_name
                    .update(cx, |i, cx| i.set_value("", window, cx));
                self.reload(window, cx);
                flash::show("Saved", cx);
            }
            Err(e) => complain(e, window, cx),
        }
    }

    fn toggle_plugin_options(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.plugin_page.optioned.remove(&name) {
            self.load_parts(&name, window, cx);
            self.plugin_page.optioned.insert(name);
        }
        cx.notify();
    }

    fn stop_chat(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let conv = self.conv_mut();
        if conv.ready {
            let sent = (0..conv.queued.len()).collect::<Vec<_>>();
            conv.recall(&sent, Back::Edit);
            conv.halting = conv.running;
            conv.jumping = false;
            let (sent, unsent) = std::mem::take(&mut conv.queued)
                .into_iter()
                .partition(|p| p.sent);
            conv.queued = sent;
            conv.post("interrupt", json!({"type": "interrupt"}));
            self.put_back(key, unsent, window, cx);
        } else if conv.engine.is_some() {
            self.lost(key, String::new(), window, cx);
            self.conv_mut().trouble = None;
        }
    }

    pub fn unfolded(&self, side: usize, t: usize, i: usize) -> bool {
        let turn = &self.conv_at(side).turns[t];
        let item = &turn.items[i];
        let usual = matches!(&item.kind, Kind::Report(r) if !r.event && !turn.reported(i))
            || self.prefs.steps().of(item) == Some(Fold::Open);
        item.open.unwrap_or(usual)
    }

    pub fn toggle(&mut self, side: usize, row: Row, cx: &mut Context<Self>) {
        self.at = side;
        let steps = self.prefs.steps();
        let last = self.conv().turns.len().saturating_sub(1);
        let before = self.talks[side].rows.clone();
        let (follow_end, opened) = match row {
            Row::Head(t) => {
                let turn = &mut self.conv_mut().turns[t];
                if turn.running {
                    let groups = turn.groups(steps);
                    let open = !groups.iter().all(|g| turn.spread(g, steps));
                    for group in groups {
                        turn.items[group[0]].spread = Some(open);
                    }
                    (open && t == last, open)
                } else {
                    let open = !turn.opened(steps);
                    turn.open = Some(open);
                    if open && turn.only_thought() {
                        for item in &mut turn.items {
                            item.open = Some(true);
                        }
                    }
                    (open && t == last, open)
                }
            }
            Row::Group(t, i) => {
                let turn = &mut self.conv_mut().turns[t];
                let group = turn.group(i, steps);
                if group.is_empty() {
                    return;
                }
                let open = !turn.spread(&group, steps);
                turn.items[i].spread = Some(open);
                (open && t == last, open)
            }
            Row::Item(t, i) => {
                let open = !self.unfolded(side, t, i);
                let item = &mut self.conv_mut().turns[t].items[i];
                item.open = Some(open);
                item.whole &= open;
                (false, open)
            }
            _ => return,
        };
        if follow_end {
            let talk = &mut self.talks[side];
            talk.place = None;
            talk.slack = px(0.);
            talk.list.set_follow_mode(FollowMode::Tail);
            self.sync(cx);
            self.talks[side].list.scroll_to_end();
        } else {
            self.settle(side, cx);
        }
        let mut shown = self.talks[side].rows.clone();
        shown.retain(|row| !before.contains(row));
        self.toggled = Some(Toggled {
            key: self.talks[side].key,
            row,
            open: opened,
            shown,
            at: Instant::now(),
        });
    }

    pub fn toggle_whole(&mut self, side: usize, t: usize, i: usize, cx: &mut Context<Self>) {
        self.at = side;
        let item = &mut self.conv_mut().turns[t].items[i];
        item.whole = !item.whole;
        let talk = &self.talks[side];
        let at = talk.rows.iter().position(|row| *row == Row::Item(t, i));
        if let Some(item_ix) = at.filter(|at| *at <= talk.list.logical_scroll_top().item_ix) {
            talk.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: gpui_kit::px(0.),
            });
        }
        self.settle(side, cx);
    }

    pub fn settle(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        talk.place = None;
        talk.list.pause_following_tail();
        talk.slack = talk.list.viewport_bounds().size.height;
        talk.drawn = false;
        self.sync(cx);
        cx.spawn(async move |this, cx| {
            for left in (0..30).rev() {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let settled = this.update(cx, |this, cx| {
                    let settled = this.talks[side].drawn || left == 0;
                    if settled {
                        this.trim(side, cx);
                    }
                    settled
                });
                if settled.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn close_gap(&mut self, side: usize) {
        let talk = &mut self.talks[side];
        if talk.list.is_following_tail() || (talk.slack > px(0.) && !talk.drawn) {
            return;
        }
        let end = talk.rows.len().saturating_sub(1);
        let Some(last) = talk.list.bounds_for_item(end) else {
            return;
        };
        let over = last.bottom() - talk.list.viewport_bounds().bottom();
        let grown = talk.slack > px(0.) && over >= talk.slack;
        if grown || over < px(-1.) {
            talk.slack = px(0.);
            talk.list.set_follow_mode(FollowMode::Tail);
        } else if talk.slack > px(0.) && over > px(0.) {
            talk.slack -= over;
        }
    }

    pub fn trim(&mut self, side: usize, cx: &mut Context<Self>) {
        let talk = &mut self.talks[side];
        let top = talk.list.logical_scroll_top();
        let still = top.item_ix == 0 && top.offset_in_item <= px(0.);
        let end = talk.rows.len().saturating_sub(1);
        let needed = match talk.list.bounds_for_item(end) {
            Some(last) if !still && talk.drawn => {
                talk.slack - (last.bottom() - talk.list.viewport_bounds().bottom())
            }
            _ => px(0.),
        };
        talk.slack = needed.clamp(px(0.), talk.slack);
        cx.notify();
    }

    pub fn last_steps(&self) -> Option<Row> {
        let talk = &self.talks[self.at];
        let turns = &self.conv().turns;
        let last = turns.len().checked_sub(1)?;
        let row = Row::Head(last);
        (turns[last].foldable(self.prefs.steps()) && talk.rows.contains(&row)).then_some(row)
    }

    pub fn turn_start(&self, t: usize) -> Option<usize> {
        let rows = &self.talks[self.at].rows;
        let first = rows.iter().position(|row| *row == Row::Item(t, 0));
        first.or_else(|| {
            rows.iter().position(|row| match row {
                Row::Head(at) | Row::Foot(at) | Row::Group(at, _) | Row::Item(at, _) => *at == t,
            })
        })
    }

    pub fn scroll_row(&mut self, item_ix: usize) {
        let talk = &mut self.talks[self.at];
        talk.place = None;
        talk.list.pause_following_tail();
        talk.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }

    pub fn turn_beside(&self, next: bool, prompts: bool) -> Option<usize> {
        let top = self.talks[self.at].list.logical_scroll_top();
        let turns = &self.conv().turns;
        let mut starts = (0..turns.len())
            .filter(|t| !prompts || turns[*t].prompt().is_some())
            .filter_map(|t| self.turn_start(t).map(|ix| (t, ix)));
        let found = match next {
            true => starts.find(|(_, ix)| *ix > top.item_ix),
            false => starts.rfind(|(_, ix)| {
                *ix < top.item_ix || *ix == top.item_ix && top.offset_in_item > px(0.)
            }),
        };
        found.map(|(t, _)| t)
    }

    pub fn toggle_all_steps(&mut self, cx: &mut Context<Self>) {
        let steps = self.prefs.steps();
        let side = self.at;
        let turns = &mut self.conv_mut().turns;
        let open = turns.iter().filter(|t| t.foldable(steps)).any(|turn| {
            let folded = !turn.running && !turn.opened(steps);
            folded || !turn.groups(steps).iter().all(|g| turn.spread(g, steps))
        });
        for turn in turns.iter_mut().filter(|t| t.foldable(steps)) {
            if !turn.running {
                turn.open = Some(open);
                if open && turn.only_thought() {
                    for item in &mut turn.items {
                        item.open = Some(true);
                    }
                }
            }
            for group in turn.groups(steps) {
                turn.items[group[0]].spread = Some(open);
            }
        }
        self.settle(side, cx);
    }

    pub fn mark_move(&mut self, key: usize) {
        let Some(conv) = self.known(key) else {
            return;
        };
        if self.subagent(conv).is_some() {
            return;
        }
        let now = Lane::of(conv);
        let was = conv.lane.clone().filter(|was| !was.same(&now));
        let earlier = conv.turns.len() > 1;
        let taken = conv.turns.last().is_none_or(|t| {
            t.moved.is_some()
                || matches!(t.items.first().map(|i| &i.kind), Some(Kind::Notice { text, .. })
                    if text.starts_with(model::SWITCHED))
        });
        let moved = was.filter(|_| earlier && !taken).map(|was| {
            let ((from, old), (to, new)) = (self.lane_called(&was), self.lane_called(&now));
            let on = |model: String, provider: String| match old == new || provider.is_empty() {
                true => model,
                false => format!("{model} on {provider}"),
            };
            let stop = |lane: &Lane, name| model::Stop {
                provider: lane.provider.clone(),
                model: lane.model.clone(),
                name,
                level: lane.level(),
            };
            let from = stop(&was, on(from, old.clone()));
            let to = stop(&now, on(to, new.clone()));
            let tuned = from.tuned(&to);
            let said = match tuned {
                true => format!("{} changed from {} to {}", to.name, from.pace(), to.pace()),
                false => format!("Switched from {} to {}", from.name, to.name),
            };
            let before = conv.turns.iter().rev().find_map(|t| t.moved.as_ref());
            let mut path = before.map(|m| m.path.clone()).unwrap_or_default();
            path.retain(|s| {
                [&from, &to]
                    .iter()
                    .all(|e| (&e.provider, &e.model) != (&s.provider, &s.model))
            });
            path.extend([from, to]);
            model::Moved {
                said,
                cold: if tuned { 0. } else { conv.usage.carried() },
                path,
            }
        });
        if let Some(conv) = self.by_key(key) {
            conv.lane = Some(now);
            if moved.is_some()
                && let Some(turn) = conv.turns.last_mut()
            {
                turn.moved = moved;
                crate::models::limits::moved(conv.session.as_deref(), turn);
            }
        }
    }
}

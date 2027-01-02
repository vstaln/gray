use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffEvent, DiffFile, DiffFileStatus, DiffHunkSeparator, DiffLinePosition,
    DiffLineRange, DiffSide, DiffState,
};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Act, Gray, Kinds, complain, folder_name};
use crate::art::icons::GIcon;
use crate::chat::flash;
use crate::code::git::{self, Desk, Lost};
use crate::code::projects::{self, Repo};
use crate::code::worktree;
use crate::look::theme::{ink, px};
use crate::system::remote;

pub const NUMBERED: f32 = 520.;

pub struct Note {
    path: String,
    lines: String,
    quote: String,
    text: String,
}

impl Note {
    pub fn quoted(&self) -> String {
        let longest = self
            .quote
            .split(|c| c != '`')
            .map(str::len)
            .max()
            .unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        let quote = self.quote.trim_end_matches('\n');
        let (path, lines) = (&self.path, &self.lines);
        format!("{path}, {lines}:\n{fence}\n{quote}\n{fence}\n{}", self.text)
    }
}

pub fn told(text: String, notes: &[Note]) -> String {
    std::iter::once(text)
        .chain(notes.iter().map(Note::quoted))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

struct Draft {
    dir: PathBuf,
    range: DiffLineRange,
    quote: String,
    input: Entity<TextareaState>,
    _sub: Subscription,
}

#[derive(Default)]
pub struct Review {
    pub turn: bool,
    draft: Option<Draft>,
    stale: bool,
    pub reading: Option<usize>,
    fresh: bool,
    seen: Option<u64>,
    none: Option<(usize, bool, PathBuf)>,
    over: Option<DiffLinePosition>,
    from: Option<DiffLinePosition>,
    sub: Option<Subscription>,
    desk: Option<std::rc::Rc<Desk>>,
    asked: usize,
    answered: usize,
    busy: bool,
    asking: Option<Asking>,
    lost: Vec<Lost>,
    letters: Vec<Letter>,
    pub pr: crate::code::pr::Pr,
    repos: Vec<Repo>,
    added: Vec<PathBuf>,
    picked: Option<PathBuf>,
    at: Option<(PathBuf, PathBuf)>,
    branch_of: PathBuf,
    tops: [(PathBuf, Option<PathBuf>); 2],
    busy_key: Option<(usize, PathBuf, Vec<PathBuf>)>,
    working: bool,
}

struct Asking {
    top: PathBuf,
    name: String,
    at: SharedString,
    said: String,
    seals: Vec<(String, String)>,
}

struct Letter {
    top: PathBuf,
    input: Entity<InputState>,
    failed: Option<String>,
    _sub: Subscription,
}

enum Work {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(Asking),
    Restore(Lost),
    Commit(String),
}

enum Worked {
    Plain(Result<(), String>),
    Lost(Option<Lost>, Result<(), String>),
    Commit(Result<(), String>),
}

fn touched(file: &DiffFile) -> Vec<String> {
    let old = file
        .original_path()
        .filter(|old| file.status() != DiffFileStatus::Copied && *old != file.path());
    let both = [old, Some(file.path())];
    both.into_iter().flatten().map(|p| p.to_string()).collect()
}

impl Review {
    pub fn open(&self) -> bool {
        self.draft.is_some()
    }
}

fn busy_in(top: &Path, running: &[PathBuf]) -> bool {
    let real = top.canonicalize().unwrap_or_else(|_| top.to_path_buf());
    let near = |at: &Path| {
        let by = |at: &Path, top: &Path| at.starts_with(top) || projects::lists(at, top);
        by(at, top) || at.canonicalize().is_ok_and(|at| by(&at, &real))
    };
    running.iter().any(|cwd| {
        near(cwd)
            || projects::extras(&worktree::project_of(cwd))
                .iter()
                .any(|f| near(f))
    })
}

fn lines(range: &DiffLineRange) -> String {
    let old = |side| side == DiffSide::Original;
    let (start, end) = (range.start(), range.end());
    match (old(range.side()), old(range.end_side())) {
        (false, false) if start == end => format!("line {start}"),
        (false, false) => format!("lines {start}-{end}"),
        (true, true) if start == end => format!("removed line {start}"),
        (true, true) => format!("removed lines {start}-{end}"),
        (true, false) => format!("removed line {start} to line {end}"),
        (false, true) => format!("line {start} to removed line {end}"),
    }
}

fn between(from: &DiffLinePosition, to: &DiffLinePosition) -> DiffLineRange {
    DiffLineRange::new(from.path().clone(), from.side(), from.line(), to.line())
        .with_end_side(to.side())
}

impl Gray {
    pub fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.load_tree(cx);
        self.files_view.review.asked += 1;
        let round = self.files_view.review.asked;
        let conv = self.conv_at(0);
        let (key, cwd, turn) = (conv.key, conv.cwd.clone(), self.files_view.review.turn);
        let tree = conv.tree.clone();
        let edited: Vec<PathBuf> = conv.turns.iter().flat_map(|t| t.worked_in(&cwd)).collect();
        let picked = self.files_view.review.picked.clone();
        let project = worktree::project_of(&cwd);
        let shown = self.pane_view.pane == Some("changes");
        let asked = (cwd.clone(), picked.clone());
        if self.files_view.review.branch_of != cwd {
            self.files_view.review.branch_of = cwd.clone();
            self.branch = None;
        }
        if !shown && !self.prefs.shows("changed_lines") {
            return self.read_branch(round, key, cwd, cx);
        }
        let task = cx.background_executor().spawn(async move {
            let far = remote::far(&cwd);
            let (repos, added) = match far {
                true => Default::default(),
                false => (
                    projects::repos(&cwd, &project, &edited, shown),
                    projects::extras(&project),
                ),
            };
            let own = if far { None } else { git::top(&cwd) };
            let chosen = picked.filter(|p| repos.iter().any(|r| r.top == *p));
            let asked_for = chosen.is_some();
            let dir = match chosen.or_else(|| repos.first().map(|r| r.top.clone())) {
                Some(top) if !turn && Some(&top) != own.as_ref() => top,
                _ => cwd.clone(),
            };
            let known = !turn && !far;
            let desk = known.then(|| git::desk(&dir).ok()).flatten();
            let text = match (turn, tree) {
                (true, None) => String::new(),
                (true, tree) => git::diff(&cwd, tree.as_deref()),
                (false, _) => git::diff(&dir, None),
            };
            let mut hasher = DefaultHasher::new();
            dir.hash(&mut hasher);
            text.hash(&mut hasher);
            let files = DiffFile::parse(&text).unwrap_or_default();
            let shown = files
                .iter()
                .fold((0, 0), |(a, d), f| (a + f.additions(), d + f.deletions()));
            let worked = || edited.iter().any(|p| git::top(p).as_ref() == Some(&dir));
            let stats = match turn || far {
                true => shown,
                false if own.is_some() || asked_for || worked() => {
                    git::unmerged(&dir).unwrap_or(shown)
                }
                false => (0, 0),
            };
            let tops = [&cwd, &dir].map(|d| (d.clone(), git::top(d)));
            let found = (git::branch(&cwd), tops);
            (
                hasher.finish(),
                files,
                stats,
                desk,
                repos,
                added,
                dir,
                found,
            )
        });
        cx.spawn(async move |this, cx| {
            let (seen, files, stats, desk, repos, added, dir, (branch, tops)) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.talks[0].key != key || this.files_view.review.turn != turn {
                    return;
                }
                if (&this.conv_at(0).cwd, &this.files_view.review.picked) != (&asked.0, &asked.1) {
                    return;
                }
                if round < this.files_view.review.answered {
                    return;
                }
                this.files_view.review.answered = round;
                this.files_view.review.repos = repos;
                this.files_view.review.added = added;
                this.files_view.review.tops = tops;
                if !this.files_view.review.open() {
                    let at = Some((asked.0, dir));
                    if this.files_view.review.at != at {
                        this.files_view.changes = None;
                        this.files_view.stats = (0, 0);
                        this.files_view.review.seen = None;
                        this.files_view.review.asking = None;
                        this.files_view.review.at = at;
                    }
                    this.files_view.review.desk = desk.map(std::rc::Rc::new);
                }
                this.branch = branch;
                this.files_view.stats = stats;
                cx.notify();
                if this.files_view.review.open() {
                    this.files_view.review.stale = true;
                    return;
                }
                let none = files.is_empty();
                this.files_view.review.none =
                    none.then(|| (key, turn, this.conv_at(0).cwd.clone()));
                this.files_view.review.fresh = false;
                if this.files_view.review.seen == Some(seen) && this.files_view.changes.is_some() {
                    return;
                }
                if this.files_view.review.reading == Some(key)
                    && this.files_view.changes.is_some()
                    && !none
                {
                    this.files_view.review.fresh = true;
                    return;
                }
                this.files_view.review.seen = Some(seen);
                match (&this.files_view.changes, files.is_empty()) {
                    (_, true) => this.files_view.changes = None,
                    (Some(state), _) => state.update(cx, |s, cx| s.set_files(files, cx)),
                    (None, _) => {
                        this.files_view.review.sub = None;
                        this.files_view.changes = Some(cx.new(|cx| DiffState::new(files, cx)));
                    }
                }
                this.snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn read_branch(&mut self, round: usize, key: usize, cwd: PathBuf, cx: &mut Context<Self>) {
        let from = cwd.clone();
        let task = cx
            .background_executor()
            .spawn(async move { git::branch(&from) });
        cx.spawn(async move |this, cx| {
            let branch = task.await;
            let _ = this.update(cx, |this, cx| {
                let conv = this.conv_at(0);
                if (conv.key, &conv.cwd) != (key, &cwd) || round < this.files_view.review.answered {
                    return;
                }
                this.files_view.review.answered = round;
                this.branch = branch;
                if !this.files_view.review.open() {
                    this.files_view.changes = None;
                    this.files_view.stats = (0, 0);
                    this.files_view.review.seen = None;
                    this.files_view.review.none = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn no_changes(&self) -> &'static str {
        let conv = self.conv_at(0);
        let answered = self
            .files_view
            .review
            .none
            .as_ref()
            .is_some_and(|(key, turn, cwd)| {
                *key == conv.key && *turn == self.files_view.review.turn && *cwd == conv.cwd
            });
        let far = remote::far(&conv.cwd);
        match (answered, self.files_view.review.turn) {
            (false, _) => "",
            _ if !far && self.files_view.review.repos.is_empty() => {
                "This folder is not a git project, so there are no changes to show."
            }
            (true, true) => "No changes this turn",
            (true, false) => "No uncommitted changes",
        }
    }

    pub fn scope(&mut self, turn: bool, cx: &mut Context<Self>) {
        if self.files_view.review.turn != turn {
            self.keep_note(cx);
            if turn && self.repo_dir() != self.conv_at(0).cwd {
                self.files_view.review.picked = None;
                self.files_view.changes = None;
            }
            self.files_view.review.turn = turn;
            self.files_view.review.reading = None;
            self.files_view.review.desk = None;
            self.files_view.review.asking = None;
            self.refresh_changes(cx);
            cx.notify();
        }
    }

    pub fn repo_dir(&self) -> PathBuf {
        let cwd = &self.conv_at(0).cwd;
        let at = self.files_view.review.at.as_ref();
        at.filter(|(asked, _)| asked == cwd && !self.files_view.review.turn)
            .map_or_else(|| cwd.clone(), |(_, dir)| dir.clone())
    }

    pub fn counted_in(&self) -> Option<String> {
        let (_, dir) = self.files_view.review.at.as_ref()?;
        let name = git::top(dir)?.file_name()?.to_string_lossy().into_owned();
        Some(match self.files_view.review.turn {
            true => format!("Changed in {name} this turn"),
            false => format!("Changed in {name} and not in main yet"),
        })
    }

    pub fn repo_picked(&mut self, top: PathBuf, cx: &mut Context<Self>) {
        self.keep_note(cx);
        if git::top(&self.conv_at(0).cwd).as_ref() != Some(&top) {
            self.files_view.review.turn = false;
        }
        self.files_view.review.picked = Some(top);
        self.files_view.review.desk = None;
        self.files_view.review.asking = None;
        self.files_view.review.none = None;
        self.files_view.changes = None;
        self.files_view.stats = (0, 0);
        self.refresh_changes(cx);
        cx.notify();
    }

    pub fn set_folder(
        &mut self,
        folder: PathBuf,
        add: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = worktree::project_of(&self.conv_at(0).cwd);
        if add && (!folder.is_dir() || folder == project) {
            return complain("Choose another folder to add.".into(), window, cx);
        }
        if let Err(said) = projects::set(&project, &folder, add) {
            return complain(said, window, cx);
        }
        self.files_view.review.pr.stale = true;
        flash::show(
            if add {
                "Folder added"
            } else {
                "Folder removed"
            },
            cx,
        );
        self.refresh_changes(cx);
        cx.notify();
    }

    fn repo_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let plain =
            self.files_view.review.repos.len() < 2 && self.files_view.review.added.is_empty();
        if plain || remote::far(&self.conv_at(0).cwd) {
            return None;
        }
        let ink = ink(cx);
        let top = self.top_of(&self.repo_dir());
        let repos = self.files_view.review.repos.clone();
        let added = self.files_view.review.added.clone();
        let me = cx.weak_entity();
        let many = repos.len() > 1;
        let named = |r: &Repo| match r.changed {
            0 => r.name.clone(),
            n => format!("{} ({n})", r.name),
        };
        let button = match repos.iter().find(|r| Some(&r.top) == top.as_ref()) {
            Some(repo) if many => Button::new("repo").ghost().small().px(px(4.)).child(
                h_flex()
                    .min_w_0()
                    .gap(px(5.))
                    .child(div().min_w_0().truncate().child(named(repo)))
                    .child(
                        Icon::new(GIcon::ChevronDown)
                            .size(px(12.))
                            .flex_none()
                            .text_color(ink.mute),
                    ),
            ),
            _ => Button::new("repo")
                .ghost()
                .xsmall()
                .icon(Icon::new(GIcon::Folder).text_color(ink.mute))
                .tooltip("Project folders"),
        };
        let menu = button.dropdown_menu(move |mut menu, _, _| {
            let item = |name: String, act: Act| {
                let me = me.clone();
                PopupMenuItem::new(name).on_click(move |_, window, cx| {
                    let act = act.clone();
                    let _ = me.update(cx, |this, cx| this.act(act, window, cx));
                })
            };
            if many {
                for repo in &repos {
                    let on = Some(&repo.top) == top.as_ref();
                    menu = menu.item(item(named(repo), Act::Repo(repo.top.clone())).checked(on));
                }
                menu = menu.separator();
            }
            menu = menu.item(item(
                "Add folder to project".into(),
                Act::Pick(Kinds::Extra),
            ));
            for folder in &added {
                let name = format!("Remove {}", folder_name(folder));
                menu = menu.item(item(name, Act::DropFolder(folder.clone())));
            }
            menu
        });
        Some(menu.into_any_element())
    }

    fn open_note(&mut self, range: DiffLineRange, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.files_view.changes.clone() else {
            return;
        };
        self.keep_note(cx);
        let found = state.update(cx, |state, cx| {
            state.set_selected_lines(Some(range), cx);
            Some((state.selected_lines()?, state.selected_text(cx)))
        });
        let Some((range, quote)) = found else { return };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Comment")
        });
        let _sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = ev {
                this.keep_note(cx);
                this.close_note(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.files_view.review.draft = Some(Draft {
            dir: self.repo_dir(),
            range,
            quote,
            input,
            _sub,
        });
        self.sync(cx);
    }

    pub fn keep_note(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.files_view.review.draft.take() else {
            return;
        };
        if let Some(state) = &self.files_view.changes {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        let text = draft.input.read(cx).value().trim().to_string();
        let key = self.talks[0].key;
        let Some(conv) = self.by_key(key).filter(|_| !text.is_empty()) else {
            return;
        };
        let near = draft.range.path().to_string();
        let path = git::top(&draft.dir)
            .filter(|top| *top != conv.cwd)
            .map(|top| top.join(&near))
            .map(|full| full.strip_prefix(&conv.cwd).unwrap_or(&full).to_path_buf())
            .map_or(near, |p| p.display().to_string());
        conv.notes.push(Note {
            path,
            lines: lines(&draft.range),
            quote: draft.quote,
            text,
        });
    }

    pub fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files_view.review.draft = None;
        if let Some(state) = &self.files_view.changes {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        }
        if std::mem::take(&mut self.files_view.review.stale) {
            self.refresh_changes(cx);
        }
        self.refocus(window, cx);
        self.sync(cx);
    }

    pub fn changes_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let tab = |id: &'static str, title: &'static str, turn: bool, cx: &mut Context<Self>| {
            let on = self.files_view.review.turn == turn;
            div()
                .id(id)
                .flex_none()
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { ink.text } else { ink.mute })
                .hover(|s| s.text_color(ink.text))
                .child(title)
                .on_click(cx.listener(move |this, _, _, cx| this.scope(turn, cx)))
        };
        let own = self.repo_dir() == self.conv_at(0).cwd;
        let many = self.files_view.review.repos.len() > 1;
        let menu = self.repo_menu(cx);
        let (first, last) = if many { (menu, None) } else { (None, menu) };
        let edited = self
            .conv_at(0)
            .turns
            .last()
            .is_some_and(|t| t.changed() > 0);
        let fresh = self.files_view.review.fresh
            && self.files_view.review.reading == Some(self.talks[0].key);
        let turns = own && (edited || self.files_view.review.turn);
        if first.is_none() && last.is_none() && !turns && !fresh {
            return None;
        }
        Some(
            h_flex()
                .flex_none()
                .min_w_0()
                .px(px(20.))
                .py(px(4.))
                .gap(px(14.))
                .border_b_1()
                .border_color(ink.line)
                .text_size(ink.size(12.))
                .children(first)
                .child(tab("scope-all", "Uncommitted", false, cx))
                .when(turns, |s| s.child(tab("scope-turn", "This turn", true, cx)))
                .children(last)
                .when(fresh, |s| {
                    s.child(div().flex_1()).child(
                        Button::new("changes-fresh")
                            .ghost()
                            .xsmall()
                            .label("Show new changes")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.files_view.review.reading = None;
                                this.refresh_changes(cx);
                            })),
                    )
                }),
        )
    }

    pub fn changes_body(
        &mut self,
        state: Entity<DiffState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        if self.files_view.review.sub.is_none() {
            self.files_view.review.sub =
                Some(
                    cx.subscribe_in(&state, window, |this, _, ev: &DiffEvent, window, cx| {
                        if let DiffEvent::SelectionEnded(range) = ev {
                            this.open_note(range.clone(), window, cx);
                        }
                    }),
                );
        }
        let (me, hovering, noting) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let draft = self.files_view.review.draft.as_ref();
        let input = draft.map(|d| d.input.clone());
        let place = draft.map(|d| {
            let range = &d.range;
            let end = DiffLinePosition::new(range.path().clone(), range.end_side(), range.end());
            DiffAnnotation::line("note", end)
        });
        let asking = self.discard_question(cx);
        let asked = asking.as_ref().map(|(at, _)| at.clone());
        let place = place
            .into_iter()
            .chain(asked.map(|at| DiffAnnotation::file("discard", at)));
        let confirm = asking.map(|(_, row)| row);
        let controls = self.controls(cx);
        let (size, small) = (ink.size(14.), ink.size(12.));
        let diff = Diff::new(&state)
            .line_number(self.pane_view.pane_width >= NUMBERED)
            .hunk_separator(DiffHunkSeparator::LineInfo)
            .soft_wrap(true)
            .border_0()
            .bg(transparent_black())
            .on_line_click(move |at, _, window, cx| {
                let range = between(at, at);
                let _ = me.update(cx, |this, cx| this.open_note(range, window, cx));
            })
            .on_line_hover(move |at, _, cx| {
                if let Some(at) = at {
                    let _ = hovering
                        .update(cx, |this, _| this.files_view.review.over = Some(at.clone()));
                }
            })
            .annotations(place)
            .render_header(move |file, window, cx| {
                let path = file.path();
                let cut = path.rfind('/').map_or(0, |at| at + 1);
                let moved = file.original_path().filter(|old| *old != path);
                let folder = match moved {
                    Some(old) => format!("from {old}"),
                    None => path[..cut].trim_end_matches('/').to_string(),
                };
                let status = match file.status() {
                    DiffFileStatus::Added => "Added",
                    DiffFileStatus::Deleted => "Deleted",
                    DiffFileStatus::Renamed => "Renamed",
                    DiffFileStatus::Copied => "Copied",
                    DiffFileStatus::Conflicted => "Conflicted",
                    _ => "",
                };
                let quiet = || div().flex_none().text_size(small).text_color(ink.mute);
                h_flex()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .id("diff-path")
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .tooltip(crate::view::whole(path.to_string()))
                            .child(
                                div()
                                    .flex_none()
                                    .max_w_full()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(path[cut..].to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(small)
                                    .text_color(ink.mute)
                                    .child(folder),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(px(6.))
                            .text_size(small)
                            .when(file.additions() > 0, |s| {
                                let count = format!("+{}", file.additions());
                                s.child(div().text_color(ink.add).child(count))
                            })
                            .when(file.deletions() > 0, |s| {
                                let count = format!("−{}", file.deletions());
                                s.child(div().text_color(ink.del).child(count))
                            }),
                    )
                    .when(!status.is_empty(), |s| s.child(quiet().child(status)))
                    .child(controls(file, window, cx))
            })
            .render_annotation(move |on, window, cx| {
                if on.position().is_none() {
                    return div().children(confirm.as_ref().map(|c| c(window, cx)));
                }
                let (keep, drop) = (noting.clone(), noting.clone());
                v_flex().children(input.as_ref().map(|i| {
                    v_flex()
                        .child(Textarea::new(i).appearance(false).text_size(size))
                        .child(
                            h_flex()
                                .justify_end()
                                .gap(px(6.))
                                .p(px(6.))
                                .child(
                                    Button::new("note-drop")
                                        .ghost()
                                        .xsmall()
                                        .label("Cancel")
                                        .on_click(move |_, window, cx| {
                                            let _ = drop
                                                .update(cx, |this, cx| this.close_note(window, cx));
                                        }),
                                )
                                .child(
                                    Button::new("note-keep")
                                        .primary()
                                        .xsmall()
                                        .label("Comment")
                                        .on_click(move |_, window, cx| {
                                            let _ = keep.update(cx, |this, cx| {
                                                this.keep_note(cx);
                                                this.close_note(window, cx);
                                            });
                                        }),
                                ),
                        )
                }))
            });
        div()
            .flex_1()
            .min_h_0()
            .on_scroll_wheel(cx.listener(|this, _, _, _| {
                this.files_view.review.reading = Some(this.talks[0].key);
            }))
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _, _| {
                this.files_view.review.reading = Some(this.talks[0].key);
                let left = ev.button == MouseButton::Left;
                this.files_view.review.from = this.files_view.review.over.clone().filter(|_| left);
            }))
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| {
                let (Some(from), Some(to)) = (
                    this.files_view.review.from.take(),
                    &this.files_view.review.over,
                ) else {
                    return;
                };
                let gutter = this
                    .files_view
                    .changes
                    .as_ref()
                    .is_some_and(|s| s.read(cx).selected_lines().is_some());
                if !gutter && from != *to && from.path() == to.path() {
                    let range = between(&from, to);
                    this.open_note(range, window, cx);
                }
            }))
            .child(diff)
            .into_any_element()
    }

    pub fn desk(&self) -> Option<std::rc::Rc<Desk>> {
        let desk = self.files_view.review.desk.as_ref();
        desk.filter(|d| d.dir == self.repo_dir()).cloned()
    }

    fn top_of(&self, dir: &Path) -> Option<PathBuf> {
        let found = self.files_view.review.tops.iter().find(|(at, _)| at == dir);
        found.and_then(|(_, top)| top.clone())
    }

    fn running_in(&self) -> Vec<PathBuf> {
        let chats = self.convs.iter().filter(|c| c.running).map(|c| &c.cwd);
        let others = self.sessions.iter();
        let others = others.filter(|s| self.live.get(&s.id) == Some(&true));
        chats.chain(others.map(|s| &s.cwd)).cloned().collect()
    }

    pub fn watch_busy(&mut self, cx: &mut Context<Self>) {
        let top = match self.desk() {
            Some(desk) => desk.top.clone(),
            None => self.conv_at(0).cwd.clone(),
        };
        let running = self.running_in();
        let key = Some((
            self.files_view.review.answered,
            top.clone(),
            running.clone(),
        ));
        if self.files_view.review.busy_key == key {
            return;
        }
        if self
            .files_view
            .review
            .busy_key
            .as_ref()
            .is_none_or(|k| k.1 != top)
        {
            self.files_view.review.working = false;
        }
        self.files_view.review.busy_key = key.clone();
        let task = cx
            .background_executor()
            .spawn(async move { busy_in(&top, &running) });
        cx.spawn(async move |this, cx| {
            let working = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.files_view.review.busy_key == key
                    && this.files_view.review.working != working
                {
                    this.files_view.review.working = working;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn controls(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(&DiffFile, &mut Window, &mut App) -> Div + 'static + use<> {
        let me = cx.weak_entity();
        let cwd = &self.conv_at(0).cwd;
        let dir = self.repo_dir();
        let top = self.top_of(&dir).unwrap_or(dir);
        let (far, turn) = (remote::far(cwd), self.files_view.review.turn);
        let desk = self.desk();
        let (busy, asking) = (
            self.files_view.review.busy,
            self.files_view.review.asking.is_some(),
        );
        let working = desk.is_some() && self.files_view.review.working;
        move |file, _, _| {
            let row = h_flex().flex_none().gap(px(2.)).when(!far, |s| {
                let (me, path) = (me.clone(), top.join(file.path().as_ref()));
                s.child(
                    Button::new("edit")
                        .ghost()
                        .small()
                        .icon(GIcon::Compose)
                        .tooltip("Open in editor")
                        .on_click(move |_, window, cx| {
                            let act = Act::Edit(path.clone());
                            let _ = me.update(cx, |this, cx| this.act(act, window, cx));
                        }),
                )
            });
            let paths = touched(file);
            let entries = desk.iter().flat_map(|d| d.entries.iter());
            let entries: Vec<_> = entries.filter(|(p, _)| paths.contains(p)).collect();
            if turn || (!far && entries.is_empty()) {
                return row;
            }
            let button = |id: &'static str, icon: GIcon, title: &'static str| {
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(icon)
                    .tooltip(title)
                    .disabled(busy)
            };
            let conflict = entries.iter().any(|(_, e)| e.conflict);
            let picked = |staged: bool| {
                let on = entries
                    .iter()
                    .filter(|(_, e)| if staged { e.staged } else { e.unstaged });
                on.map(|(p, _)| p.to_string()).collect::<Vec<_>>()
            };
            let (stage, unstage) = (picked(false), picked(true));
            let row = row
                .when(far || !stage.is_empty(), |s| {
                    let me = me.clone();
                    let title = if conflict { "Mark resolved" } else { "Stage" };
                    let icon = if conflict { GIcon::Check } else { GIcon::Plus };
                    s.child(button("stage", icon, title).on_click(move |_, window, cx| {
                        let work = Work::Stage(stage.clone());
                        let _ = me.update(cx, |this, cx| this.work(work, window, cx));
                    }))
                })
                .when(!unstage.is_empty(), |s| {
                    let me = me.clone();
                    s.child(button("unstage", GIcon::Minus, "Unstage").on_click(
                        move |_, window, cx| {
                            let work = Work::Unstage(unstage.clone());
                            let _ = me.update(cx, |this, cx| this.work(work, window, cx));
                        },
                    ))
                });
            if entries.iter().any(|(_, e)| e.fixed) {
                return row;
            }
            let merging = desk.as_ref().is_some_and(|d| d.merging);
            let stopped = match (conflict || merging, working) {
                (true, _) => Some("Finish or abort the merge first"),
                (_, true) => Some("Wait for the reply to finish"),
                _ => None,
            };
            let old = file.original_path().filter(|old| *old != file.path());
            let name = match old {
                Some(old) if paths.len() > 1 => format!("{old} → {}", file.path()),
                _ => file.path().to_string(),
            };
            let at = file.path().clone();
            let me = me.clone();
            row.child(
                Button::new("discard")
                    .ghost()
                    .small()
                    .label("Discard")
                    .disabled(busy || asking || stopped.is_some())
                    .tooltip(stopped.unwrap_or("Discard changes"))
                    .on_click(move |_, window, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.ask_discard(name.clone(), at.clone(), &paths, window, cx)
                        });
                    }),
            )
        }
    }

    fn ask_discard(
        &mut self,
        name: String,
        at: SharedString,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if remote::far(&self.conv_at(0).cwd) {
            return complain(remote::NOT_YET.into(), window, cx);
        }
        let Some(desk) = self.desk() else {
            return;
        };
        let any = |on: fn(&git::Entry) -> bool| {
            let mut entries = paths.iter().filter_map(|p| desk.entries.get(p));
            entries.any(on)
        };
        let said = match (paths.len() == 1 && any(|e| e.new), any(|e| e.staged)) {
            (true, _) => format!("Delete the new file {name}?"),
            (_, true) => format!("Discard all changes to {name}, including staged ones?"),
            _ => format!("Discard all changes to {name}?"),
        };
        self.files_view.review.asking = Some(Asking {
            top: desk.top.clone(),
            seals: desk.seals(paths),
            name,
            at,
            said: format!("{said} You can undo this until Gray closes."),
        });
        cx.notify();
    }

    fn discard_question(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(
        SharedString,
        impl Fn(&mut Window, &mut App) -> Div + 'static + use<>,
    )> {
        let desk = self.desk()?;
        let asking = self.files_view.review.asking.as_ref();
        let asking = asking.filter(|a| a.top == desk.top)?;
        let (said, me) = (asking.said.clone(), cx.weak_entity());
        let stopped = self.files_view.review.busy || self.files_view.review.working;
        let show = move |_: &mut Window, _: &mut App| {
            let (no, yes) = (me.clone(), me.clone());
            h_flex()
                .flex_wrap()
                .gap(px(8.))
                .child(div().flex_1().min_w(px(200.)).child(said.clone()))
                .child(
                    Button::new("discard-no")
                        .ghost()
                        .small()
                        .label("Cancel")
                        .on_click(move |_, _, cx| {
                            let _ = no.update(cx, |this, cx| {
                                this.files_view.review.asking = None;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Button::new("discard-yes")
                        .danger()
                        .small()
                        .label("Discard changes")
                        .disabled(stopped)
                        .when(stopped, |s| s.tooltip("Wait for the reply to finish"))
                        .on_click(move |_, window, cx| {
                            let _ = yes.update(cx, |this, cx| {
                                if let Some(asking) = this.files_view.review.asking.take() {
                                    this.work(Work::Discard(asking), window, cx);
                                }
                            });
                        }),
                )
        };
        Some((asking.at.clone(), show))
    }

    fn work(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        self.files_view.review.reading = None;
        let dir = self.repo_dir();
        if remote::far(&dir) {
            return complain(remote::NOT_YET.into(), window, cx);
        }
        let Some(desk) = self.desk().filter(|_| !self.files_view.review.busy) else {
            return;
        };
        let (top, root, index) = (desk.top.clone(), desk.top.clone(), desk.index());
        if matches!(work, Work::Discard(_) | Work::Restore(_)) && busy_in(&top, &self.running_in())
        {
            if let Work::Restore(lost) = work {
                self.files_view.review.lost.push(lost);
            }
            return complain("Wait for the reply to finish.".into(), window, cx);
        }
        self.keep_note(cx);
        self.files_view.review.busy = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            match work {
                Work::Stage(paths) => Worked::Plain(git::stage(&root, &paths)),
                Work::Unstage(paths) => Worked::Plain(git::unstage(&root, &paths)),
                Work::Commit(text) => Worked::Commit(git::commit(&dir, &index, &text)),
                Work::Discard(ask) => match git::discard(&dir, &ask.top, &ask.name, &ask.seals) {
                    Ok(lost) => Worked::Lost(Some(lost), Ok(())),
                    Err((lost, said)) => Worked::Lost(lost, Err(said)),
                },
                Work::Restore(mut lost) => match git::restore(&dir, &mut lost) {
                    Ok(()) => Worked::Lost(None, Ok(())),
                    Err(said) => Worked::Lost(Some(lost), Err(said)),
                },
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.files_view.review.busy = false;
                let told = match done {
                    Worked::Plain(told) => told,
                    Worked::Lost(lost, told) => {
                        this.files_view.review.lost.extend(lost);
                        told
                    }
                    Worked::Commit(told) => {
                        this.files_view.review.pr.stale |= told.is_ok();
                        let letters = &mut this.files_view.review.letters;
                        if let Some(letter) = letters.iter_mut().find(|l| l.top == top) {
                            letter.failed = told.as_ref().err().cloned();
                            if told.is_ok() {
                                letter.input.update(cx, |i, cx| i.set_value("", window, cx));
                                flash::show("Committed", cx);
                            }
                        }
                        Ok(())
                    }
                };
                if let Err(said) = told {
                    complain(said, window, cx);
                }
                this.refresh_changes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn letter(&mut self, top: &Path, window: &mut Window, cx: &mut Context<Self>) -> &Letter {
        let at = self
            .files_view
            .review
            .letters
            .iter()
            .position(|l| l.top == top);
        let at = at.unwrap_or_else(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Commit message"));
            let _sub = cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            });
            self.files_view.review.letters.push(Letter {
                top: top.to_path_buf(),
                input,
                failed: None,
                _sub,
            });
            self.files_view.review.letters.len() - 1
        });
        &self.files_view.review.letters[at]
    }

    pub fn commit_bar(
        &mut self,
        pane: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let far = remote::far(&self.conv_at(0).cwd);
        if pane != "changes"
            || self.files_view.review.turn
            || (far && self.files_view.changes.is_none())
        {
            return None;
        }
        let desk = self.desk();
        let top = match &desk {
            Some(desk) => desk.top.clone(),
            None if far => self.conv_at(0).cwd.clone(),
            None => return None,
        };
        let ink = ink(cx);
        let busy = self.files_view.review.busy;
        let entries = || desk.iter().flat_map(|d| d.entries.iter());
        let merging = desk.as_ref().is_some_and(|d| d.merging);
        let anything = far || merging || entries().next().is_some();
        let lost = self
            .files_view
            .review
            .lost
            .iter()
            .rposition(|l| l.top == top);
        if !anything && lost.is_none() {
            return None;
        }
        let shown: Vec<String> = match &self.files_view.changes {
            Some(state) => state.read(cx).files().iter().flat_map(touched).collect(),
            None => Vec::new(),
        };
        let working = self.files_view.review.working;
        let hidden = entries().filter(|(p, e)| e.staged && !shown.contains(p));
        let hidden = hidden.map(|(path, _)| {
            let paths = vec![path.clone()];
            h_flex()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().truncate().child(path.clone()))
                .child(
                    Button::new(SharedString::from(format!("unstage-{path}")))
                        .ghost()
                        .xsmall()
                        .label("Unstage")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.work(Work::Unstage(paths.clone()), window, cx)
                        })),
                )
        });
        let hidden: Vec<_> = hidden.collect();
        let undo = lost.map(|at| {
            let name = &self.files_view.review.lost[at].name;
            h_flex()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("Discarded {name}")),
                )
                .child(
                    Button::new("undo-discard")
                        .small()
                        .label("Undo")
                        .disabled(busy || working)
                        .when(working, |s| s.tooltip("Wait for the reply to finish"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if at < this.files_view.review.lost.len()
                                && !this.files_view.review.busy
                            {
                                let lost = this.files_view.review.lost.remove(at);
                                this.work(Work::Restore(lost), window, cx);
                            }
                        })),
                )
        });
        let all = entries().filter(|(_, e)| e.unstaged && !e.conflict);
        let all: Vec<String> = all.map(|(p, _)| p.clone()).collect();
        let staged = entries().any(|(_, e)| e.staged) || merging;
        let detached = desk.as_ref().is_some_and(|d| d.detached);
        let letter = self.letter(&top, window, cx);
        let (input, failed) = (letter.input.clone(), letter.failed.clone());
        let text = input.read(cx).value().trim().to_string();
        let about = match (staged, text.is_empty(), detached) {
            (false, ..) => Some("Nothing is staged"),
            (_, true, _) => Some("Write a commit message first"),
            (.., true) => Some("This commit will not be on a branch"),
            _ => None,
        };
        let (none, idle) = (all.is_empty(), !staged || text.is_empty());
        Some(
            v_flex()
                .flex_none()
                .gap(px(8.))
                .px(px(20.))
                .py(px(12.))
                .text_size(ink.size(13.))
                .children(undo)
                .when(!hidden.is_empty(), |s| {
                    s.child(
                        v_flex()
                            .id("hidden-staged")
                            .max_h(px(120.))
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .text_color(ink.mute)
                                    .child("Staged, but not in the changes above"),
                            )
                            .children(hidden),
                    )
                })
                .children(failed.map(|said| {
                    div()
                        .id("commit-failed")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .font_family(ink.mono.clone())
                        .text_size(ink.size(12.))
                        .text_color(ink.del)
                        .child(said)
                }))
                .when(anything, |s| {
                    s.child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded(ink.round)
                                    .border_1()
                                    .border_color(ink.line)
                                    .child(
                                        Input::new(&input)
                                            .small()
                                            .appearance(false)
                                            .aria_label("Commit message"),
                                    ),
                            )
                            .child(
                                Button::new("stage-all")
                                    .small()
                                    .label("Stage all")
                                    .disabled(busy || (none && !far))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.work(Work::Stage(all.clone()), window, cx)
                                    })),
                            )
                            .child(
                                Button::new("commit")
                                    .primary()
                                    .small()
                                    .label("Commit")
                                    .disabled(busy || (idle && !far))
                                    .when_some(about.filter(|_| !far), |s, about| s.tooltip(about))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.work(Work::Commit(text.clone()), window, cx)
                                    })),
                            ),
                    )
                }),
        )
    }

    pub fn notes(&self, side: usize, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let notes = &self.conv_at(side).notes;
        if notes.is_empty() {
            return None;
        }
        let row = h_flex().flex_wrap().gap(px(6.)).px(px(14.)).pt(px(12.));
        Some(row.children(notes.iter().enumerate().map(|(i, note)| {
            let name = Path::new(&note.path).file_name().unwrap_or_default();
            h_flex()
                .h(ink.row(28.))
                .max_w(px(320.))
                .min_w_0()
                .pl(px(10.))
                .pr(px(4.))
                .gap(px(6.))
                .rounded(ink.round)
                .bg(ink.pick)
                .text_size(ink.size(13.))
                .child(div().flex_none().text_color(ink.mute).child(format!(
                    "{}, {}",
                    name.to_string_lossy(),
                    note.lines
                )))
                .child(div().min_w_0().truncate().child(note.text.clone()))
                .child(
                    Button::new(("unnote", i))
                        .ghost()
                        .xsmall()
                        .icon(GIcon::Close)
                        .tooltip("Remove")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.at = side;
                            this.conv_mut().notes.remove(i);
                            this.sync(cx);
                        })),
                )
        })))
    }
}

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Gray, complain};
use crate::chat::flash;
use crate::look::theme::{ink, px};

const MISSING: &str = "Install the GitHub CLI to open pull requests";
const SIGNED_OUT: &str = "Run gh auth login to open pull requests";
const FIELDS: &str = "number,title,url,state,isDraft,mergeable,mergeStateStatus,reviewDecision,headRefOid,baseRefName,statusCheckRollup";
const METHODS: &str = "mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed,defaultBranchRef";

type Key = (usize, PathBuf, String);

#[derive(Default)]
pub struct Pr {
    pub stale: bool,
    key: Option<Key>,
    round: usize,
    loading: bool,
    view: Option<View>,
    forms: Vec<Form>,
    merging: Option<(u64, String)>,
    busy: bool,
    tick: Option<Task<()>>,
}

struct Form {
    top: PathBuf,
    branch: String,
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    draft: bool,
    failed: Option<String>,
}

enum View {
    Say(SharedString),
    Found(Box<Found>),
}

struct Found {
    remote: String,
    base: String,
    subjects: Vec<String>,
    unpushed: bool,
    pull: Option<Pull>,
    methods: Vec<(&'static str, &'static str)>,
}

#[derive(Clone)]
struct Pull {
    number: u64,
    title: String,
    url: String,
    state: String,
    draft: bool,
    sha: String,
    base: String,
    stuck: Option<&'static str>,
    passed: usize,
    failed: Vec<String>,
    running: usize,
}

#[derive(Clone)]
enum Job {
    Push,
    Create(String, String, String, bool),
    Ready(u64),
    Merge(u64, &'static str, String),
}

fn run(program: &str, dir: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    crate::command(program)
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = run("git", dir, args).map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    match out.status.success() {
        true => Ok(text(&out.stdout)),
        false => Err(text(&out.stderr)),
    }
}

fn gh(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = run("gh", dir, args).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => MISSING.to_string(),
        _ => e.to_string(),
    })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    match out.status.code() == Some(4) || said.contains("gh auth login") {
        true => Err(SIGNED_OUT.into()),
        false => Err(said),
    }
}

fn parsed(said: String) -> Result<Value, String> {
    serde_json::from_str(&said).map_err(|e| format!("gh answered with something unreadable: {e}"))
}

fn github(dir: &Path, branch: &str) -> Option<String> {
    let own = git(dir, &["config", &format!("branch.{branch}.remote")]).ok();
    let all = git(dir, &["remote"]).ok()?;
    let mut names: Vec<&str> = own.iter().map(String::as_str).collect();
    names.push("origin");
    names.extend(all.lines());
    let hosted = |name: &&str| {
        let written = git(dir, &["config", &format!("remote.{name}.url")]);
        let used = git(dir, &["remote", "get-url", name]);
        [written, used]
            .into_iter()
            .flatten()
            .any(|url| url.contains("github.com"))
    };
    names.into_iter().find(hosted).map(str::to_string)
}

fn count(dir: &Path, range: &str) -> Option<usize> {
    git(dir, &["rev-list", "--count", range]).ok()?.parse().ok()
}

fn checks(rows: &Value) -> (usize, Vec<String>, usize) {
    let (mut passed, mut failed, mut running) = (0, Vec::new(), 0);
    for row in rows.as_array().into_iter().flatten() {
        let text = |k: &str| row[k].as_str().unwrap_or_default();
        let (name, result) = match text("__typename") {
            "StatusContext" => (text("context"), text("state")),
            _ if text("status") != "COMPLETED" => (text("name"), "PENDING"),
            _ => (text("name"), text("conclusion")),
        };
        match result {
            "SUCCESS" | "NEUTRAL" => passed += 1,
            "SKIPPED" => {}
            "PENDING" | "EXPECTED" => running += 1,
            _ => failed.push(name.to_string()),
        }
    }
    (passed, failed, running)
}

fn pull(said: Value) -> Pull {
    let text = |k: &str| said[k].as_str().unwrap_or_default().to_string();
    let draft = said["isDraft"].as_bool().unwrap_or(false);
    let conflicts = text("mergeable") == "CONFLICTING" || text("mergeStateStatus") == "DIRTY";
    let stuck = if conflicts {
        Some("This branch has conflicts")
    } else if draft {
        Some("This pull request is a draft")
    } else if text("mergeStateStatus") != "BLOCKED" {
        None
    } else {
        Some(match text("reviewDecision").as_str() {
            "REVIEW_REQUIRED" => "GitHub is waiting for a review",
            "CHANGES_REQUESTED" => "A reviewer asked for changes",
            _ => "GitHub is blocking this merge",
        })
    };
    let (passed, failed, running) = checks(&said["statusCheckRollup"]);
    Pull {
        number: said["number"].as_u64().unwrap_or_default(),
        title: text("title"),
        url: text("url"),
        state: text("state"),
        draft,
        sha: text("headRefOid"),
        base: text("baseRefName"),
        stuck,
        passed,
        failed,
        running,
    }
}

fn look(top: &Path, branch: &str) -> Option<View> {
    let remote = github(top, branch)?;
    let head = format!("refs/remotes/{remote}/HEAD");
    let guess = git(top, &["symbolic-ref", &head]).ok().and_then(|r| {
        let under = format!("refs/remotes/{remote}/");
        r.strip_prefix(&under).map(str::to_string)
    });
    match &guess {
        Some(main) if main == branch => return None,
        None if branch == "main" || branch == "master" => return None,
        _ => {}
    }
    let found = || -> Result<Option<Found>, String> {
        let repo = parsed(gh(top, &["repo", "view", "--json", METHODS])?)?;
        let main = repo["defaultBranchRef"]["name"]
            .as_str()
            .unwrap_or_default();
        if main == branch {
            return Ok(None);
        }
        let pull = match gh(top, &["pr", "view", "--json", FIELDS]) {
            Ok(said) => Some(pull(parsed(said)?)),
            Err(said) if said.contains("no pull requests found") => None,
            Err(said) => return Err(said),
        };
        let open = pull.as_ref().filter(|p| p.state == "OPEN");
        let base = open.map_or(main, |p| &p.base).to_string();
        let log = |base: &str| {
            let range = format!("{base}..HEAD");
            git(top, &["log", "--reverse", "--format=%s", &range, "--"])
        };
        let mut subjects: Vec<String> = log(&format!("{remote}/{base}"))
            .or_else(|_| log(&base))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let merged = pull.as_ref().filter(|p| p.state == "MERGED");
        if merged.is_some_and(|p| count(top, &format!("{}..HEAD", p.sha)) == Some(0)) {
            subjects.clear();
        }
        let ahead = count(top, &format!("refs/remotes/{remote}/{branch}..HEAD"))
            .or_else(|| count(top, &format!("{}..HEAD", pull.as_ref()?.sha)));
        let allowed = [
            ("mergeCommitAllowed", "Merge commit", "--merge"),
            ("squashMergeAllowed", "Squash and merge", "--squash"),
            ("rebaseMergeAllowed", "Rebase and merge", "--rebase"),
        ];
        let methods = allowed
            .into_iter()
            .filter(|(key, ..)| repo[key].as_bool() == Some(true))
            .map(|(_, label, flag)| (label, flag))
            .collect();
        Ok(Some(Found {
            remote: remote.clone(),
            base,
            subjects,
            unpushed: ahead.is_some_and(|n| n > 0),
            pull,
            methods,
        }))
    };
    match found() {
        Ok(found) => found.map(|f| View::Found(Box::new(f))),
        Err(said) => Some(View::Say(said.into())),
    }
}

fn head(top: &Path, remote: &str, branch: &str) -> Result<String, String> {
    let repo = parsed(gh(top, &["repo", "view", "--json", "nameWithOwner"])?)?;
    let base = repo["nameWithOwner"].as_str().unwrap_or_default();
    let base = base.split('/').next().unwrap_or_default();
    let pushurl = git(top, &["config", &format!("remote.{remote}.pushurl")]);
    let written = git(top, &["config", &format!("remote.{remote}.url")]);
    let used = git(top, &["remote", "get-url", "--push", remote]);
    let owner = [pushurl, written, used]
        .into_iter()
        .flatten()
        .find(|url| url.contains("github.com"))
        .and_then(|url| {
            let path = url.trim_end_matches('/').trim_end_matches(".git");
            path.rsplit(['/', ':']).nth(1).map(str::to_string)
        });
    Ok(match owner {
        Some(owner) if !owner.eq_ignore_ascii_case(base) => format!("{owner}:{branch}"),
        _ => branch.to_string(),
    })
}

fn on(top: &Path, branch: &str) -> bool {
    crate::code::git::branch(top).as_deref() == Some(branch)
}

fn perform(top: &Path, branch: &str, remote: &str, job: Job) -> Result<(), String> {
    let push = || {
        if !on(top, branch) {
            return Err("The folder is now on another branch. Nothing was pushed.".to_string());
        }
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        git(top, &["push", "-u", remote, &spec]).map(drop)
    };
    match job {
        Job::Push => push(),
        Job::Create(title, body, base, draft) => {
            push()?;
            let head = head(top, remote, branch)?;
            let mut args = vec!["pr", "create", "--title", &title, "--body", &body];
            args.extend(["--base", &base, "--head", &head]);
            args.extend(draft.then_some("--draft"));
            gh(top, &args).map(drop)
        }
        Job::Ready(number) => gh(top, &["pr", "ready", &number.to_string()]).map(drop),
        Job::Merge(number, method, sha) => {
            let number = number.to_string();
            let args = ["pr", "merge", &number, method, "--match-head-commit", &sha];
            gh(top, &args).map(drop)
        }
    }
}

fn readable(branch: &str) -> String {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    let words = last.replace(['-', '_'], " ");
    match words.trim() {
        "" => branch.to_string(),
        words => crate::chat::model::capital(words),
    }
}

impl Gray {
    fn look_pr(&mut self, key: Key, cx: &mut Context<Self>) {
        let pr = &mut self.files_view.review.pr;
        if pr.key.as_ref() != Some(&key) {
            pr.key = Some(key.clone());
            pr.view = None;
            pr.merging = None;
            pr.tick = None;
            pr.loading = false;
            pr.stale = true;
        }
        if !pr.stale || pr.loading {
            return;
        }
        pr.stale = false;
        pr.loading = true;
        pr.round += 1;
        let round = pr.round;
        let task = cx
            .background_executor()
            .spawn(async move { look(&key.1, &key.2) });
        cx.spawn(async move |this, cx| {
            let view = task.await;
            let _ = this.update(cx, |this, cx| {
                let pr = &mut this.files_view.review.pr;
                if pr.round != round {
                    return;
                }
                pr.loading = false;
                let running = matches!(&view, Some(View::Found(f))
                    if f.pull.as_ref().is_some_and(|p| p.state == "OPEN" && p.running > 0));
                pr.view = view;
                pr.tick = running.then(|| {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_secs(30))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.files_view.review.pr.stale = true;
                            cx.notify();
                        });
                    })
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn pr_job(
        &mut self,
        top: PathBuf,
        branch: String,
        remote: String,
        job: Job,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.files_view.review.pr.busy, true) {
            return;
        }
        let creating = matches!(job, Job::Create(..));
        let said = match job {
            Job::Push => "Pushed",
            Job::Create(..) => "Pull request created",
            Job::Ready(_) => "Ready for review",
            Job::Merge(..) => "Merged",
        };
        self.files_view.review.pr.merging = None;
        cx.notify();
        let (at, from) = (top.clone(), branch.clone());
        let task = cx
            .background_executor()
            .spawn(async move { perform(&at, &from, &remote, job) });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let pr = &mut this.files_view.review.pr;
                pr.busy = false;
                pr.stale = true;
                pr.round += 1;
                pr.loading = false;
                let form = |f: &Form| f.top == top && f.branch == branch;
                match done {
                    Ok(()) => {
                        if creating {
                            pr.forms.retain(|f| !form(f));
                        }
                        flash::show(said, cx);
                    }
                    Err(why) => match pr
                        .forms
                        .iter_mut()
                        .find(|f| creating && form(f) && on(&top, &branch))
                    {
                        Some(form) => form.failed = Some(why),
                        None => complain(why, window, cx),
                    },
                }
                this.refresh_changes(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pr_line(&mut self, pane: &str, cx: &mut Context<Self>) -> Option<Div> {
        if pane != "changes" || self.files_view.review.turn || !self.prefs.shows("pull_requests") {
            return None;
        }
        let top = self.desk().filter(|d| !d.detached)?.top.clone();
        let branch = crate::code::git::branch(&top)?;
        self.look_pr((self.conv_at(0).key, top.clone(), branch.clone()), cx);
        let ink = ink(cx);
        let line = v_flex()
            .flex_none()
            .gap(px(8.))
            .px(px(20.))
            .py(px(12.))
            .border_t_1()
            .border_color(ink.line)
            .text_size(ink.size(13.));
        let busy = self.files_view.review.pr.busy;
        let found = match self.files_view.review.pr.view.as_ref()? {
            View::Say(said) => return Some(line.text_color(ink.mute).child(said.clone())),
            View::Found(found) => found,
        };
        let (remote, base) = (found.remote.clone(), found.base.clone());
        let (pull, unpushed) = (found.pull.clone(), found.unpushed);
        let (subjects, methods) = (found.subjects.clone(), found.methods.clone());
        let open = pull.as_ref().is_some_and(|p| p.state == "OPEN");
        let creatable = !open && !subjects.is_empty();
        if pull.is_none() && !creatable {
            return None;
        }
        let at = (top.clone(), branch.clone(), remote.clone());
        let me = cx.weak_entity();
        let job = move |job: Job| {
            let (me, (top, branch, remote)) = (me.clone(), at.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let job = job.clone();
                let _ = me.update(cx, |this, cx| {
                    this.pr_job(top.clone(), branch.clone(), remote.clone(), job, window, cx)
                });
            }
        };
        let line = line.when_some(pull.clone(), |line, p| {
            let state = match p.state.as_str() {
                "OPEN" if p.draft => "Draft",
                "OPEN" => "Open",
                "MERGED" => "Merged",
                _ => "Closed",
            };
            let mut sums = Vec::new();
            for (n, word) in [
                (p.passed, "passed"),
                (p.failed.len(), "failed"),
                (p.running, "running"),
            ] {
                if n > 0 {
                    sums.push(format!("{n} {word}"));
                }
            }
            let (url, number) = (p.url.clone(), p.number);
            let fix = format!(
                "Fix the failing checks on pull request #{number}: {}\n{url}",
                p.failed.join(", ")
            );
            let why = p
                .stuck
                .or(methods.is_empty().then_some("No merge method is allowed"));
            line.child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("#{number} {}", p.title)),
                    )
                    .child(div().flex_none().text_color(ink.mute).child(state)),
            )
            .when(!sums.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(if p.failed.is_empty() {
                            ink.mute
                        } else {
                            ink.del
                        })
                        .child(sums.join(", ")),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        Button::new("pr-open")
                            .small()
                            .label("Open on GitHub")
                            .on_click(move |_, _, cx| {
                                if url.starts_with("https://") {
                                    cx.open_url(&url);
                                }
                            }),
                    )
                    .when(open && unpushed, |s| {
                        s.child(
                            Button::new("pr-push")
                                .small()
                                .label("Push")
                                .disabled(busy)
                                .on_click(job(Job::Push)),
                        )
                    })
                    .when(open && p.draft, |s| {
                        s.child(
                            Button::new("pr-ready")
                                .small()
                                .label("Ready for review")
                                .disabled(busy)
                                .on_click(job(Job::Ready(number))),
                        )
                    })
                    .when(open && !p.failed.is_empty(), |s| {
                        s.child(
                            Button::new("pr-fix")
                                .small()
                                .label("Ask Gray to fix")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.at = 0;
                                    let typed = this.typed_in(0, cx);
                                    let text = match typed.trim().is_empty() {
                                        true => fix.clone(),
                                        false => format!("{typed}\n\n{fix}"),
                                    };
                                    this.fill(&text, window, cx);
                                })),
                        )
                    })
                    .when(open, |s| {
                        let sha = p.sha.clone();
                        s.child(
                            Button::new("pr-merge")
                                .small()
                                .label("Merge")
                                .disabled(busy || why.is_some())
                                .when_some(why, |s, why| s.tooltip(why))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.files_view.review.pr.merging = Some((number, sha.clone()));
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when_some(why.filter(|_| open), |s, why| {
                s.child(div().text_color(ink.mute).child(why))
            })
        });
        let asking = self.files_view.review.pr.merging.clone().filter(|_| open);
        let line = line.when_some(asking, |line, (number, sha)| {
            let into = pull.as_ref().map_or(&base, |p| &p.base);
            line.child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .child(format!("Merge #{number} into {into}?")),
                    )
                    .child(
                        Button::new("merge-no")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.files_view.review.pr.merging = None;
                                cx.notify();
                            })),
                    )
                    .children(methods.iter().enumerate().map(|(n, (label, flag))| {
                        let (top, branch) = (top.clone(), branch.clone());
                        let (remote, sha, flag) = (remote.clone(), sha.clone(), *flag);
                        Button::new(SharedString::from(*label))
                            .when(n == 0, |b| b.primary())
                            .small()
                            .label(*label)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let job = Job::Merge(number, flag, sha.clone());
                                let (top, branch) = (top.clone(), branch.clone());
                                this.pr_job(top, branch, remote.clone(), job, window, cx)
                            }))
                    })),
            )
        });
        if !creatable {
            return Some(line);
        }
        let forms = &self.files_view.review.pr.forms;
        let form = forms.iter().find(|f| f.top == top && f.branch == branch);
        let Some(form) = form else {
            let (top, branch) = (top.clone(), branch.clone());
            return Some(
                line.child(
                    h_flex().child(
                        Button::new("pr-new")
                            .small()
                            .label("Create pull request")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let title = match subjects.as_slice() {
                                    [one] => one.clone(),
                                    _ => readable(&branch),
                                };
                                let said: Vec<_> =
                                    subjects.iter().map(|s| format!("- {s}")).collect();
                                let title =
                                    cx.new(|cx| InputState::new(window, cx).default_value(title));
                                let body = cx.new(|cx| {
                                    TextareaState::new(window, cx)
                                        .auto_grow(3, 8)
                                        .default_value(said.join("\n"))
                                });
                                this.files_view.review.pr.forms.push(Form {
                                    top: top.clone(),
                                    branch: branch.clone(),
                                    title,
                                    body,
                                    draft: false,
                                    failed: None,
                                });
                                cx.notify();
                            })),
                    ),
                ),
            );
        };
        let (title, body, draft) = (form.title.clone(), form.body.clone(), form.draft);
        let failed = form.failed.clone();
        let (at, gone) = ((top.clone(), branch.clone()), (top.clone(), branch.clone()));
        Some(
            line.child(div().text_color(ink.mute).child(format!("into {base}")))
                .child(Input::new(&title).small().aria_label("Title"))
                .child(Textarea::new(&body).aria_label("Description"))
                .children(failed.map(|said| {
                    div()
                        .id("pr-failed")
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .font_family(ink.mono.clone())
                        .text_size(ink.size(12.))
                        .text_color(ink.del)
                        .child(said)
                }))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .relative()
                                .child(
                                    Checkbox::new("pr-draft")
                                        .label("Draft")
                                        .checked(draft)
                                        .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                            let mut forms =
                                                this.files_view.review.pr.forms.iter_mut();
                                            if let Some(f) =
                                                forms.find(|f| f.top == at.0 && f.branch == at.1)
                                            {
                                                f.draft = *on;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .when(!draft, |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .size_4()
                                            .border_1()
                                            .rounded(px(4.))
                                            .border_color(ink.mute),
                                    )
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("pr-cancel")
                                .ghost()
                                .small()
                                .label("Cancel")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.files_view
                                        .review
                                        .pr
                                        .forms
                                        .retain(|f| f.top != gone.0 || f.branch != gone.1);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("pr-create")
                                .primary()
                                .small()
                                .label("Create")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let heading = title.read(cx).value().trim().to_string();
                                    if heading.is_empty() {
                                        return complain("Write a title first.".into(), window, cx);
                                    }
                                    let said = body.read(cx).value().to_string();
                                    let job = Job::Create(heading, said, base.clone(), draft);
                                    let (top, branch) = (top.clone(), branch.clone());
                                    this.pr_job(top, branch, remote.clone(), job, window, cx)
                                })),
                        ),
                ),
        )
    }
}

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::run::{Trouble, run};
use crate::text::{line, quote};

#[derive(Serialize, Deserialize)]
pub struct Pull {
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub everyone: bool,
    pub seen: Seen,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Seen {
    pub broken: Vec<String>,
    pub green: Option<String>,
    pub told_green: Option<String>,
    pub clean: Option<bool>,
    pub said: Vec<String>,
    pub others: usize,
}

pub struct Now {
    pub title: String,
    pub state: String,
    head: String,
    clean: Option<bool>,
    broken: BTreeMap<String, String>,
    running: bool,
    checks: usize,
    said: Vec<Post>,
}

struct Post {
    id: String,
    told: String,
    text: String,
    trusted: bool,
}

pub fn names_one(what: &str) -> bool {
    Regex::new(
        r"^(pr|#?\d+|[\w.-]+/[\w.-]+#\d+|https://[\w.-]+/[\w.-]+/[\w.-]+/pull/\d+([/?#].*)?)$",
    )
    .unwrap()
    .is_match(what)
}

fn api(host: &str, path: &str) -> Result<Value, Trouble> {
    let said = run(Command::new("gh").args(["api", "--hostname", host, path]))?;
    serde_json::from_str(&said).map_err(|_| "GitHub's answer could not be read".into())
}

fn every(host: &str, path: &str, key: Option<&str>) -> Result<Vec<Value>, Trouble> {
    let join = if path.contains('?') { '&' } else { '?' };
    let mut out = Vec::new();
    for page in 1..=10 {
        let mut said = api(host, &format!("{path}{join}per_page=100&page={page}"))?;
        let rows = match key {
            Some(key) => said[key].take(),
            None => said,
        };
        let Value::Array(rows) = rows else {
            return Err("GitHub's answer could not be read".into());
        };
        let last = rows.len() < 100;
        out.extend(rows);
        if last {
            break;
        }
    }
    Ok(out)
}

impl Pull {
    pub fn find(what: &str, cwd: &Path, everyone: bool) -> Result<Self, Trouble> {
        let short = Regex::new(r"^([\w.-]+/[\w.-]+)#(\d+)$").unwrap();
        let url = if let Some(short) = short.captures(what) {
            format!("https://github.com/{}/pull/{}", &short[1], &short[2])
        } else if what.starts_with("https://") {
            what.to_string()
        } else {
            let mut ask = Command::new("gh");
            ask.args(["pr", "view", "--json", "url"]);
            if what != "pr" {
                ask.arg(what.trim_start_matches('#'));
            }
            if cwd.is_dir() {
                ask.current_dir(cwd);
            }
            let said: Value = serde_json::from_str(&run(&mut ask)?).unwrap_or_default();
            said["url"].as_str().unwrap_or("").to_string()
        };
        let found = Regex::new(r"^https://([\w.-]+)/([\w.-]+/[\w.-]+)/pull/(\d+)")
            .unwrap()
            .captures(&url)
            .ok_or("that is not a pull request")?;
        Ok(Self {
            host: found[1].into(),
            repo: found[2].into(),
            number: found[3].parse().map_err(|_| "that is not a pull request")?,
            everyone,
            seen: Seen::default(),
        })
    }

    pub fn url(&self) -> String {
        format!("https://{}/{}/pull/{}", self.host, self.repo, self.number)
    }

    pub fn name(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }

    pub fn look(&self, since: Option<&str>) -> Result<Now, Trouble> {
        let (host, repo, number) = (self.host.as_str(), &self.repo, self.number);
        let text = |value: &Value| value.as_str().unwrap_or("").to_string();
        let pull = api(host, &format!("repos/{repo}/pulls/{number}"))?;
        let head = pull["head"]["sha"]
            .as_str()
            .ok_or("GitHub's answer could not be read")?;
        let state = match pull["merged"].as_bool() {
            Some(true) => "merged".into(),
            _ => text(&pull["state"]),
        };
        let mut now = Now {
            title: line(&text(&pull["title"]), 200),
            head: head.into(),
            clean: pull["mergeable"].as_bool(),
            broken: BTreeMap::new(),
            running: false,
            checks: 0,
            said: Vec::new(),
            state,
        };
        if now.state != "open" {
            return Ok(now);
        }
        let commit = format!("repos/{repo}/commits/{head}");
        let statuses = api(host, &format!("{commit}/status"))?;
        let checks = every(host, &format!("{commit}/check-runs"), Some("check_runs"))?;
        let checks = checks
            .iter()
            .map(|c| (&c["name"], &c["id"], &c["conclusion"], &c["html_url"]))
            .chain(
                statuses["statuses"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| (&s["context"], &s["id"], &s["state"], &s["target_url"])),
            );
        for (name, id, result, url) in checks {
            now.checks += 1;
            match result.as_str() {
                None | Some("pending") => now.running = true,
                Some(
                    bad @ ("failure" | "timed_out" | "startup_failure" | "action_required"
                    | "error"),
                ) => {
                    let (name, bad) = (line(&text(name), 200), bad.replace('_', " "));
                    let told = format!("{name} ({bad}) {}", text(url));
                    now.broken.insert(id.to_string(), told.trim_end().into());
                }
                Some(_) => {}
            }
        }
        let me = text(&api(host, "user")?["login"]);
        let since = since.map_or(String::new(), |since| format!("?since={since}"));
        let posts = [
            ("review", format!("repos/{repo}/pulls/{number}/reviews")),
            (
                "line",
                format!("repos/{repo}/pulls/{number}/comments{since}"),
            ),
            (
                "comment",
                format!("repos/{repo}/issues/{number}/comments{since}"),
            ),
        ];
        for (kind, path) in posts {
            for post in every(host, &path, None)? {
                let (state, body) = (text(&post["state"]), text(&post["body"]));
                if state == "PENDING" || kind == "review" && body.is_empty() && state == "COMMENTED"
                {
                    continue;
                }
                let who = post["user"]["login"].as_str().unwrap_or("someone");
                if who == me {
                    continue;
                }
                let did = match (kind, state.as_str()) {
                    ("review", "APPROVED") => "approved it".into(),
                    ("review", "CHANGES_REQUESTED") => "asked for changes".into(),
                    ("review", "DISMISSED") => "had a review dismissed".into(),
                    ("review", _) => "reviewed it".into(),
                    ("line", _) => {
                        let row = post["line"]
                            .as_u64()
                            .map_or("?".into(), |row| row.to_string());
                        format!("commented on {}:{row}", line(&text(&post["path"]), 200))
                    }
                    _ => "commented".to_string(),
                };
                now.said.push(Post {
                    id: format!("{kind}{}", post["id"]),
                    told: format!("{} {did}: {}", line(who, 200), text(&post["html_url"])),
                    text: body,
                    trusted: matches!(
                        post["author_association"].as_str(),
                        Some("OWNER" | "MEMBER" | "COLLABORATOR")
                    ),
                });
            }
        }
        Ok(now)
    }

    pub fn start(&mut self, now: &Now) -> Vec<String> {
        let passed = now.checks > 0 && !now.running && now.broken.is_empty();
        self.seen = Seen {
            broken: now.broken.keys().cloned().collect(),
            told_green: passed.then(|| now.head.clone()),
            clean: now.clean,
            said: now.said.iter().map(|post| post.id.clone()).collect(),
            ..Seen::default()
        };
        let mut out = Vec::new();
        if !now.broken.is_empty() {
            let rows = list(now.broken.values());
            out.push(format!(
                "Failing already, so there is no wake for these:\n{rows}"
            ));
        } else if passed {
            out.push("All its checks have passed.".into());
        }
        if now.clean == Some(false) {
            out.push("It has conflicts already.".into());
        }
        if ["GH_TOKEN", "GITHUB_TOKEN"]
            .iter()
            .any(|key| std::env::var_os(key).is_some())
        {
            out.push(
                "This chat reaches GitHub with a token from its environment, which a background \
                 service may not have. If looks start to fail, run `gh auth login`."
                    .into(),
            );
        }
        out
    }

    pub fn news(&self, now: &Now) -> (Vec<String>, Seen) {
        let (seen, mut keep, mut out) = (&self.seen, self.seen.clone(), Vec::new());
        if now.state != "open" {
            return (vec![format!("It was {}.", now.state)], keep);
        }
        let fresh = now
            .broken
            .iter()
            .filter(|(id, _)| !seen.broken.contains(id));
        let fresh: Vec<_> = fresh.map(|(_, told)| told).take(20).collect();
        if !fresh.is_empty() {
            out.push(format!("Checks that failed:\n{}", list(fresh)));
        }
        keep.broken = now.broken.keys().cloned().collect();
        let passed = now.checks > 0 && !now.running && now.broken.is_empty();
        let green = passed.then(|| now.head.clone());
        if passed && seen.green == green && seen.told_green != green {
            let commit: String = now.head.chars().take(8).collect();
            out.push(format!("All checks passed on {commit}."));
            keep.told_green = green.clone();
        }
        keep.green = green;
        if let Some(clean) = now.clean {
            if !clean && seen.clean == Some(true) {
                out.push("It no longer merges cleanly: there are conflicts.".into());
            }
            keep.clean = Some(clean);
        }
        for post in now.said.iter().filter(|post| !seen.said.contains(&post.id)) {
            keep.said.push(post.id.clone());
            if post.trusted || self.everyone {
                let text = quote(&post.text, 1200);
                out.push(format!("{}\n{text}", post.told).trim_end().into());
            } else {
                keep.others += 1;
            }
        }
        if !out.is_empty() && keep.others > 0 {
            out.push(format!(
                "Also {} new from people or bots who can't write to the repository. Their text is \
                 left out on purpose.",
                keep.others
            ));
            keep.others = 0;
        }
        keep.said.drain(..keep.said.len().saturating_sub(2000));
        (out, keep)
    }
}

fn list<'a>(rows: impl IntoIterator<Item = &'a String>) -> String {
    let rows: Vec<_> = rows.into_iter().map(|row| format!("- {row}")).collect();
    rows.join("\n")
}

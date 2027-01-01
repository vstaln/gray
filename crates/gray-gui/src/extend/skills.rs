use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::chat::model::text_of;
use crate::config::actions::texts;
use crate::config::prefs::gray_home;
use crate::extend::plugins::{CATALOG, Details, Offer};

pub const KIND: &str = "skill:";
const ORIGIN: &str = ".origin";

fn home() -> PathBuf {
    gray_home().join("skills")
}

fn all() -> impl Iterator<Item = (&'static String, &'static Value)> {
    CATALOG["skills"].as_object().into_iter().flatten()
}

pub fn offers() -> Vec<Offer> {
    all()
        .map(|(id, skill)| {
            let [title, summary, maker] = ["title", "summary", "maker"].map(|k| text_of(skill, k));
            Offer {
                name: format!("{KIND}{id}"),
                words: format!("{id} {title} {summary} {maker}").to_lowercase(),
                category: text_of(skill, "category"),
                made: Some(format!("By {maker}")),
                trusted: true,
                owned: home().join(id).join("SKILL.md").is_file(),
                title,
                summary,
            }
        })
        .collect()
}

pub fn details(name: &str) -> Option<Details> {
    let id = name.strip_prefix(KIND)?;
    let skill = &CATALOG["skills"][id];
    let [repo, commit, path] = ["repo", "commit", "path"].map(|k| text_of(skill, k));
    Some(Details {
        name: name.to_string(),
        version: String::new(),
        maker: Some(text_of(skill, "maker")),
        checked: None,
        license: text_of(skill, "license"),
        when: String::new(),
        source: Some(format!("https://github.com/{repo}/tree/{commit}/{path}")),
        needs: texts(&skill["needs"]),
        commands: vec![format!("/skills {id}")],
        parts: Vec::new(),
    })
}

pub fn removable(name: &str) -> bool {
    let id = name.strip_prefix(KIND);
    id.is_some_and(|id| home().join(id).join(ORIGIN).is_file())
}

pub fn change(verb: &str, id: &str) -> Result<(), String> {
    let skill = &CATALOG["skills"][id];
    if skill.is_null() {
        return Err(format!("There is no skill called {id}"));
    }
    let title = text_of(skill, "title");
    let to = home().join(id);
    let said = |e: std::io::Error| format!("{title}: {e}");
    if verb == "remove" {
        return match to.join(ORIGIN).is_file() {
            true => fs::remove_dir_all(&to).map_err(said),
            false => Err(format!("{title} was not installed from here")),
        };
    }
    if to.exists() {
        return Err(format!("{title}: you already have a skill called {id}"));
    }
    let staging = home().join(format!(".{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(said)?;
    let done = fetch(skill, &staging).and_then(|from| {
        let origin = format!("{} {}\n", text_of(skill, "repo"), text_of(skill, "commit"));
        fs::write(from.join(ORIGIN), origin)?;
        fs::rename(&from, &to)
    });
    let _ = fs::remove_dir_all(&staging);
    done.map_err(said)
}

fn fetch(skill: &Value, staging: &Path) -> std::io::Result<PathBuf> {
    let [repo, commit, path] = ["repo", "commit", "path"].map(|k| text_of(skill, k));
    let url = format!("https://github.com/{repo}");
    let steps: [&[&str]; 3] = [
        &["init", "-q", "--template="],
        &["fetch", "-q", "--depth=1", &url, &commit],
        &["checkout", "-q", "FETCH_HEAD", "--", &path],
    ];
    for step in steps {
        let out = crate::command("git")
            .arg("-C")
            .arg(staging)
            .args([
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.symlinks=false",
                "-c",
                "gc.auto=0",
            ])
            .args(step)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let last = said.lines().last().unwrap_or("git did not finish");
            return Err(std::io::Error::other(last.to_string()));
        }
    }
    let from = staging.join(path);
    match from.join("SKILL.md").is_file() {
        true => Ok(from),
        false => Err(std::io::Error::other("it holds no SKILL.md")),
    }
}

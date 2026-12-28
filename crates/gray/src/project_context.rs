use std::path::{Path, PathBuf};

const PROJECT_RULES_NAMES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

const SHARED_FILES_MAX: usize = 100;

pub(crate) const PROJECT_RULES_MAX_CHARS: usize = 32_768;

pub fn project_rules_files(cwd: &Path) -> Vec<PathBuf> {
    let gray_home = crate::setup::gray_home()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    let mut files: Vec<PathBuf> = cwd
        .ancestors()
        .filter(|d| gray_home.is_none() || d.canonicalize().ok() != gray_home)
        .filter_map(|d| {
            PROJECT_RULES_NAMES
                .iter()
                .map(|name| d.join(name))
                .find(|candidate| candidate.is_file())
        })
        .collect();
    if let Some(global) = gray_core::paths::user_home()
        .map(|h| h.join(".claude").join("CLAUDE.md"))
        .filter(|p| p.is_file())
    {
        files.push(global);
    }
    files.reverse();
    if let Some(custom) = gray_core::paths::gray_home()
        .map(|h| h.join("prompt").join("custom.md"))
        .filter(|p| p.is_file())
    {
        files.insert(0, custom);
    }
    let legacy = cwd.join(".gray-prompt.md");
    if legacy.is_file() {
        files.push(legacy);
    }
    files
}

pub fn project_rules_label(cwd: &Path) -> Option<String> {
    let home = gray_core::paths::user_home();
    let names: Vec<String> = project_rules_files(cwd)
        .iter()
        .map(|p| {
            home.as_deref()
                .and_then(|h| gray_core::paths::tilde(p, h))
                .unwrap_or_else(|| p.display().to_string())
        })
        .collect();
    (!names.is_empty()).then(|| names.join(" · "))
}

fn rules_block(path: &Path) -> Option<String> {
    let body = gray_core::paths::read_text(path).ok()?;
    let mut body = strip_rationale_comments(body.trim());
    if body.trim().is_empty() {
        return None;
    }
    if let Some((cut, _)) = body.char_indices().nth(PROJECT_RULES_MAX_CHARS) {
        body.truncate(cut);
        body.push_str(&format!(
            "\n…[truncated — read {} for the full file]",
            path.display()
        ));
    }
    Some(format!(
        "<project_context source=\"{}\">\n{body}\n</project_context>",
        path.display()
    ))
}

fn main_checkout(cwd: &Path) -> Option<PathBuf> {
    let root = cwd.ancestors().find(|d| d.join(".git").exists())?;
    let said = std::fs::read_to_string(root.join(".git")).ok()?;
    let inside = root.join(said.strip_prefix("gitdir:")?.trim());
    let around = inside.parent()?;
    let main = around
        .ends_with(".git/worktrees")
        .then(|| around.ancestors().nth(2))??;
    Some(main.join(cwd.strip_prefix(root).ok()?))
}

fn extra_folders(cwd: &Path) -> Vec<PathBuf> {
    let saved = crate::setup::gray_home()
        .ok()
        .and_then(|home| std::fs::read(home.join("projects.json")).ok())
        .and_then(|b| {
            serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&b).ok()
        });
    let Some(saved) = saved else {
        return Vec::new();
    };
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let listed = |at: &Path| {
        let found = saved
            .iter()
            .find(|(key, _)| real(Path::new(key)) == real(at))?;
        found.1.as_array()
    };
    listed(cwd)
        .or_else(|| listed(&main_checkout(cwd)?))
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .collect()
}

fn shared_files(cwd: &Path) -> Option<String> {
    let real = |p: &Path| p.canonicalize().ok();
    let shelf = real(&crate::setup::gray_home().ok()?.join("projects"))?;
    let cwd = real(cwd)?;
    if cwd.parent() != Some(shelf.as_path()) {
        return None;
    }
    let mut names: Vec<String> = std::fs::read_dir(&cwd)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.') && !PROJECT_RULES_NAMES.contains(&n.as_str()))
        .collect();
    if names.is_empty() {
        return None;
    }
    names.sort();
    let more = names.len().saturating_sub(SHARED_FILES_MAX);
    names.truncate(SHARED_FILES_MAX);
    if more > 0 {
        names.push(format!("…and {more} more"));
    }
    Some(format!(
        "Files shared with every chat in this project, in {}. Read the ones that matter to the request:\n{}",
        cwd.display(),
        names.join("\n")
    ))
}

pub fn project_context_block(cwd: &Path) -> Option<String> {
    let files = project_rules_files(cwd);
    let mut blocks: Vec<String> = files.iter().filter_map(|p| rules_block(p)).collect();
    blocks.extend(shared_files(cwd));
    let extras = extra_folders(cwd);
    if !extras.is_empty() {
        let names: Vec<String> = extras.iter().map(|p| p.display().to_string()).collect();
        blocks.push(format!(
            "These folders are also part of this project:\n{}",
            names.join("\n")
        ));
        let own = extras.iter().filter_map(|dir| {
            PROJECT_RULES_NAMES
                .iter()
                .map(|name| dir.join(name))
                .find(|candidate| candidate.is_file())
        });
        blocks.extend(
            own.filter(|p| !files.contains(p))
                .filter_map(|p| rules_block(&p)),
        );
    }
    if blocks.is_empty() {
        return None;
    }
    Some(format!(
        "Project rules, outermost directory first; they outrank general defaults and a nearer file outranks a farther one. The files also have `# r1: ...` rationale lines, stripped here; keep them when editing.\n\n{}",
        blocks.join("\n\n")
    ))
}

fn is_rationale_comment(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('#') else {
        return false;
    };
    let Some(rest) = rest.trim_start().strip_prefix('r') else {
        return false;
    };
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && rest[digits..].trim_start().starts_with(':')
}

pub(crate) fn strip_rationale_comments(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut stripped = false;
    for line in body.lines() {
        if is_rationale_comment(line) {
            stripped = true;
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    if stripped { out } else { body.to_string() }
}

pub struct ProjectContextPlugin;

#[async_trait::async_trait]
impl gray_plugin::Plugin for ProjectContextPlugin {
    fn manifest(&self) -> gray_plugin::Manifest {
        gray_plugin::Manifest {
            name: "project-context".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            tools: vec![],
            ..Default::default()
        }
    }

    fn tools(&self) -> Vec<std::sync::Arc<dyn gray_core::agent::Tool>> {
        vec![]
    }

    async fn prompt_context(&self, cwd: &str) -> Option<String> {
        project_context_block(Path::new(cwd))
    }

    fn is_global(&self) -> bool {
        true
    }
}

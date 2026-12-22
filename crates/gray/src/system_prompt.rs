use std::path::Path;

pub fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start + 4..].find("-->") {
            Some(end) => rest = &rest[start + 4 + end + 3..],
            None => return out.trim_end().to_string(),
        }
    }
    out.push_str(rest);
    out.trim_end().to_string()
}

pub fn build_system_prompt(custom_prompt: Option<String>) -> String {
    strip_comments(custom_prompt.as_deref().unwrap_or_default())
        .trim_start()
        .to_string()
}

pub(crate) fn git_field(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["-C"])
        .arg(cwd)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn session_card(cwd: &Path) -> String {
    let mut card = format!("Working directory: {}", cwd.display());
    if let Some(root) = git_field(cwd, &["rev-parse", "--show-toplevel"]) {
        card.push_str(&format!("\nRepo: {root}"));
        if let Some(branch) = git_field(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]) {
            card.push_str(&format!("  Branch: {branch}"));
        }
    }
    card
}

pub fn identity_block(model_label: &str, model_id: &str, provider: &str) -> String {
    let mut lines = Vec::new();
    if !model_id.is_empty() {
        lines.push(if model_label.is_empty() || model_label == model_id {
            format!("Model: {model_id}")
        } else {
            format!("Model: {model_label} ({model_id})")
        });
    }
    if !provider.is_empty() {
        lines.push(format!("Provider: {provider}"));
    }
    lines.join("\n")
}

pub fn plugins_block(
    manifests: &[gray_plugin::Manifest],
    cli: &std::collections::BTreeSet<String>,
) -> String {
    let names: Vec<&str> = manifests
        .iter()
        .filter(|m| m.tools.is_empty())
        .map(|m| m.name.as_str())
        .filter(|n| cli.contains(*n))
        .collect();
    if names.is_empty() {
        return String::new();
    }
    format!(
        "Plugin CLIs (run from bash; `gray <name> --help` prints usage): {}",
        names.join(", ")
    )
}

const LEAN_GUIDANCE: &str = "\
Treat a request that could be either a question or a task as a task, and keep going until it is fully resolved; don't give up early or guess at an answer you could check. When you have enough information to act, act: don't re-derive facts already established, re-read a file you just edited, or survey options you won't pursue. Verify by running the change the way it will be used, sized to the change: a check that runs in seconds beats a long sweep, and a check that has passed doesn't need re-running at a larger scale. Once it passes, report briefly and stop.

Before writing new code, check whether the codebase, the standard library, the platform or an installed dependency already does it, and use that. Build what was asked, once: no alternative versions, interfaces with a single implementation, settings for values that never change, or dependencies the task doesn't need. Touch as few files as the change allows. When fixing a bug, find every caller of the code you're changing and fix it where they all pass through. Keep input validation, error handling that prevents data loss, and security checks, even when they cost lines.

Trust the facts in the task and its files (dates, versions, paths, data) over your own assumptions. Before you finish, re-read the request and check every explicit requirement: names, formats, paths, and each \"must\".";

pub const CHECKED_EDIT: &str = "- Edit a file, several changes at once, failing loudly when the old text is not there exactly once:
python3 - <<'EOF'
p = 'path'
s = open(p).read()
for old, new in [('old text', 'new text')]:
    assert s.count(old) == 1, (s.count(old), old)
    s = s.replace(old, new)
open(p, 'w').write(s)
EOF
- Without python3: sed -i 's/old/new/' path, then print the changed lines, because sed says nothing when it matches nothing";

const TOOL_BATCHING_GUIDANCE: &str = "\
Calls made in one turn cost one round, so batch independent calls (several reads, build \
and tests); chain across turns only when a call needs an earlier result.";

pub fn harness_facts(cache_ttl: Option<std::time::Duration>) -> String {
    let mut out = format!("{LEAN_GUIDANCE}\n\n{CHECKED_EDIT}\n\n{TOOL_BATCHING_GUIDANCE}");
    if let Some(ttl) = cache_ttl.filter(|t| *t <= std::time::Duration::from_secs(20 * 60)) {
        let mins = ttl.as_secs().div_ceil(60).max(1);
        out.push_str(&format!(
            " This provider's prompt cache expires about {mins} minute{s} after the last \
             upstream request; a tool call that blocks longer than that re-bills the \
             whole conversation, so prefer backgrounding commands expected to run past it.",
            s = if mins == 1 { "" } else { "s" }
        ));
    }
    out
}

pub fn commit_attribution(model_id: &str) -> String {
    format!(
        "When you write a git commit message, end it with a blank line followed by \
         `Co-Authored-By: gray ({model_id}) <noreply@gray.alignment.id>`."
    )
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gray_core::agent::{Tool, ToolContext, ToolOutput, hosted_shell};
use gray_core::message::ToolDef;
use gray_core::tool_out::inline_bytes;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

#[cfg(unix)]
use crate::shell::contract::EXIT_STDIO_GRACE_MS;
use crate::shell::contract::{
    BARE_TIMEOUT_SECS, DEFAULT_TIMEOUT_SECS, DETACHED_DRAIN_TIMEOUT, MAX_TIMEOUT_SECS,
    PUMP_DRAIN_TIMEOUT, PumpSummary, SLEEP_SLACK_SECS, TERM_KILL_GRACE, VIEW_BUDGET_LINES, View,
};
use crate::shell::exit::exit_report;
use crate::shell::fence::fence;
use crate::shell::kill::{stop_foreground, term_then_kill};
use crate::shell::pump::{MemView, Pump, now_grindmill};
use crate::shell::spawn::{PluginEnv, spawn};
use crate::shell::view::{
    format_elapsed, header, middle_out, resume_hint, squeeze as squeeze_view,
};
use crate::view::Attached;

const READ_CHUNK: u64 = 16 * 1024;

const READ_BYTE_CHUNK: u64 = 10000;
const DISK_VIEW_MAX_BYTES: u64 = 1024 * 1024;
const SLOW_COMMAND: Duration = Duration::from_secs(30);
use crate::{fail, get_opt_u64, get_str, resolve_path};

mod jobs;

impl BashTool {
    pub fn wait_any_job_fut(
        &self,
        ctx: &ToolContext,
        timeout: Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> {
        let jobs = self.jobs.clone();
        let ctx = ctx.clone();
        Box::pin(async move { jobs.wait_any(&ctx, timeout).await })
    }

    pub fn has_unfinished_jobs(&self, ctx: &ToolContext) -> bool {
        self.jobs.has_unfinished(ctx)
    }

    pub fn running_jobs(&self, ctx: &ToolContext) -> Vec<gray_core::agent::BackgroundJob> {
        self.jobs.running(ctx)
    }

    pub fn running_jobs_note(&self, ctx: &ToolContext) -> Option<String> {
        self.jobs.footer(ctx, &self.jobs.live_ids(ctx))
    }

    pub fn cancel_job(&self, ctx: &ToolContext, id: &str) -> bool {
        self.jobs.cancel_running(ctx, id)
    }

    pub fn has_foreground(&self) -> bool {
        self.foreground.is_running()
    }

    pub fn background_foreground(&self) -> bool {
        let any = self.foreground.is_running();
        self.foreground.detach_all();
        any
    }
}

#[derive(Default)]
pub struct BashTool {
    jobs: std::sync::Arc<jobs::Jobs>,

    foreground: jobs::Foreground,

    cwd: Mutex<BTreeMap<String, (PathBuf, PathBuf)>>,

    plugin_env: std::sync::RwLock<PluginEnv>,
}

impl BashTool {
    /// Environment contributed by enabled plugins (`shell_env` manifests).
    pub fn with_plugin_env(self, env: PluginEnv) -> Self {
        *self.plugin_env.write().unwrap_or_else(|e| e.into_inner()) = env;
        self
    }

    pub fn replace_plugin_env(&self, env: PluginEnv) {
        self.plugin_env
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .replace_plugins(env);
    }

    pub fn add_host_env(&self, vars: Vec<(String, String)>, path_prepend: Vec<PathBuf>) {
        self.plugin_env
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .add_host(vars, path_prepend);
    }

    fn session_cwd(&self, ctx: &ToolContext) -> PathBuf {
        if hosted_shell().is_some() {
            return ctx.cwd.clone();
        }
        let key = session_key(ctx);
        let cell = self.cwd.lock().unwrap_or_else(|e| e.into_inner());
        cell.get(&key)
            .filter(|(base, _)| *base == ctx.cwd)
            .map(|(_, current)| current)
            .filter(|p| p.is_dir())
            .cloned()
            .unwrap_or_else(|| ctx.cwd.clone())
    }

    fn reported_cwd(&self, ctx: &ToolContext, report: &Path, persist: bool) -> Option<PathBuf> {
        let reported = std::fs::read_to_string(report)
            .ok()
            .map(PathBuf::from)
            .filter(|p| p.is_dir());
        let _ = std::fs::remove_file(report);
        if let Some(shell) = hosted_shell() {
            shell.lock().unwrap_or_else(|e| e.into_inner()).folder = reported.clone();
        } else if persist && let Some(dir) = &reported {
            self.cwd
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(session_key(ctx), (ctx.cwd.clone(), dir.clone()));
        }
        reported
    }
}

impl BashTool {
    fn claim_trailing_image(
        &self,
        cwd: &Path,
        tail: &str,
        always: bool,
        earlier: ToolOutput,
    ) -> ToolOutput {
        let running = earlier
            .content
            .lines()
            .any(|l| l.starts_with("still running \u{b7} job "));
        let succeeded = !running
            && (always || !earlier.is_error)
            && earlier
                .content
                .lines()
                .take_while(|l| !l.starts_with("<untrusted-output>"))
                .all(|l| always || !l.starts_with("exit ") || l.starts_with("exit 0 ("));
        if !succeeded {
            let why = if running {
                "earlier command is still running"
            } else {
                "earlier command did not succeed"
            };
            let mut out = earlier;
            out.content
                .push_str(&format!("\n[not run: `{}` ({why})]", tail.trim()));
            return out;
        }
        match claim_images(&image_paths(tail).unwrap_or_default(), cwd) {
            Ok(mut shown) => {
                if earlier.content.trim() != "no output" {
                    shown.content.push_str("\n\n");
                    shown.content.push_str(&earlier.content);
                }
                shown
            }
            Err(why) => {
                let mut out = earlier;
                out.content
                    .push_str(&format!("\n[not run: `{}` ({why})]", tail.trim()));
                out.is_error = true;
                out
            }
        }
    }
}

#[async_trait]
impl Tool for BashTool {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn def(&self) -> ToolDef {
        tool_def(jobs_enabled())
    }

    fn drain_notifications(&self, ctx: &ToolContext) -> Vec<String> {
        self.jobs.notifications(ctx)
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let ignored = ignored_arguments(&args);
        let millis = args
            .get("timeout")
            .and_then(Value::as_u64)
            .filter(|n| in_milliseconds(*n));
        let mut out = self.run(ctx, args).await;
        if let Some(n) = millis {
            out.content.push_str(&format!(
                "\n[timeout {n} was read as milliseconds: {}s]",
                timeout_seconds(n)
            ));
        }
        if let Some(names) = ignored.filter(|_| !out.content.contains("unsupported argument '")) {
            out.content
                .push_str(&format!("\n[ignored unknown arguments: {names}]"));
        }
        out
    }
}

fn accepted_arguments() -> String {
    format!(
        "Accepted: `command` (string, required), `timeout` (integer seconds, 1 to {MAX_TIMEOUT_SECS})"
    )
}

fn in_milliseconds(timeout: u64) -> bool {
    timeout > MAX_TIMEOUT_SECS && timeout.is_multiple_of(1000)
}

fn timeout_seconds(timeout: u64) -> u64 {
    let secs = if in_milliseconds(timeout) {
        timeout / 1000
    } else {
        timeout
    };
    secs.min(MAX_TIMEOUT_SECS)
}

fn ignored_arguments(args: &Value) -> Option<String> {
    let names: Vec<String> = args
        .as_object()?
        .keys()
        .filter(|k| !matches!(k.as_str(), "command" | "timeout" | "description"))
        .map(|k| format!("`{k}`"))
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

fn bad_arguments(why: &str) -> ToolOutput {
    fail(format!("{why}. {}", accepted_arguments()))
}

impl BashTool {
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        if !args.is_object() {
            return bad_arguments("bash arguments must be an object");
        }
        if let Some(obj) = args.as_object() {
            if let Some(key) = ["cwd", "workdir", "working_directory"]
                .into_iter()
                .find(|k| obj.contains_key(*k))
            {
                return bad_arguments(&format!(
                    "unsupported argument '{key}': use `cd DIR && ...` inside `command`"
                ));
            }
            if obj.get("run_in_background").and_then(Value::as_bool) == Some(true) {
                return bad_arguments(
                    "unsupported argument 'run_in_background': start detached processes in their own call with `nohup CMD > /tmp/name.log 2>&1 &`",
                );
            }
        }
        let command = match get_str(&args, "command") {
            Ok(c) if !c.trim().is_empty() => c,
            Ok(_) => return bad_arguments("command must be non-empty"),
            Err(e) => return bad_arguments(&e.content),
        };
        if let Some(out) = self.jobs.intercept_stop(ctx, &command).await {
            return out;
        }
        let explicit = match get_opt_u64(&args, "timeout") {
            Ok(Some(0)) => return bad_arguments("invalid argument 'timeout': must be at least 1"),
            Ok(v) => v.map(timeout_seconds),
            Err(e) => return bad_arguments(&e.content),
        };
        if ctx.cancel.is_cancelled() {
            return fail("command not started: cancelled".into());
        }
        let detach = jobs_enabled();
        let cwd = if detach {
            self.session_cwd(ctx)
        } else {
            ctx.cwd.clone()
        };
        let views = hosted_shell().is_none();
        if views && let Some(out) = image_command(&command, &cwd) {
            return out;
        }
        let (command, image_tail) = match split_image_tail(&command).filter(|_| views) {
            Some(split) => (
                split.prefix.to_string(),
                Some((split.tail.to_string(), split.always)),
            ),
            None => (command, None),
        };

        let default = if detach {
            DEFAULT_TIMEOUT_SECS
        } else {
            BARE_TIMEOUT_SECS
        };
        let secs = Some(explicit.unwrap_or_else(|| block_bound(&command, default)));

        let log_path = log_path(ctx);
        let start = Instant::now();

        let cwd_report =
            std::env::temp_dir().join(format!("gray-cwd-{}.txt", uuid::Uuid::new_v4()));
        let capture_ps = crate::shell::split::split_pipeline(command.trim_end()).len() > 1
            && crate::shell::spawn::pipestatus_shell();
        let ps_report = capture_ps
            .then(|| std::env::temp_dir().join(format!("gray-ps-{}", uuid::Uuid::new_v4())));
        let spawned = match spawn(
            &with_cwd_report(&command, capture_ps),
            &cwd,
            ctx.session_id.as_deref(),
            Some(&cwd_report),
            ps_report.as_deref(),
            Some(
                &self
                    .plugin_env
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            ),
        ) {
            Ok(s) => s,
            Err(e) => return fail(format!("failed to spawn shell: {e}")),
        };
        #[cfg(not(windows))]
        let guard = crate::shell::kill::GroupGuard::new(spawned.pgid);
        let out = run_command(
            command,
            log_path,
            secs,
            start,
            ctx.clone(),
            spawned,
            #[cfg(not(windows))]
            guard,
            detach.then_some((&*self.jobs, &self.foreground)),
            cwd_report.clone(),
            ps_report,
        )
        .await;

        let persist = detach && !gray_core::parallel::in_batch();
        let final_cwd = self.reported_cwd(ctx, &cwd_report, persist);
        if let Some((tail, always)) = image_tail {
            return self.claim_trailing_image(
                final_cwd.as_deref().unwrap_or(&cwd),
                &tail,
                always,
                out,
            );
        }
        out
    }
}

fn tool_def(jobs: bool) -> ToolDef {
    const VIEW: &str = "Long output keeps its start and end with the full log path on disk. To see an image, PDF, video or audio file, run `cat PATH` as the whole command: the file itself is shown to you, with no conversion needed.";
    if !jobs {
        let stopped = if cfg!(target_os = "linux") {
            "at `timeout` it is stopped; jobs it started with `&` keep running. Start background servers with `nohup CMD > /tmp/name.log 2>&1 &`."
        } else {
            "at `timeout` it is stopped with everything it started, so start background servers in their own call with `nohup CMD > /tmp/name.log 2>&1 &`."
        };
        return ToolDef::new(
            "bash",
            format!(
                "Run a non-interactive shell command (no `-i` flags). Calls in one reply run concurrently, so put dependent steps in one command or a later reply; never `sleep` to wait for another call. Each starts in the original directory. `timeout` is in seconds (default {BARE_TIMEOUT_SECS}, max {MAX_TIMEOUT_SECS}): run builds and tests in the foreground with a larger `timeout` if needed; {stopped} {VIEW}"
            ),
            json!({
                "type": "object",
                "required": ["command"],
                "properties": {
                    "command": {"type": "string"},
                    "timeout": {"type": "integer", "description": format!("Seconds (default {BARE_TIMEOUT_SECS}, max {MAX_TIMEOUT_SECS})")}
                }
            }),
        );
    }

    let default = DEFAULT_TIMEOUT_SECS;
    let live = if gray_core::agent::INTERACTIVE_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
        "The user watches the output live and long output is trimmed for you, so don't pipe a slow command through `tail` or `grep`. "
    } else {
        ""
    };
    ToolDef::new(
        "bash",
        format!(
            "Run a non-interactive shell command (no `-i` flags). Calls in one reply run concurrently from the same directory, so put dependent steps in one command or a later reply; never `sleep` to wait for another call. Only a single call persists `cd`. \
             {live}\
             `timeout` is in seconds (default {default}, max {MAX_TIMEOUT_SECS}); a command still running at `timeout` moves to the background; end your turn and you are woken when it finishes. Run a long job this way, with a short `timeout`, whenever you need its result. Use `nohup CMD > /tmp/name.log 2>&1 &`, in its own call, only for servers: nothing tells you when a detached command ends. {VIEW}"
        ),
        json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "command": {"type": "string"},
                "timeout": {"type": "integer", "description": format!("Seconds before backgrounding (default {default}, max {MAX_TIMEOUT_SECS})")}
            }
        }),
    )
}

fn block_bound(command: &str, default: u64) -> u64 {
    match leading_sleep(command) {
        Some(n) => default
            .max(n.saturating_add(SLEEP_SLACK_SECS))
            .min(MAX_TIMEOUT_SECS),
        None => default,
    }
}

fn skip_leading_cds(mut command: &str) -> &str {
    loop {
        let Some(after) = command.strip_prefix("cd") else {
            return command;
        };
        if !after.starts_with([' ', '\t']) {
            return command;
        }
        let after = after.trim_start_matches([' ', '\t']);
        let end = after
            .find([' ', '\t', ';', '\n', '&', '|'])
            .unwrap_or(after.len());
        if end == 0 || after[..end].contains(['$', '`', '(']) {
            return command;
        }
        let tail = after[end..].trim_start_matches([' ', '\t']);
        let next = if let Some(t) = tail.strip_prefix("&&") {
            t
        } else if let Some(t) = tail.strip_prefix(';').or_else(|| tail.strip_prefix('\n')) {
            t
        } else {
            return command;
        };
        command = next.trim_start();
    }
}

fn leading_sleep(command: &str) -> Option<u64> {
    let rest = skip_leading_cds(command.trim_start()).strip_prefix("sleep")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || matches!(c, 's' | 'm' | 'h')))
        .unwrap_or(rest.len());
    let (num, after) = rest.split_at(end);
    let after = after.trim_start_matches([' ', '\t']);
    let ends_sleep = after.is_empty()
        || after.starts_with(';')
        || after.starts_with('\n')
        || after.starts_with("&&")
        || after.starts_with("||");
    if !ends_sleep {
        return None;
    }
    let (digits, unit) = match num.as_bytes().last()? {
        b's' => (&num[..num.len() - 1], 1.0),
        b'm' => (&num[..num.len() - 1], 60.0),
        b'h' => (&num[..num.len() - 1], 3600.0),
        _ => (num, 1.0),
    };
    let secs: f64 = digits.parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then(|| (secs * unit).ceil().min(u64::MAX as f64) as u64)
}

fn with_cwd_report(command: &str, pipestatus: bool) -> String {
    #[cfg(windows)]
    let reported = "\"$(pwd -W)\"";
    #[cfg(not(windows))]
    let reported = "\"$PWD\"";
    let (capture, write) = if pipestatus {
        (
            " __gray_ps=\"${PIPESTATUS[*]-}\"",
            "printf '%s' \"$__gray_ps\" > \"$GRAY_PS_REPORT\" 2>/dev/null\n",
        )
    } else {
        ("", "")
    };
    let gap = if command.ends_with('\\') { "\n" } else { "" };
    format!(
        "{command}{gap}\n__gray_rc=$?{capture}\n{write}printf '%s' {reported} > \"$GRAY_CWD_REPORT\" 2>/dev/null\nexit $__gray_rc"
    )
}

fn read_pipestatus(path: Option<&std::path::Path>) -> Option<Vec<i32>> {
    let text = std::fs::read_to_string(path?).ok()?;
    let _ = std::fs::remove_file(path?);
    let stages: Vec<i32> = text
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    (!stages.is_empty()).then_some(stages)
}

fn jobs_enabled() -> bool {
    std::env::var_os("GRAY_NO_JOBS").is_none()
}

fn session_key(ctx: &ToolContext) -> String {
    ctx.session_id.clone().unwrap_or_default()
}

const MAX_IMAGE_CLAIM_PATHS: usize = 8;
const MAX_IMAGE_CLAIM_BYTES: usize = 20 * 1024 * 1024;

pub fn search_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => word.push(c),
                            '\n' => {}
                            c => {
                                word.push('\\');
                                word.push(c);
                            }
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => {
                in_word = true;
                match chars.next()? {
                    '\n' => {}
                    c => word.push(c),
                }
            }
            '|' | '&' | ';' | '<' | '>' | '$' | '`' | '(' | ')' => return None,
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Some(words)
}

fn image_paths(command: &str) -> Option<Vec<String>> {
    // Shell words, so the quoted `cat -- '/tmp/x.png'` form models emit
    // claims too; search_words already refuses pipes, redirects and `$`.
    let words = search_words(command)?;
    let (head, mut paths) = words.split_first()?;
    if head != "cat" {
        return None;
    }
    if paths.first().is_some_and(|p| p == "--") {
        paths = &paths[1..];
    }
    if paths.is_empty()
        || paths.iter().any(|p| {
            p.starts_with('-')
                || p.contains(['*', '?'])
                || !crate::images::is_viewable_extension(Path::new(p))
        })
    {
        return None;
    }
    Some(paths.to_vec())
}

pub struct ImageTail<'a> {
    pub prefix: &'a str,
    pub tail: &'a str,
    pub always: bool,
}

pub fn viewed_paths(command: &str) -> Option<Vec<String>> {
    image_paths(command).or_else(|| image_paths(split_image_tail(command)?.tail))
}

pub fn split_image_tail(command: &str) -> Option<ImageTail<'_>> {
    if command.contains(['\n', '\r', '#', '`', '$', '(', ')']) {
        return None;
    }
    let mut cut = None;
    let mut chars = command.char_indices().peekable();
    let mut quote: Option<char> = None;
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\\') => {
                chars.next();
            }
            (None, '\'' | '"') => quote = Some(c),
            (None, '&') if chars.peek().is_some_and(|&(_, n)| n == '&') => {
                chars.next();
                cut = Some((i, 2));
            }
            (None, ';') => cut = Some((i, 1)),
            _ => {}
        }
    }
    let (start, len) = cut?;
    let (prefix, tail) = (&command[..start], &command[start + len..]);
    (quote.is_none() && !prefix.trim().is_empty() && image_paths(tail).is_some()).then_some(
        ImageTail {
            prefix,
            tail,
            always: len == 1,
        },
    )
}

fn image_command(command: &str, cwd: &Path) -> Option<ToolOutput> {
    let shown = claim_images(&image_paths(command)?, cwd);
    Some(shown.unwrap_or_else(|why| fail(format!("nothing to view: {why}"))))
}

fn claim_images(paths: &[String], cwd: &Path) -> Result<ToolOutput, String> {
    let mut files: Vec<PathBuf> = Vec::with_capacity(paths.len());
    let mut failed: Vec<String> = Vec::new();
    for raw in paths {
        match resolve_bare_path(cwd, raw) {
            Some(full) => files.push(full),
            None => failed.push(format!("{raw}: no such file")),
        }
    }
    let total = files.len();
    let capped = total > MAX_IMAGE_CLAIM_PATHS;
    files.truncate(MAX_IMAGE_CLAIM_PATHS);
    let mut shown = Vec::with_capacity(files.len());
    let mut images = Vec::with_capacity(files.len());
    let mut media = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut bytes: usize = 0;
    for full in files {
        let part = match crate::view::attach(&full) {
            Ok(part) => part,
            Err(e) => {
                failed.push(e);
                continue;
            }
        };
        let size = match &part {
            Attached::Image(img, _) => img.data.len(),
            Attached::Media(m, _) => m.data.len(),
            Attached::Text(_, _) => 0,
        };
        if (!images.is_empty() || !media.is_empty()) && bytes + size > MAX_IMAGE_CLAIM_BYTES {
            failed.push(format!(
                "{}: skipped past the multi-image byte budget",
                full.display()
            ));
            break;
        }
        bytes += size;
        match part {
            Attached::Image(img, label) => {
                shown.push(label);
                images.push(img);
            }
            Attached::Media(m, label) => {
                shown.push(label);
                media.push(m);
            }
            Attached::Text(t, label) => {
                shown.push(label);
                texts.push(t);
            }
        }
    }
    if images.is_empty() && media.is_empty() && texts.is_empty() {
        return Err(failed.join("; "));
    }
    let mut content = format!("Shown: {}", shown.join(", "));
    if capped {
        content.push_str(&format!(
            " (showing first {MAX_IMAGE_CLAIM_PATHS} of {total} paths)"
        ));
    }
    for f in &failed {
        content.push_str(&format!("; skipped: {f}"));
    }
    for t in texts {
        content.push_str("\n\n");
        content.push_str(&t);
    }
    Ok(ToolOutput {
        content,
        is_error: false,
        images,
        media,
        usage: None,
        elapsed_ms: None,
    })
}

fn resolve_bare_path(cwd: &Path, raw: &str) -> Option<PathBuf> {
    let full = match gray_core::paths::expand_shell_path(raw) {
        Some(expanded) => resolve_path(cwd, &expanded.to_string_lossy()),
        None => resolve_path(cwd, raw),
    };
    full.is_file().then_some(full)
}

fn log_path(ctx: &ToolContext) -> PathBuf {
    let session = ctx.session_id.as_deref().unwrap_or("nosession");
    let safe: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    shell_dir()
        .join(safe)
        .join(format!("bash-{}.log", uuid::Uuid::new_v4().as_simple()))
}

async fn wait_or_pend(secs: Option<u64>, start: Instant) {
    match secs {
        Some(s) => {
            tokio::time::sleep_until(tokio::time::Instant::from_std(
                start + Duration::from_secs(s),
            ))
            .await
        }
        None => std::future::pending::<()>().await,
    }
}

struct Handoff {
    by_user: bool,
    spawned: crate::shell::contract::Spawned,
    #[cfg(not(windows))]
    guard: crate::shell::kill::GroupGuard,
    pump: tokio::task::JoinHandle<crate::shell::contract::PumpSummary>,
    #[cfg(unix)]
    last: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

enum Settled {
    Done(ToolOutput),

    Stalled(Box<Handoff>),
}

#[allow(clippy::too_many_arguments)]
async fn settle_command(
    command: &str,
    log_path: &std::path::Path,
    secs: Option<u64>,
    start: Instant,
    ctx: &ToolContext,
    mut spawned: crate::shell::contract::Spawned,
    #[cfg(not(windows))] mut guard: crate::shell::kill::GroupGuard,
    pump: tokio::task::JoinHandle<crate::shell::contract::PumpSummary>,
    foreground: Option<&jobs::ForegroundEntry<'_>>,
    track_group: bool,
    ps_report: Option<&std::path::Path>,
    #[cfg(unix)] last: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> Settled {
    #[cfg(windows)]
    let _ = track_group;
    #[cfg(not(windows))]
    let target = spawned.pgid;
    #[cfg(windows)]
    let target = &spawned.job;
    let child = &mut spawned.child;
    enum Cause {
        Exit,
        Timeout,
        Detach,
        Cancel,
    }
    let mut exited: Option<std::process::ExitStatus> = None;
    let cause = tokio::select! {
        biased;
        s = child.wait() => match s {
            Ok(st) => { exited = Some(st); Cause::Exit }
            Err(e) => {
                let _ = term_then_kill(target, TERM_KILL_GRACE).await;
                let _ = child.start_kill();
                abort_pump(pump).await;
                return Settled::Done(fail(format!("failed to wait for command: {e}")));
            }
        },
        _ = async {
            match foreground {
                Some(entry) => entry.detached().await,
                None => std::future::pending().await,
            }
        } => Cause::Detach,
        _ = ctx.cancel.cancelled() => Cause::Cancel,
        _ = wait_or_pend(secs, start) => {

            match child.try_wait() {
                Ok(Some(st)) => { exited = Some(st); Cause::Exit }
                _ => Cause::Timeout,
            }
        }
    };
    let by_user = matches!(cause, Cause::Detach);
    if by_user || foreground.is_some() && matches!(cause, Cause::Timeout) {
        return Settled::Stalled(Box::new(Handoff {
            by_user,
            spawned,
            #[cfg(not(windows))]
            guard,
            pump,
            #[cfg(unix)]
            last,
        }));
    }
    #[cfg(unix)]
    let mut detached_group = false;
    #[cfg(unix)]
    if matches!(cause, Cause::Exit) && (track_group || crate::shell::kill::group_alive(target)) {
        if track_group {
            let exited_ms = now_grindmill();
            loop {
                let quiet_ms = now_grindmill().saturating_sub(
                    last.load(std::sync::atomic::Ordering::Relaxed)
                        .max(exited_ms),
                );
                if pump.is_finished() || quiet_ms >= EXIT_STDIO_GRACE_MS {
                    break;
                }
                let cancelled = tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(20)) => false,
                    _ = ctx.cancel.cancelled() => true,
                };
                if cancelled {
                    let _ = term_then_kill(target, TERM_KILL_GRACE).await;
                    break;
                }
            }
            detached_group = crate::shell::kill::group_alive(target);
        } else {
            detached_group = true;
        }
    }
    #[cfg(not(unix))]
    let mut detached_group = false;

    let timed_out = matches!(cause, Cause::Timeout);
    let first_line: Option<String> = match cause {
        Cause::Exit => None,

        Cause::Timeout | Cause::Detach | Cause::Cancel => {
            let stop = async {
                if timed_out {
                    stop_foreground(target, TERM_KILL_GRACE).await
                } else {
                    term_then_kill(target, TERM_KILL_GRACE)
                        .await
                        .map(|()| false)
                }
            };
            match tokio::try_join!(stop, async {
                child
                    .wait()
                    .await
                    .map_err(|e| format!("failed to wait for command: {e}"))
            }) {
                Ok((survivors, st)) => {
                    exited = Some(st);
                    detached_group = survivors;
                }
                Err(e) => {
                    let _ = child.start_kill();
                    abort_pump(pump).await;
                    return Settled::Done(fail(e));
                }
            }
            Some(if timed_out {
                format!(
                    "timed out after {}s and was stopped \u{b7} rerun with a larger `timeout` (max {MAX_TIMEOUT_SECS}s) if it needs longer",
                    secs.unwrap_or_default()
                )
            } else {
                "cancelled by user".to_string()
            })
        }
    };

    #[cfg(windows)]
    drop(spawned.job);
    #[cfg(unix)]
    crate::shell::kill::untrack_group(spawned.pgid);
    #[cfg(not(windows))]
    guard.disarm();
    let status = exited.expect("every cause resolves a status");
    if let Some(shell) = hosted_shell() {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status).map(|n| 128 + n);
        #[cfg(not(unix))]
        let signal = None;
        shell.lock().unwrap_or_else(|e| e.into_inner()).code = status.code().or(signal);
    }
    let pipe_stages = read_pipestatus(ps_report);
    let drain_timeout = if cfg!(unix) {
        DETACHED_DRAIN_TIMEOUT
    } else {
        PUMP_DRAIN_TIMEOUT
    };
    let (summary, drain_truncated) = match drain_pump(pump, log_path, drain_timeout).await {
        Ok(v) => v,
        Err(e) => return Settled::Done(fail(format!("output pump failed: {e}"))),
    };
    let mut first = first_line;
    #[cfg(unix)]
    if detached_group {
        let note = format!(
            "background processes still running (group {0}, not tracked, so you will not be woken when they end) \u{b7} stop: `kill -- -{0}`",
            spawned.pgid
        );
        first = Some(match first {
            Some(f) => format!("{f} ({note})"),
            None => note,
        });
    }
    if drain_truncated {
        let note = if detached_group {
            "their later output is not captured; redirect it to a file to keep it".to_string()
        } else {
            format!(
                "output still open {}s after the command ended, probably held by a background process \u{b7} anything it prints later is not captured; redirect it to a file to keep it",
                drain_timeout.as_secs()
            )
        };
        first = Some(match first {
            Some(f) => format!("{f} ({note})"),
            None => note,
        });
    }
    if summary.log_write_failed {
        let note = "log write failed; view is memory-only";
        first = Some(match first {
            Some(f) => format!("{f} ({note})"),
            None => note.to_string(),
        });
    }
    Settled::Done(finish_inline(
        command,
        log_path,
        status,
        &summary,
        start,
        first,
        pipe_stages,
        timed_out.then(|| format!("[killed: timeout after {}s]", secs.unwrap_or_default())),
    ))
}

#[allow(clippy::too_many_arguments)]
async fn run_command(
    command: String,
    log_path: PathBuf,
    secs: Option<u64>,
    start: Instant,
    ctx: ToolContext,
    spawned: crate::shell::contract::Spawned,
    #[cfg(not(windows))] guard: crate::shell::kill::GroupGuard,

    adopt: Option<(&jobs::Jobs, &jobs::Foreground)>,

    cwd_report: PathBuf,
    ps_report: Option<PathBuf>,
) -> ToolOutput {
    let mut spawned = spawned;
    let last = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(now_grindmill()));
    let output_sink = gray_core::agent::current_tool_output();
    let pump = {
        let child = &mut spawned.child;
        Pump::start(
            child.stdout.take(),
            child.stderr.take(),
            log_path.clone(),
            last.clone(),
            output_sink,
        )
    };
    let entry = adopt.map(|(_, foreground)| foreground.enter());
    let settled = settle_command(
        &command,
        &log_path,
        secs,
        start,
        &ctx,
        spawned,
        #[cfg(not(windows))]
        guard,
        pump,
        entry.as_ref(),
        false,
        ps_report.as_deref(),
        #[cfg(unix)]
        last,
    )
    .await;
    drop(entry);
    match settled {
        Settled::Done(out) => out,
        Settled::Stalled(hoff) => {
            let Handoff {
                by_user,
                spawned,
                #[cfg(not(windows))]
                guard,
                pump,
                #[cfg(unix)]
                last,
            } = *hoff;
            let (jobs, _) = adopt.expect("a handoff is only armed on the jobs lane");

            #[cfg(not(windows))]
            let stop = format!("kill -- -{}", spawned.pgid);
            #[cfg(windows)]
            let stop = format!("taskkill //T //F //PID {}", spawned.pid);
            let (id, tx, worker_ctx) =
                jobs.register(&ctx, &command, log_path.clone(), start, stop.clone());
            let notice = handoff_notice(&id, &stop, &log_path, by_user, secs);
            tokio::spawn(async move {
                let out = match settle_command(
                    &command,
                    &log_path,
                    None,
                    start,
                    &worker_ctx,
                    spawned,
                    #[cfg(not(windows))]
                    guard,
                    pump,
                    None,
                    true,
                    ps_report.as_deref(),
                    #[cfg(unix)]
                    last,
                )
                .await
                {
                    Settled::Done(out) => out,
                    Settled::Stalled(_) => {
                        std::unreachable!("a background worker is never handed off")
                    }
                };
                let _ = std::fs::remove_file(&cwd_report);
                let _ = tx.send(Some(out));
            });
            notice
        }
    }
}

fn handoff_notice(
    id: &str,
    stop: &str,
    log: &Path,
    by_user: bool,
    secs: Option<u64>,
) -> ToolOutput {
    let mut text = String::new();
    if !by_user && let Some(secs) = secs {
        text.push_str(&format!(
            "The command passed its {secs}s timeout and is still running in the background; it can be given a larger `timeout` next time.\n"
        ));
    }
    text.push_str(&format!(
        "still running \u{b7} job {id} \u{b7} log {} \u{b7} stop: `{stop}`",
        crate::shell::view::shell_path(log)
    ));
    if by_user {
        text.push_str("\nThe user moved this to the background. Carry on without waiting for it.");
    }
    let summary = truncated_summary_from_disk(log);
    if summary.total_bytes > 0 {
        let view = build_view(log, &summary);
        text.push_str("\nPartial output (snapshot):\n");
        text.push_str(&fence(&squeeze_view(&view.body)));
    }
    ToolOutput::ok(text)
}

fn shell_quote_path(path: &Path) -> String {
    let raw = path
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', "'\"'\"'");
    format!("'{raw}'")
}

fn shell_dir() -> PathBuf {
    gray_core::paths::gray_home_or_temp().join("shell")
}

async fn abort_pump(pump: JoinHandle<PumpSummary>) {
    pump.abort();
    let _ = pump.await;
}

async fn drain_pump(
    mut pump: JoinHandle<PumpSummary>,
    log_path: &std::path::Path,
    timeout: Duration,
) -> Result<(PumpSummary, bool), tokio::task::JoinError> {
    match tokio::time::timeout(timeout, &mut pump).await {
        Ok(res) => res.map(|s| (s, false)),
        Err(_) => {
            pump.abort();
            let _ = (&mut pump).await;
            log::warn!("shell: pump drain timed out; aborted, reporting truncated");
            Ok((truncated_summary_from_disk(log_path), true))
        }
    }
}

fn truncated_summary_from_disk(log_path: &std::path::Path) -> PumpSummary {
    use std::io::Read;
    let mut mem = MemView::new();
    match std::fs::File::open(log_path) {
        Ok(mut f) => {
            let mut buf = [0u8; 8192];
            loop {
                match f.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => mem.push(&buf[..n]),
                    Err(e) => {
                        log::warn!("shell: cannot read log {}: {e}", log_path.display());
                        break;
                    }
                }
            }
        }
        Err(e) => log::warn!("shell: cannot open log {}: {e}", log_path.display()),
    }
    mem.into_summary(false)
}

#[allow(clippy::too_many_arguments)]
fn finish_inline(
    command: &str,
    log_path: &std::path::Path,
    status: std::process::ExitStatus,
    summary: &PumpSummary,
    start: Instant,
    first_line: Option<String>,
    pipe_stages: Option<Vec<i32>>,
    killed: Option<String>,
) -> ToolOutput {
    let elapsed = start.elapsed();
    let report = exit_report(
        status,
        command,
        pipe_stages.as_deref(),
        summary.total_bytes == 0,
    );
    let mut view = build_view(log_path, summary);

    view.body = squeeze_view(&view.body);
    let head = header(&report, Some(&view));
    let mut out = [first_line.unwrap_or_default(), head]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");

    if !view.body.trim().is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&fence(&view.body));
    }
    if let Some((start, end)) = view.omitted_range {
        let path = shell_quote_path(log_path);
        let command = if view.head_inside || view.tail_inside {
            format!(
                "tail -c +{} {path} | head -c {READ_BYTE_CHUNK}",
                start.saturating_add(1)
            )
        } else if view.omitted_lines > 0 {
            let first = view.shown_lines.0 + 1;
            let last = first
                .saturating_add(199)
                .min(view.shown_lines.0 + view.omitted_lines);
            format!("sed -n '{first},{last}p;{last}q' {path} | head -c {READ_CHUNK}")
        } else {
            let count = end.saturating_sub(start).min(READ_CHUNK);
            format!("dd if={path} bs=1 skip={start} count={count} 2>/dev/null")
        };
        out.push_str(&format!("\nRead more: {command}"));
        if view.omitted_lines > 0 {
            out.push_str(&format!(
                "\nSearch all {} lines: grep -n PATTERN {path}",
                view.total_lines
            ));
        }
    }
    let is_error = killed.is_some() || report.failed;
    if let Some(killed) = killed {
        out.push('\n');
        out.push_str(&killed);
    } else if elapsed >= SLOW_COMMAND {
        out.push_str(&format!("\n[took {}]", format_elapsed(elapsed)));
    }
    ToolOutput {
        elapsed_ms: Some(elapsed.as_millis() as u64),
        is_error,
        ..ToolOutput::ok(out)
    }
}

fn small_log_on_disk(log_path: &std::path::Path, summary: &PumpSummary) -> bool {
    let Ok(meta) = std::fs::metadata(log_path) else {
        return false;
    };
    let file_len = meta.len();
    summary.total_bytes <= DISK_VIEW_MAX_BYTES && file_len <= DISK_VIEW_MAX_BYTES
}

fn build_view(log_path: &std::path::Path, summary: &PumpSummary) -> View {
    if let Some(view) = crate::shell::view::binary_notice(
        &summary.head,
        &summary.tail,
        summary.total_bytes,
        summary.total_lines,
        log_path,
    ) {
        return view;
    }
    let use_disk = small_log_on_disk(log_path, summary);

    if use_disk && let Ok(bytes) = std::fs::read(log_path) {
        let mut view = middle_out(&bytes, inline_bytes(), VIEW_BUDGET_LINES, 0);
        if view.omitted_range.is_some() {
            let hint = resume_hint(&view);
            view.body = view.body.replace("{{MARKER}}", &hint);
        }
        return view;
    }

    let head_slice = if summary.total_bytes > summary.head.len() as u64 {
        summary
            .head
            .iter()
            .rposition(|&b| b == b'\n')
            .map(|i| &summary.head[..=i])
            .unwrap_or(&summary.head)
    } else {
        &summary.head
    };
    let tail_slice = if summary.total_bytes > summary.tail.len() as u64 {
        summary
            .tail
            .iter()
            .position(|&b| b == b'\n')
            .and_then(|i| summary.tail.get(i + 1..))
            .filter(|s| !s.is_empty())
            .unwrap_or(&summary.tail)
    } else {
        &summary.tail
    };
    let head_lines_cap =
        (VIEW_BUDGET_LINES as f32 * crate::shell::contract::VIEW_HEAD_FRACTION).floor() as usize;
    let tail_lines_cap = VIEW_BUDGET_LINES.saturating_sub(head_lines_cap);
    let mut head_part = middle_out(head_slice, usize::MAX, usize::MAX, 0);
    let mut head_inside = head_slice.len() == summary.head.len()
        && summary.total_bytes > summary.head.len() as u64
        && !summary.head.contains(&b'\n');
    if head_part.total_lines > head_lines_cap {
        let kept: Vec<&str> = head_part.body.lines().take(head_lines_cap).collect();
        head_part.total_lines = kept.len();
        head_part.body = kept.join("\n");
        head_inside = false;
    }
    let mut tail_part = middle_out(tail_slice, usize::MAX, usize::MAX, 0);
    let mut tail_inside =
        tail_slice.len() == summary.tail.len() && summary.total_bytes > summary.tail.len() as u64;
    if tail_part.total_lines > tail_lines_cap {
        let lines: Vec<&str> = tail_part.body.lines().collect();
        let kept = &lines[lines.len() - tail_lines_cap..];
        tail_part.total_lines = kept.len();
        tail_part.body = kept.join("\n");
        tail_inside = false;
    }
    let shown = (head_part.total_lines, tail_part.total_lines);
    let total_lines = summary.total_lines
        + usize::from(summary.total_bytes > 0 && summary.tail.last().is_some_and(|&b| b != b'\n'));
    let omitted_lines = total_lines.saturating_sub(shown.0 + shown.1);
    let omitted_bytes = usize::try_from(
        summary
            .total_bytes
            .saturating_sub((head_slice.len() + tail_slice.len()) as u64),
    )
    .unwrap_or(usize::MAX);
    if omitted_lines == 0 && omitted_bytes == 0 {
        let mut cat = summary.head.clone();
        cat.extend_from_slice(&summary.tail);
        return middle_out(&cat, inline_bytes(), VIEW_BUDGET_LINES, 0);
    }

    let omitted_range = Some((
        head_slice.len() as u64,
        summary.total_bytes.saturating_sub(tail_slice.len() as u64),
    ));
    let mut view = View {
        body: String::new(),
        shown_lines: shown,
        omitted_lines,
        omitted_bytes,
        omitted_range,
        total_lines,
        has_cr: summary.has_cr,
        head_inside,
        tail_inside,
    };
    let hint = resume_hint(&view);

    view.body = format!(
        "{}\n{}\n{}",
        head_part.body.trim_end_matches('\n'),
        hint,
        tail_part.body
    );
    view
}

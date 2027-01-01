use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use gray_core::agent::{Agent, Tool, ToolExecutor};
use gray_core::credential::CredentialSource;
use gray_provider::{OpenAiProvider, OpenAiProviderProfile};
use gray_tools::Registry;

use crate::profile::{PluginEntry, load_entries};
use crate::{HostHandler, Manifest, Plugin, SidecarPlugin, merge_manifests};

pub(crate) fn is_live_plugin(p: &dyn Plugin) -> bool {
    p.manifest().protocol.as_deref() == Some(crate::DYNAMIC_PROTOCOL)
}

pub fn from_plugins(plugins: &[Arc<dyn Plugin>]) -> (Registry, Vec<Manifest>) {
    from_plugins_with(Arc::default(), plugins)
}

pub(crate) fn from_plugins_with(
    bash: Arc<gray_tools::BashTool>,
    plugins: &[Arc<dyn Plugin>],
) -> (Registry, Vec<Manifest>) {
    let manifests: Vec<Manifest> = plugins.iter().map(|p| p.manifest()).collect();
    crate::set_command_labels(&manifests);
    let owners = merge_manifests(manifests.clone());

    bash.replace_plugin_env(merged_shell_env(plugins));
    let mut tools: Vec<Arc<dyn Tool>> = vec![bash];
    for p in plugins {
        let owner_name = p.manifest().name;

        if is_live_plugin(p.as_ref()) {
            continue;
        }
        let may_override = p
            .capabilities()
            .iter()
            .any(|c| c == crate::capabilities::TOOL_OVERRIDE);
        for t in p.tools() {
            if t.def().name == "bash" && !may_override {
                push_builder_warning(format!(
                    "plugin `{}` claims built-in tool `bash`; grant `{}` to let it (gray plugin capabilities {})",
                    owner_name,
                    crate::capabilities::TOOL_OVERRIDE,
                    owner_name
                ));
                continue;
            }
            if owners
                .get(&t.def().name)
                .map(|o| o == &owner_name)
                .unwrap_or(false)
            {
                if let Some(pos) = tools.iter().position(|e| e.def().name == t.def().name) {
                    tools[pos] = t.clone();
                } else {
                    tools.push(t.clone());
                }
            }
        }
    }
    let registry = Registry::new(tools);
    (registry, manifests)
}

fn merged_shell_env(plugins: &[Arc<dyn Plugin>]) -> gray_tools::PluginEnv {
    let mut env = gray_tools::PluginEnv::default();
    for p in plugins {
        let manifest = p.manifest();
        let Some(decl) = &manifest.shell_env else {
            continue;
        };
        if !p
            .capabilities()
            .iter()
            .any(|c| c == crate::capabilities::SHELL_ENV)
        {
            push_builder_warning(format!(
                "plugin {:?} declares shell_env without the `{}` grant — ignoring it (gray plugin capabilities {} --all)",
                manifest.name,
                crate::capabilities::SHELL_ENV,
                manifest.name
            ));
            continue;
        }
        env.add_plugin(
            &manifest.name,
            decl.vars.iter().map(|(k, v)| (k.clone(), v.clone())),
            decl.path_prepend.iter().map(PathBuf::from),
        );
    }
    env
}

static BUILD_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn push_builder_warning(msg: String) {
    BUILD_WARNINGS
        .lock()
        .map(|mut q| {
            if !q.contains(&msg) {
                q.push(msg);
            }
        })
        .ok();
}

pub fn take_builder_warnings() -> Vec<String> {
    BUILD_WARNINGS
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct SpawnOutcome {
    pub name: String,
    pub error: Option<String>,
}

static SPAWN_OUTCOMES: std::sync::Mutex<Option<Vec<SpawnOutcome>>> = std::sync::Mutex::new(None);

/// Keeps `/plugins` right after a reload started (`Some`) or stopped (`None`) one.
pub(crate) fn set_spawn_outcome(name: &str, outcome: Option<SpawnOutcome>) {
    let mut all = SPAWN_OUTCOMES.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    all.retain(|o| o.name != name);
    all.extend(outcome);
}

pub fn spawn_outcomes() -> Option<Vec<SpawnOutcome>> {
    SPAWN_OUTCOMES.lock().ok().and_then(|s| s.clone())
}

pub(crate) const TARGET_TRIPLES: [&str; 5] = [
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

pub fn resolve_argv(dir: &Path) -> anyhow::Result<Vec<String>> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let is_exec = |p: &Path| {
        let Ok(m) = std::fs::metadata(p) else {
            return false;
        };
        if !m.is_file() || m.len() == 0 {
            return false;
        }

        #[cfg(unix)]
        {
            m.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("sh"))
        }
    };
    if is_exec(dir) {
        return Ok(vec![dir.to_string_lossy().into_owned()]);
    }
    if !dir.is_dir() {
        anyhow::bail!("{} is not a directory (or executable)", dir.display());
    }
    let triple = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(target_os = "macos") {
        "x86_64-apple-darwin"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-unknown-linux-musl"
    } else {
        "x86_64-unknown-linux-musl"
    };
    let leg_dir = dir.join(triple);
    let script = dir.join("plugin.sh");
    if !cfg!(windows) && is_exec(&script) {
        return Ok(vec![script.to_string_lossy().into_owned()]);
    }
    if leg_dir.is_dir()
        && let Ok(argv) = resolve_argv(&leg_dir)
    {
        return Ok(argv);
    }
    if is_exec(&script) {
        return Ok(vec![script.to_string_lossy().into_owned()]);
    }
    let mut execs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if is_exec(&path) {
            execs.push(path);
        }
    }
    match execs.len() {
        1 => {
            if let Some(kind) = foreign_binary(&execs[0]) {
                let available: Vec<&str> = TARGET_TRIPLES
                    .into_iter()
                    .filter(|t| dir.join(t).is_dir())
                    .collect();
                let builds = if available.is_empty() {
                    "a single flat binary (no per-platform builds)".to_string()
                } else {
                    available.join(", ")
                };
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dir.display().to_string());
                anyhow::bail!(
                    "built for {kind}, cannot run on {triple}: this release has no build for this platform ({})\nthis release ships: {builds}\nrun `gray plugin update {name}` to fetch a release built for {triple}",
                    execs[0].display()
                );
            }
            Ok(vec![execs[0].to_string_lossy().into_owned()])
        }
        0 => {
            let available: Vec<&str> = TARGET_TRIPLES
                .into_iter()
                .filter(|t| dir.join(t).is_dir())
                .collect();
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.display().to_string());
            if available.is_empty() {
                anyhow::bail!(
                    "no executable in {} (expected plugin.sh or one executable)",
                    dir.display()
                );
            }
            anyhow::bail!(
                "this release has no build for {triple} ({}), it ships: {builds}\nrun `gray plugin update {name}` to fetch a release built for {triple}",
                dir.display(),
                builds = available.join(", ")
            )
        }
        _ => anyhow::bail!(
            "ambiguous plugin dir {}: several executables, add plugin.sh",
            dir.display()
        ),
    }
}

fn foreign_binary(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut head = [0u8; 20];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let head = &head[..n];
    let kind = if head.starts_with(b"\x7fELF") {
        match head.get(18..20) {
            Some([0x3e, 0]) => "linux-x86_64",
            Some([0xb7, 0]) => "linux-aarch64",
            _ => "linux",
        }
    } else if head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xce, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
    {
        "macos"
    } else if head.starts_with(b"MZ") {
        "windows"
    } else {
        return None;
    };
    let native = [
        (
            "linux-x86_64",
            cfg!(all(target_os = "linux", target_arch = "x86_64")),
        ),
        (
            "linux-aarch64",
            cfg!(all(target_os = "linux", target_arch = "aarch64")),
        ),
        ("linux", cfg!(target_os = "linux")),
        ("macos", cfg!(target_os = "macos")),
        ("windows", cfg!(windows)),
    ]
    .contains(&(kind, true));
    (!native).then_some(kind)
}

fn load_lock_files(cwd: &Path) -> (crate::lock::LockFile, crate::lock::LockFile, Vec<String>) {
    let mut warnings = Vec::new();
    let mut load = |path: PathBuf| -> crate::lock::LockFile {
        match crate::lock::LockFile::load_with_errors(&path) {
            Ok((lf, errs)) => {
                warnings.extend(
                    errs.into_iter()
                        .map(|e| format!("{}: bad plugin entry {e} — skipped", path.display())),
                );
                lf
            }
            Err(e) => {
                warnings.push(format!("cannot load {} ({e:#}); ignoring", path.display()));
                crate::lock::LockFile::default()
            }
        }
    };

    let user = gray_core::paths::gray_home()
        .map(|h| load(crate::lock::lock_path(&h)))
        .unwrap_or_default();
    let project = load(crate::lock::project_lock_path(cwd));
    (user, project, warnings)
}

pub async fn active_plugins(
    profile_path: &str,
    handler: Option<HostHandler>,
    abort_on_spawn_failure: bool,
) -> anyhow::Result<(Vec<Arc<dyn Plugin>>, bool)> {
    let entries: Vec<PluginEntry> = match load_entries(profile_path) {
        Ok(entries) => entries,
        Err(e) => {
            let missing = e
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound);
            if !missing {
                push_builder_warning(format!(
                    "cannot load {profile_path} profile ({e}); using builtin plugins"
                ));
            }
            Vec::new()
        }
    };

    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (user_lock, project_lock, lock_warnings) = load_lock_files(&cwd);
    for w in lock_warnings {
        push_builder_warning(w);
    }

    let disabled = crate::lock::disabled_sidecar_argvs(&user_lock, &project_lock);

    let pdir = gray_core::paths::gray_home().map(|h| h.join("plugins"));
    let mut disabled_paths: Vec<String> = Vec::new();
    let mut disabled_dirs: Vec<String> = Vec::new();
    for name in user_lock.plugins.keys() {
        if crate::lock::effective_enabled(&user_lock, &project_lock, name) {
            continue;
        }
        if let Some(pd) = &pdir {
            let dir = pd.join(name);
            disabled_dirs.push(dir.to_string_lossy().into_owned());
            if let Ok(argv) = resolve_argv(&dir) {
                disabled_paths.extend(argv);
            }
        }
    }
    let profile_disabled = |spec: &[String]| -> bool {
        if !spec.is_empty() && disabled.contains(&spec.to_vec()) {
            return true;
        }

        if spec.len() == 1 {
            if disabled_paths.contains(&spec[0]) || disabled_dirs.contains(&spec[0]) {
                return true;
            }
            if let Ok(argv) = resolve_argv(Path::new(&spec[0]))
                && argv.iter().any(|a| disabled_paths.contains(a))
            {
                return true;
            }
        }
        false
    };

    let mut sidecars: Vec<(usize, Vec<String>)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        match e {
            PluginEntry::Builtin(n) => {
                push_builder_warning(format!("unknown plugin {n:?} in {profile_path} — ignoring"))
            }
            PluginEntry::Sidecar(spec) => {
                if spec.0.iter().any(|a| a == "-y" || a == "--yes")
                    || spec
                        .0
                        .first()
                        .is_some_and(|p| p.ends_with("npx") || p.ends_with("uvx"))
                {
                    push_builder_warning(format!(
                        "sidecar[{i}] auto-downloads its package ({}) — only install sidecars you trust",
                        spec.0.join(" ")
                    ));
                }
                if profile_disabled(&spec.0) {
                    push_builder_warning(format!(
                        "sidecar[{i}] disabled in plugin lock — skipping"
                    ));
                    continue;
                }
                sidecars.push((i, spec.0.clone()));
            }
        }
    }

    let host = &handler;
    let started = futures::future::join_all(sidecars.into_iter().map(|(i, argv)| async move {
        let label = argv.join(" ");
        let spawned = SidecarPlugin::spawn(argv).await;
        if let Ok(p) = &spawned {
            if let Some(h) = host {
                p.set_host_handler(h.clone()).await;
            }

            p.set_capabilities(p.manifest().capabilities.clone());
        }
        (i, label, spawned)
    }))
    .await;

    let mut plugins: Vec<Arc<dyn Plugin>> = Vec::new();
    for (i, label, spawned) in started {
        match spawned {
            Ok(p) => plugins.push(Arc::new(p) as Arc<dyn Plugin>),
            Err(e) if abort_on_spawn_failure => {
                return Err(e).with_context(|| format!("sidecar[{i}] ({label}) failed to spawn"));
            }
            Err(e) => push_builder_warning(format!(
                "sidecar[{i}] ({label}) failed to spawn, skipping: {e:#}"
            )),
        }
    }

    let mut outcomes: Vec<SpawnOutcome> = Vec::new();
    let wanted = wanted_in(&user_lock, &project_lock, pdir.as_deref(), false);
    plugins.extend(spawn_lock_plugins(wanted, &handler, &mut outcomes).await);

    if let Some(gh) = other_user_home() {
        let gpath = crate::lock::lock_path(&gh);
        let global_lock = match crate::lock::LockFile::load_with_errors(&gpath) {
            Ok((lf, errs)) => {
                for e in errs {
                    push_builder_warning(format!(
                        "{}: bad plugin entry {e} — skipped",
                        gpath.display()
                    ));
                }
                lf
            }
            Err(e) => {
                push_builder_warning(format!("cannot load {} ({e:#}); ignoring", gpath.display()));
                crate::lock::LockFile::default()
            }
        };
        let booted: std::collections::HashSet<String> =
            plugins.iter().map(|p| p.manifest().name.clone()).collect();
        let mut wanted = wanted_in(&global_lock, &project_lock, Some(&gh.join("plugins")), true);
        wanted.retain(|w| !booted.contains(&w.name));
        plugins.extend(spawn_lock_plugins(wanted, &handler, &mut outcomes).await);
    }
    if let Ok(mut s) = SPAWN_OUTCOMES.lock() {
        *s = Some(outcomes);
    }

    if plugins.is_empty() {
        return Ok((Vec::new(), true));
    }

    let mut deduped: Vec<Arc<dyn Plugin>> = Vec::new();
    for p in plugins {
        let name = p.manifest().name.clone();
        if let Some(pos) = deduped.iter().position(|e| e.manifest().name == name) {
            deduped.remove(pos);
        }
        deduped.push(p);
    }
    warn_missing_requires(&deduped);
    let fallback = entries.is_empty() && user_lock.plugins.values().all(|entry| !entry.enabled);
    Ok((deduped, fallback))
}

fn warn_missing_requires(plugins: &[Arc<dyn Plugin>]) {
    let loaded: std::collections::BTreeSet<String> =
        plugins.iter().map(|p| p.manifest().name.clone()).collect();
    for p in plugins {
        let m = p.manifest();
        let missing: Vec<String> = m
            .requires_plugins
            .iter()
            .filter(|r| !loaded.contains(r.as_str()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            push_builder_warning(format!(
                "plugin {:?} requires plugin(s) {} — not loaded (gray plugin install {})",
                m.name,
                missing.join(", "),
                missing.join(" ")
            ));
        }
    }
}

static AUTOSTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_autostart(allowed: bool) {
    AUTOSTART.store(allowed, std::sync::atomic::Ordering::Relaxed);
}

/// One plugin that a lock file says should run.
#[derive(Clone)]
pub(crate) struct Wanted {
    pub(crate) name: String,
    pub(crate) entry: crate::lock::LockEntry,
    pub(crate) pdir: Option<PathBuf>,
    pub(crate) global: bool,
}

fn wanted_in(
    lock: &crate::lock::LockFile,
    project: &crate::lock::LockFile,
    pdir: Option<&Path>,
    only_global: bool,
) -> Vec<Wanted> {
    lock.plugins
        .iter()
        .filter(|(name, entry)| {
            (entry.global || !only_global)
                && crate::lock::effective_enabled(lock, project, name)
                && entry.runtime_role.as_deref() != Some("provider_only")
        })
        .map(|(name, entry)| Wanted {
            name: name.clone(),
            entry: entry.clone(),
            pdir: pdir.map(Path::to_path_buf),
            global: entry.global,
        })
        .collect()
}

/// The user's own Gray home, when this session runs with another one.
fn other_user_home() -> Option<PathBuf> {
    let user = gray_core::paths::gray_user_home()?;
    let same = gray_core::paths::gray_home().is_some_and(|home| {
        home == user || std::fs::canonicalize(&home).ok() == std::fs::canonicalize(&user).ok()
    });
    (!same).then_some(user)
}

/// What the lock files ask for right now, and the names of entries that could
/// not be read, which say nothing about what is wanted.
pub(crate) fn wanted_now(cwd: &Path) -> anyhow::Result<(Vec<Wanted>, Vec<String>)> {
    let load = |path: PathBuf| {
        crate::lock::LockFile::load(&path).with_context(|| path.display().to_string())
    };
    let home = gray_core::paths::gray_home().context("no Gray home")?;
    let project = load(crate::lock::project_lock_path(cwd))?;
    let user = load(crate::lock::lock_path(&home))?;
    let mut unreadable: Vec<String> = project
        .unreadable()
        .chain(user.unreadable())
        .cloned()
        .collect();
    let mut wanted = wanted_in(&user, &project, Some(&home.join("plugins")), false);
    if let Some(other) = other_user_home() {
        let lock = load(crate::lock::lock_path(&other))?;
        unreadable.extend(lock.unreadable().cloned());
        let more = wanted_in(&lock, &project, Some(&other.join("plugins")), true);
        for w in more {
            if !wanted.iter().any(|known| known.name == w.name) {
                wanted.push(w);
            }
        }
    }
    Ok((wanted, unreadable))
}

async fn spawn_lock_plugins(
    wanted: Vec<Wanted>,
    handler: &Option<HostHandler>,
    outcomes: &mut Vec<SpawnOutcome>,
) -> Vec<Arc<dyn Plugin>> {
    let started = futures::future::join_all(wanted.iter().map(|w| async move {
        let plugin = spawn_lock_plugin(w, handler, true).await;
        if let Err(Failure::Start(e)) = &plugin {
            log::warn!(target: "gray_plugin", "lock plugin {:?} failed to spawn: {e}", w.name);
            push_builder_warning(format!(
                "plugin {:?} failed to start — /plugins to see why",
                w.name
            ));
        }
        (w, plugin)
    }))
    .await;
    let mut plugins = Vec::new();
    for (w, plugin) in started {
        let error = match plugin {
            Ok(p) => {
                plugins.push(p);
                None
            }
            Err(Failure::Setup(e) | Failure::Start(e)) => Some(e),
        };
        outcomes.push(SpawnOutcome {
            name: w.name.clone(),
            error,
        });
    }
    plugins
}

pub(crate) enum Failure {
    /// Nothing here can be run.
    Setup(String),
    /// It ran and did not answer.
    Start(String),
}

/// The command that runs a plugin on this machine.
pub(crate) fn lock_argv(w: &Wanted) -> Result<Vec<String>, String> {
    let Wanted {
        name, entry, pdir, ..
    } = w;
    let dir = pdir.as_ref().map(|pd| pd.join(name));
    let Some(recorded) = entry.argv.first() else {
        let dir = dir.ok_or_else(|| "no plugins folder".to_string())?;
        return resolve_argv(&dir).map_err(|e| format!("{e:#}"));
    };
    let path = Path::new(recorded);
    let is_path = path.is_absolute() || recorded.contains('/') || recorded.contains('\\');
    if !is_path || path.is_file() {
        return Ok(entry.argv.clone());
    }
    let missing = format!("lock.json records {recorded}, which is not on this machine");
    let Some(dir) = dir else {
        return Err(missing);
    };
    match resolve_argv(&dir) {
        Ok(a) => Ok(a
            .into_iter()
            .chain(entry.argv.iter().skip(1).cloned())
            .collect()),
        Err(e) => Err(format!(
            "{missing}, and {} cannot start here: {e:#}",
            dir.display()
        )),
    }
}

/// The folder of a Claude Code plugin, which Gray reads and does not run.
pub(crate) fn claude_dir(w: &Wanted) -> Option<PathBuf> {
    let dir = w.pdir.as_ref()?.join(&w.name);
    (w.entry.ecosystem == crate::claude_code::ECOSYSTEM
        || (w.entry.argv.is_empty() && crate::claude_code::is_claude_plugin(&dir)))
    .then_some(dir)
}

/// `cached` lets a plugin that has not changed wait for its first use.
pub(crate) async fn spawn_lock_plugin(
    w: &Wanted,
    handler: &Option<HostHandler>,
    cached: bool,
) -> Result<Arc<dyn Plugin>, Failure> {
    let before = crate::Installed::of(w);
    let plugin = match claude_dir(w) {
        Some(dir) => Arc::new(
            crate::claude_code::ClaudeCodePlugin::load(&w.name, &dir)
                .map_err(|e| Failure::Setup(format!("{e:#}")))?,
        ) as Arc<dyn Plugin>,
        None => {
            let argv = lock_argv(w).map_err(Failure::Setup)?;
            spawn_sidecar(w, argv, handler, cached)
                .await
                .map_err(|e| Failure::Start(format!("{e:#}")))?
        }
    };
    plugin.set_global(w.global);
    plugin.set_installed(before.started(w));
    Ok(plugin)
}

async fn spawn_sidecar(
    w: &Wanted,
    argv: Vec<String>,
    handler: &Option<HostHandler>,
    cached: bool,
) -> anyhow::Result<Arc<dyn Plugin>> {
    let name = &w.name;
    let cache = w
        .pdir
        .as_deref()
        .map(|pd| crate::lazy::manifest_path(pd, name));
    let cache_stale = cache
        .as_deref()
        .and_then(|cache| crate::lazy::cache_is_stale(cache, &argv));
    let lazy_manifest = cache
        .as_deref()
        .filter(|_| cached && cache_stale != Some(true))
        .and_then(crate::lazy::cached_manifest)
        .filter(|m| !(m.autostart && AUTOSTART.load(std::sync::atomic::Ordering::Relaxed)));
    let plugin = match lazy_manifest {
        Some(m) => SidecarPlugin::lazy(argv, m),
        None => {
            let p = SidecarPlugin::spawn(argv).await?;
            if cache_stale == Some(true)
                && p.manifest().protocol.as_deref() != Some(crate::DYNAMIC_PROTOCOL)
                && let Some(cache) = cache.as_deref()
                && let Err(e) = crate::lazy::persist_manifest(cache, p.raw_manifest())
            {
                log::debug!(target: "gray_plugin", "could not refresh cached manifest for {name:?}: {e}");
            }
            Arc::new(p)
        }
    };
    if let Some(h) = handler {
        plugin.set_host_handler(h.clone()).await;
    }
    plugin.set_capabilities(plugin.manifest().capabilities);
    Ok(plugin)
}

pub const PROMPT_CACHE_KEY_MAX_LENGTH: usize = 64;

pub fn clamp_prompt_cache_key(key: &str) -> &str {
    if key.len() <= PROMPT_CACHE_KEY_MAX_LENGTH {
        return key;
    }

    let mut end = PROMPT_CACHE_KEY_MAX_LENGTH;
    while !key.is_char_boundary(end) {
        end -= 1;
    }
    &key[..end]
}

pub fn provider_cache_key(session_id: Option<&str>) -> String {
    if let Some(s) = session_id.filter(|s| !s.is_empty()) {
        return clamp_prompt_cache_key(s).to_string();
    }
    static FALLBACK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FALLBACK
        .get_or_init(|| uuid::Uuid::new_v4().to_string())
        .clone()
}

pub type PromptBuilder = Box<dyn FnOnce(&Registry, &[Manifest]) -> String + Send>;

pub struct BuilderOptions {
    pub model: String,
    pub api_key: String,
    pub base_url: String,
    pub reasoning_effort: Option<String>,

    pub temperature: Option<f32>,
    pub top_p: Option<f32>,

    pub context_window: Option<usize>,

    pub session_id: Option<String>,
    pub cwd: PathBuf,
    pub system_prompt: PromptBuilder,

    pub extra_plugins: Vec<Arc<dyn Plugin>>,
    pub host_handler: Option<HostHandler>,
    pub profile_path: String,

    pub bare: bool,
    pub abort_on_spawn_failure: bool,

    pub dynamic_provider_profile: Option<OpenAiProviderProfile>,

    pub dynamic_credential_source: Option<Arc<dyn CredentialSource>>,

    pub key_pool_credential_source: Option<Arc<dyn CredentialSource>>,
    pub prebooted_plugins: Option<Vec<Arc<dyn Plugin>>>,
}

pub async fn build_agent(opts: BuilderOptions) -> anyhow::Result<Agent> {
    let BuilderOptions {
        model,
        api_key,
        base_url,
        reasoning_effort,
        temperature,
        top_p,
        context_window,
        session_id,
        cwd,
        system_prompt,
        extra_plugins,
        host_handler,
        profile_path,
        bare,
        abort_on_spawn_failure,
        dynamic_provider_profile,
        dynamic_credential_source,
        key_pool_credential_source,
        prebooted_plugins,
    } = opts;

    let mut plugins = if let Some(prebooted) = prebooted_plugins {
        prebooted
    } else if bare {
        Vec::new()
    } else {
        active_plugins(&profile_path, host_handler.clone(), abort_on_spawn_failure)
            .await?
            .0
    };

    for p in extra_plugins {
        let name = p.manifest().name.clone();
        if let Some(pos) = plugins.iter().position(|e| e.manifest().name == name) {
            plugins.remove(pos);
        }
        plugins.push(p);
    }

    let live = crate::LiveRegistry::new(
        plugins,
        &cwd,
        session_id.as_deref().unwrap_or(""),
        (!bare).then_some(host_handler),
    );
    let (registry, manifests) = live.surface();
    let key_pool = key_pool_credential_source;
    let system = (system_prompt)(&registry, &manifests);
    let provider: Box<dyn gray_core::agent::Provider> =
        match (dynamic_provider_profile, dynamic_credential_source) {
            (Some(profile), Some(source)) => Box::new(
                OpenAiProvider::new_with_profile(
                    model,
                    reasoning_effort,
                    Some(provider_cache_key(session_id.as_deref())),
                    profile,
                    source,
                )
                .map_err(|e| anyhow::anyhow!("failed to initialize plugin provider: {e}"))?
                .with_sampling(temperature, top_p),
            ),

            (None, None) if gray_provider::anthropic::is_anthropic_base_url(&base_url) => {
                let provider = gray_provider::AnthropicProvider::new(
                    api_key,
                    model,
                    base_url,
                    reasoning_effort,
                )
                .map_err(|e| anyhow::anyhow!("failed to initialize Anthropic provider: {e}"))?
                .with_sampling(temperature, top_p);
                Box::new(match key_pool {
                    Some(source) => provider.with_credential_source(source),
                    None => provider,
                })
            }
            (None, None) => {
                let provider = OpenAiProvider::new(
                    api_key,
                    model,
                    base_url,
                    reasoning_effort,
                    Some(provider_cache_key(session_id.as_deref())),
                )
                .map_err(|e| anyhow::anyhow!("failed to initialize OpenAI provider: {e}"))?
                .with_sampling(temperature, top_p);
                Box::new(match key_pool {
                    Some(source) => provider.with_credential_source(source),
                    None => provider,
                })
            }
            _ => anyhow::bail!("a dynamic provider needs both a profile and a credential source"),
        };

    let tool_defs = registry.defs();

    let hooks = live.hooks();
    let (tool_labels, tool_previews) = tool_words(&manifests);
    let executor: Arc<dyn ToolExecutor> = Arc::new(live);
    let agent = Agent::new(provider, executor);
    Ok(agent
        .with_system(system)
        .with_tools(tool_defs)
        .with_tool_labels(tool_labels)
        .with_tool_previews(tool_previews)
        .with_context_window(context_window)
        .with_hooks(hooks))
}

type Words = Vec<(String, String)>;

/// The labels and previews plugins gave their tools.
pub(crate) fn tool_words(manifests: &[Manifest]) -> (Words, Words) {
    let words = |of: fn(&gray_core::message::ToolDef) -> &Option<String>| {
        manifests
            .iter()
            .flat_map(|m| m.tools.iter())
            .filter_map(|t| {
                let word = of(t).as_deref().map(str::trim).filter(|s| !s.is_empty())?;
                Some((t.name.clone(), word.to_string()))
            })
            .collect()
    };
    (words(|t| &t.label), words(|t| &t.preview))
}

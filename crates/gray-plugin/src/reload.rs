//! Replaces plugins while a chat runs, when the lock files or a plugin's own
//! files change. A new version is started and asked for its manifest first. Only
//! when it answers does it take over; otherwise the one that works stays.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use gray_core::agent::{PluginChange, PluginReload, PluginState};

use crate::builder::{self, Failure, SpawnOutcome, Wanted};
use crate::{CoreEvent, HostHandler, Plugin, PluginHookAdapter};

const START_LIMIT: Duration = Duration::from_secs(10);

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Has the next step of a running reply do what `/reload` does.
pub fn request_reload() {
    REQUESTED.store(true, Ordering::Relaxed);
}

/// Everything a running plugin was started from. Two that are equal need no restart.
#[derive(Clone, PartialEq)]
struct Stamp {
    entry: crate::lock::LockEntry,
    parts: serde_json::Value,
    command: Vec<FileStamp>,
    beside: Vec<FileStamp>,
}

type FileStamp = (PathBuf, Option<SystemTime>, u64);

impl Stamp {
    fn of(w: &Wanted) -> Self {
        let parts = w
            .pdir
            .as_ref()
            .and_then(|dir| std::fs::read(dir.join("parts.json")).ok())
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            .map(|all| all[&w.name].clone())
            .unwrap_or_default();
        let argv = match builder::claude_dir(w) {
            Some(dir) => crate::claude_code::hook_files(&dir)
                .iter()
                .map(|f| f.to_string_lossy().into_owned())
                .collect(),
            None => builder::lock_argv(w).unwrap_or_default(),
        };
        let files = crate::lazy::code_files(&argv);
        let stamp =
            |(path, meta): (PathBuf, std::fs::Metadata)| (path, meta.modified().ok(), meta.len());
        Self {
            entry: w.entry.clone(),
            parts,
            command: files.command.into_iter().map(stamp).collect(),
            beside: files.beside.into_iter().map(stamp).collect(),
        }
    }
}

/// The name a plugin has in the lock file, and what it was started from.
#[derive(Clone)]
pub struct Installed {
    name: String,
    stamp: Stamp,
}

impl Installed {
    pub(crate) fn of(w: &Wanted) -> Self {
        Self {
            name: w.name.clone(),
            stamp: Stamp::of(w),
        }
    }

    /// The same once the plugin runs. Scripts it wrote beside itself as it
    /// started are not a new version, but another command in its place is.
    pub(crate) fn started(mut self, w: &Wanted) -> Self {
        self.stamp.beside = Stamp::of(w).beside;
        self
    }
}

pub(crate) struct Reloader {
    handler: Option<HostHandler>,
    cwd: PathBuf,
    session: std::sync::Mutex<String>,
    /// Held from reading the running plugins until the new ones are in place.
    pub(crate) gate: tokio::sync::Mutex<Seen>,
}

#[derive(Default)]
pub(crate) struct Seen {
    /// What was last acted on for each name, whether it worked or not. `None`:
    /// the lock file no longer asks for it.
    done: BTreeMap<String, Option<Stamp>>,
    /// The names whose last change did not take effect.
    waiting: BTreeSet<String>,
}

/// A plugin that may refuse what the agent does. The agent can write its files,
/// so only the person decides when another version of it takes over.
fn is_guard(plugin: &dyn Plugin) -> bool {
    let manifest = plugin.manifest();
    manifest.claims("tool/before") || !manifest.required_hooks.is_empty()
}

fn retire(plugin: Arc<dyn Plugin>, reason: &'static str) {
    tokio::spawn(async move { plugin.retire(reason).await });
}

impl Reloader {
    pub(crate) fn new(
        plugins: &[Arc<dyn Plugin>],
        handler: Option<HostHandler>,
        cwd: &Path,
        session: &str,
    ) -> Self {
        let mut seen = Seen::default();
        for plugin in plugins {
            if let Some(Installed { name, stamp }) = plugin.installed() {
                plugin.set_managed();
                seen.done.insert(name, Some(stamp));
            }
        }
        let (wanted, _) = builder::wanted_now(cwd).unwrap_or_default();
        for w in wanted {
            if !seen.done.contains_key(&w.name) {
                seen.done.insert(w.name.clone(), Some(Stamp::of(&w)));
                seen.waiting.insert(w.name);
            }
        }
        Self {
            handler,
            cwd: cwd.to_path_buf(),
            session: std::sync::Mutex::new(session.to_string()),
            gate: tokio::sync::Mutex::new(seen),
        }
    }

    pub(crate) fn repin(&self, session: &str) {
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = session.to_string();
    }

    async fn start(&self, w: &Wanted) -> Result<Arc<dyn Plugin>, String> {
        let started = builder::spawn_lock_plugin(w, &self.handler, false);
        match tokio::time::timeout(START_LIMIT, started).await {
            Ok(Ok(plugin)) => {
                let session = self.session.lock().unwrap_or_else(|e| e.into_inner());
                plugin.set_session_id(&session);
                plugin.set_managed();
                Ok(plugin)
            }
            Ok(Err(Failure::Setup(e))) => Err(e),
            Ok(Err(Failure::Start(e))) => {
                let said = builder::lock_argv(w)
                    .ok()
                    .and_then(|argv| crate::sidecar::last_stderr(&argv[0]));
                Err(said.map_or(e.clone(), |said| format!("{e}\n{said}")))
            }
            Err(_) => Err(format!("it did not answer in {}s", START_LIMIT.as_secs())),
        }
    }

    /// Brings `slots` in line with the lock files. `None`: nothing to say.
    /// `asked` is the person's own `/reload`, which also moves guards and tries
    /// again what failed.
    pub(crate) async fn run(
        &self,
        seen: &mut Seen,
        slots: &mut Vec<Arc<PluginHookAdapter>>,
        asked: bool,
    ) -> Option<Vec<PluginChange>> {
        let asked = REQUESTED.swap(false, Ordering::Relaxed) || asked;
        let (wanted, unreadable) = match builder::wanted_now(&self.cwd) {
            Ok(found) => found,
            Err(e) => {
                log::warn!(target: "gray_plugin", "plugins not reloaded: {e:#}");
                return asked.then(|| {
                    vec![PluginChange {
                        name: "plugins".into(),
                        state: PluginState::Failed {
                            error: format!("{e:#}"),
                            kept: true,
                        },
                    }]
                });
            }
        };
        let mut next: BTreeMap<String, Option<(Stamp, Wanted)>> = seen
            .done
            .iter()
            .filter(|(name, stamp)| stamp.is_some() || seen.waiting.contains(*name))
            .filter(|(name, _)| !unreadable.contains(name))
            .map(|(name, _)| (name.clone(), None))
            .collect();
        for w in wanted {
            next.insert(w.name.clone(), Some((Stamp::of(&w), w)));
        }

        let mut changes = Vec::new();
        for (name, target) in next {
            let stamp = target.as_ref().map(|(stamp, _)| stamp.clone());
            let again = asked && seen.waiting.contains(&name);
            if seen.done.get(&name) == Some(&stamp) && !again {
                continue;
            }
            let at = slots
                .iter()
                .position(|s| s.plugin().installed().is_some_and(|i| i.name == name));
            let running = at.and_then(|at| slots[at].plugin().installed());
            if running.is_some_and(|i| Some(&i.stamp) == stamp.as_ref()) {
                seen.done.insert(name.clone(), stamp);
                seen.waiting.remove(&name);
                builder::set_spawn_outcome(
                    &name,
                    Some(SpawnOutcome {
                        name: name.clone(),
                        error: None,
                    }),
                );
                continue;
            }
            let held = !asked && at.is_some_and(|at| is_guard(slots[at].plugin().as_ref()));
            let state = match (target, at) {
                (None, None) => {
                    seen.done.insert(name.clone(), None);
                    seen.waiting.remove(&name);
                    continue;
                }
                _ if held => PluginState::Held,
                (None, Some(at)) => {
                    crate::set_dynamic_commands(slots[at].name(), &serde_json::Value::Null);
                    retire(slots.remove(at).stop(), "session_end");
                    PluginState::Stopped
                }
                (Some((_, w)), at) => self.take_over(slots, at, &w).await,
            };
            let settled = match (&state, stamp) {
                (PluginState::Running { .. }, _) => slots.iter().find_map(|s| {
                    let installed = s.plugin().installed()?;
                    (installed.name == name).then_some(installed.stamp)
                }),
                (_, stamp) => stamp,
            };
            seen.done.insert(name.clone(), settled);
            match &state {
                PluginState::Held | PluginState::Failed { .. } => seen.waiting.insert(name.clone()),
                _ => seen.waiting.remove(&name),
            };
            builder::set_spawn_outcome(
                &name,
                match &state {
                    PluginState::Stopped => None,
                    PluginState::Failed { error, .. } => Some(Some(error.clone())),
                    _ => Some(None),
                }
                .map(|error| SpawnOutcome {
                    name: name.clone(),
                    error,
                }),
            );
            changes.push(PluginChange { name, state });
        }
        (asked || !changes.is_empty()).then_some(changes)
    }

    async fn take_over(
        &self,
        slots: &mut Vec<Arc<PluginHookAdapter>>,
        at: Option<usize>,
        w: &Wanted,
    ) -> PluginState {
        let kept = at.is_some();
        let plugin = match self.start(w).await {
            Ok(plugin) => plugin,
            Err(error) => return PluginState::Failed { error, kept },
        };
        let manifest = plugin.manifest();
        let taken =
            |(i, s): (usize, &Arc<PluginHookAdapter>)| Some(i) != at && s.name() == manifest.name;
        if slots.iter().enumerate().any(taken) {
            retire(plugin, "session_end");
            return PluginState::Failed {
                error: format!("another plugin is already called {:?}", manifest.name),
                kept,
            };
        }
        let state = PluginState::Running {
            version: manifest.version.clone(),
            replaced: kept,
        };
        let adapter = || {
            Arc::new(PluginHookAdapter::new(
                plugin.clone(),
                self.cwd.to_string_lossy(),
            ))
        };
        match at {
            Some(at) => {
                crate::set_dynamic_commands(slots[at].name(), &serde_json::Value::Null);
                let old = if slots[at].name() == manifest.name {
                    slots[at].replace(plugin)
                } else {
                    let old = slots[at].stop();
                    slots[at] = adapter();
                    old
                };
                retire(old, "upgrade");
            }
            None => {
                slots.push(adapter());
                let interactive = gray_core::agent::INTERACTIVE_SESSION.load(Ordering::Relaxed);
                plugin
                    .on_event(CoreEvent::SessionStart { interactive })
                    .await;
            }
        }
        state
    }
}

/// What the agent has to take over after a change.
pub(crate) fn outcome(
    changes: Vec<PluginChange>,
    slots: &[Arc<PluginHookAdapter>],
) -> PluginReload {
    let manifests: Vec<_> = slots.iter().map(|s| s.plugin().manifest()).collect();
    let (tool_labels, tool_previews) = builder::tool_words(&manifests);
    PluginReload {
        changes,
        hooks: slots.iter().map(|s| s.clone() as _).collect(),
        tool_labels,
        tool_previews,
    }
}

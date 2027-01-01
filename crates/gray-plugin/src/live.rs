use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use async_trait::async_trait;
use gray_core::agent::{PluginHooks, PluginReload, ToolContext, ToolExecutor, ToolOutput};
use gray_core::message::ToolDef;
use gray_tools::{BashTool, Registry};
use serde_json::Value;

use crate::builder::{from_plugins_with, is_live_plugin};
use crate::reload::{Reloader, outcome};
use crate::{HostHandler, Manifest, Plugin, PluginHookAdapter};

type BoxFut<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

/// The tools of a chat: the shell, which stays the same one with its background
/// jobs, and the plugins running now.
pub struct LiveRegistry(Arc<Live>);

struct Live {
    bash: Arc<BashTool>,
    surface: RwLock<Surface>,
    reloader: Option<Reloader>,
    /// What changed since the agent last took it over.
    news: Mutex<Option<PluginReload>>,
}

struct Surface {
    static_: Arc<Registry>,
    slots: Vec<Arc<PluginHookAdapter>>,
}

fn plugins_of(slots: &[Arc<PluginHookAdapter>]) -> Vec<Arc<dyn Plugin>> {
    slots.iter().map(|s| s.plugin()).collect()
}

fn hooks_of(slots: &[Arc<PluginHookAdapter>]) -> Vec<Arc<dyn PluginHooks>> {
    slots.iter().map(|s| s.clone() as _).collect()
}

impl LiveRegistry {
    /// `reload` holds the host handler for plugins started later. Without it the
    /// plugins stay as they are.
    pub fn new(
        plugins: Vec<Arc<dyn Plugin>>,
        cwd: &Path,
        session_id: &str,
        reload: Option<Option<HostHandler>>,
    ) -> Self {
        for p in &plugins {
            p.set_session_id(session_id);
        }
        let reloader = reload.map(|handler| Reloader::new(&plugins, handler, cwd, session_id));
        let bash = Arc::<BashTool>::default();
        let (static_, _) = from_plugins_with(bash.clone(), &plugins);
        let slots: Vec<_> = plugins
            .into_iter()
            .map(|p| Arc::new(PluginHookAdapter::new(p, cwd.to_string_lossy())))
            .collect();
        crate::set_input_hooks(&hooks_of(&slots));
        Self(Arc::new(Live {
            bash,
            surface: RwLock::new(Surface {
                static_: Arc::new(static_),
                slots,
            }),
            reloader,
            news: Mutex::default(),
        }))
    }

    fn read(&self) -> RwLockReadGuard<'_, Surface> {
        self.0.read()
    }

    fn tools(&self) -> Arc<Registry> {
        self.read().static_.clone()
    }

    fn live(&self) -> Vec<Arc<dyn Plugin>> {
        let mut plugins = plugins_of(&self.read().slots);
        plugins.retain(|p| is_live_plugin(p.as_ref()));
        plugins
    }

    pub(crate) fn surface(&self) -> (Arc<Registry>, Vec<Manifest>) {
        let surface = self.read();
        let manifests = surface.slots.iter().map(|s| s.plugin().manifest());
        (surface.static_.clone(), manifests.collect())
    }

    pub(crate) fn hooks(&self) -> Vec<Arc<dyn PluginHooks>> {
        hooks_of(&self.read().slots)
    }

    fn find_live(&self, name: &str) -> Option<Arc<dyn gray_core::agent::Tool>> {
        self.live()
            .iter()
            .flat_map(|p| p.tools())
            .find(|t| t.def().name == name)
    }
}

impl Live {
    fn read(&self) -> RwLockReadGuard<'_, Surface> {
        self.surface.read().unwrap_or_else(PoisonError::into_inner)
    }

    async fn reload(&self, asked: bool) {
        let Some(reloader) = &self.reloader else {
            return;
        };
        let mut seen = reloader.gate.lock().await;
        let mut slots = self.read().slots.clone();
        let Some(changes) = reloader.run(&mut seen, &mut slots, asked).await else {
            return;
        };
        let (static_, _) = from_plugins_with(self.bash.clone(), &plugins_of(&slots));
        crate::set_input_hooks(&hooks_of(&slots));
        let mut reload = outcome(changes, &slots);
        *self.surface.write().unwrap_or_else(PoisonError::into_inner) = Surface {
            static_: Arc::new(static_),
            slots,
        };
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(missed) = news.take() {
            reload.changes.splice(0..0, missed.changes);
        }
        *news = Some(reload);
    }
}

#[async_trait]
impl ToolExecutor for LiveRegistry {
    fn drain_notifications(&self, ctx: &ToolContext) -> Vec<String> {
        self.tools().drain_notifications(ctx)
    }

    fn inject_shell_env(&self, vars: Vec<(String, String)>, path_prepend: Vec<std::path::PathBuf>) {
        self.tools().inject_shell_env(vars, path_prepend);
    }

    async fn reload_plugins(&self, asked: bool) -> Option<PluginReload> {
        self.0.reloader.as_ref()?;
        // In its own task, so that an interrupted reply cannot leave it half done.
        let live = self.0.clone();
        let _ = tokio::spawn(async move { live.reload(asked).await }).await;
        let mut news = self.0.news.lock().unwrap_or_else(PoisonError::into_inner);
        news.take()
    }

    fn repin_session(&self, id: &str) {
        if let Some(reloader) = &self.0.reloader {
            reloader.repin(id);
        }
        for p in plugins_of(&self.read().slots) {
            p.set_session_id(id);
        }
    }

    fn wait_for_notification(
        &self,
        ctx: &ToolContext,
        timeout: std::time::Duration,
    ) -> BoxFut<Option<()>> {
        self.tools().wait_for_notification(ctx, timeout)
    }

    fn has_pending_background(&self, ctx: &ToolContext) -> bool {
        self.tools().has_pending_background(ctx)
    }

    fn background_jobs(&self, ctx: &ToolContext) -> Vec<gray_core::agent::BackgroundJob> {
        self.tools().background_jobs(ctx)
    }

    fn cancel_background(&self, ctx: &ToolContext, id: &str) -> bool {
        self.tools().cancel_background(ctx, id)
    }

    fn has_foreground_command(&self) -> bool {
        self.tools().has_foreground_command()
    }

    fn background_foreground_commands(&self) -> bool {
        self.tools().background_foreground_commands()
    }

    fn running_jobs_note(&self, ctx: &ToolContext) -> Option<String> {
        self.tools().running_jobs_note(ctx)
    }

    fn live_defs(&self) -> Option<Vec<ToolDef>> {
        let mut defs = self.tools().defs();
        for p in self.live() {
            for t in p.tools() {
                let def = t.def();
                if !defs.iter().any(|d| d.name == def.name) {
                    defs.push(def);
                }
            }
        }
        Some(defs)
    }

    fn refresh_live_tools(&self) -> BoxFut<()> {
        Box::pin(async { crate::refresh_dynamic_tools().await })
    }

    fn live_tools_epoch(&self) -> Option<u64> {
        Some(crate::sidecar::tools_change_epoch())
    }

    fn execute(&self, ctx: &ToolContext, name: &str, args: Value) -> BoxFut<ToolOutput> {
        let tools = self.tools();
        if tools.tool_names().iter().any(|n| n == name) {
            return tools.execute(ctx, name, args);
        }
        match self.find_live(name) {
            Some(tool) => {
                let ctx = ctx.clone();
                let name = name.to_string();
                Box::pin(async move {
                    log::info!(target: "gray_tools", "live tool start: {name}");
                    tool.execute(&ctx, args).await
                })
            }
            None => tools.execute(ctx, name, args),
        }
    }
}

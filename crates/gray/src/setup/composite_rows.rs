use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gray_plugin::lock::LockFile;
use gray_plugin::{CompositeRowDecl, CompositeSlotDecl, CompositeSource, ModelSlot, SlotOption};

use crate::setup::variants::{CachedModel, CachedRow};

pub(crate) fn provider_token(list_key: &str) -> String {
    if let Some(pid) = list_key.strip_prefix("plugin:") {
        return pid.replacen(':', "/", 1);
    }
    if list_key
        == crate::setup::normalize_custom_base_url(crate::setup::catalog::GRAY_PORTAL_BASE_URL)
    {
        return crate::setup::catalog::GRAY_PORTAL_ID.to_string();
    }
    if let Ok(catalog) = crate::setup::load_catalog()
        && let Some((id, _)) = catalog
            .iter()
            .find(|(_, p)| crate::setup::normalize_custom_base_url(&p.base_url) == list_key)
    {
        return id.clone();
    }
    crate::setup::catalog::custom_key_id(list_key)
        .replace(|c: char| !(c.is_ascii_alphanumeric() || c == '-'), "-")
}

fn connected_list_keys(home: &Path) -> Option<BTreeSet<String>> {
    let auth = crate::setup::catalog::load_mixed_store(&home.join("auth.json"));
    let customs =
        crate::setup::catalog::load_custom_endpoints_at(&home.join("custom_endpoints.json"));
    let has_registry_token = std::fs::read_to_string(home.join("registry-token.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("token").and_then(|t| t.as_str()).map(str::to_string))
        .is_some_and(|t| !t.is_empty());
    let saved = crate::setup::catalog::load_saved_config_at(&home.join("config.json"));
    if auth.is_empty()
        && customs.is_empty()
        && !has_registry_token
        && saved.provider_id.is_empty()
        && saved.base_url.is_none()
    {
        return None;
    }
    let mut keys = BTreeSet::new();
    for installed in crate::providers::ProviderRegistry::load_cached(home).installed() {
        if auth.contains_key(&installed.auth_ref()) {
            keys.insert(crate::setup::catalog::plugin_models_key(
                &installed.provider_id(),
            ));
        }
    }
    if saved.credential_source == "plugin" && !saved.provider_id.is_empty() {
        keys.insert(crate::setup::catalog::plugin_models_key(&saved.provider_id));
    }
    if has_registry_token || auth.contains_key(crate::setup::catalog::GRAY_PORTAL_ID) {
        keys.insert(crate::setup::normalize_custom_base_url(
            crate::setup::catalog::GRAY_PORTAL_BASE_URL,
        ));
    }
    for ep in &customs {
        let id = crate::setup::catalog::custom_key_id(&ep.base_url);
        if ep.keyless || auth.contains_key(&id) {
            keys.insert(crate::setup::normalize_custom_base_url(&ep.base_url));
        }
    }
    if let Ok(catalog) = crate::setup::load_catalog() {
        for (id, p) in &catalog {
            if auth.contains_key(id) {
                keys.insert(crate::setup::normalize_custom_base_url(&p.base_url));
            }
        }
    }
    if saved.credential_source != "plugin"
        && let Some(url) = saved.base_url.as_deref().filter(|u| !u.is_empty())
    {
        keys.insert(crate::setup::normalize_custom_base_url(url));
    }
    Some(keys)
}

fn plain_rows(rows: &[CachedRow]) -> Vec<(String, String)> {
    rows.iter()
        .filter(|r| !matches!(r, CachedRow::Full(m) if !m.slots.is_empty()))
        .map(|r| r.pair())
        .collect()
}

fn qualified_options(
    list_key: &str,
    own_plain: &[(String, String)],
    lists: &BTreeMap<String, Vec<CachedRow>>,
    connected: Option<&BTreeSet<String>>,
) -> Vec<SlotOption> {
    let mut out: Vec<SlotOption> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |token: &str, row: &(String, String)| {
        let qualified = format!("{token}:{id}", id = row.0);
        if seen.insert(qualified.clone()) {
            out.push(SlotOption {
                id: qualified,
                name: row.1.clone(),
            });
        }
    };
    let allowed = |key: &str| connected.is_none_or(|c| c.contains(key));
    let own_token = provider_token(list_key);
    for row in own_plain {
        push(&own_token, row);
    }
    for (key, rows) in lists {
        if key == list_key || !key.starts_with("plugin:") || !allowed(key) {
            continue;
        }
        let token = provider_token(key);
        for row in &plain_rows(rows) {
            push(&token, row);
        }
    }
    for (key, rows) in lists {
        if key == list_key || key.starts_with("plugin:") || !allowed(key) {
            continue;
        }
        let token = provider_token(key);
        for row in &plain_rows(rows) {
            push(&token, row);
        }
    }
    out
}

fn synthesize(
    decl: &CompositeRowDecl,
    list_key: &str,
    own: &[CachedRow],
    lists: &BTreeMap<String, Vec<CachedRow>>,
    connected: Option<&BTreeSet<String>>,
) -> Option<CachedModel> {
    if own.iter().any(|r| r.id() == decl.id) {
        return None;
    }
    let own_slots: Vec<&CompositeSlotDecl> = decl
        .slots
        .iter()
        .filter(|s| s.source == CompositeSource::Own)
        .collect();
    if own_slots.len() != 1 {
        log::warn!(target: "gray_config",
            "composite row '{}' ignored: needs exactly one own-source slot, found {}",
            decl.id, own_slots.len());
        return None;
    }
    let own_key = own_slots[0].key.clone();
    let own_plain = plain_rows(own);
    if own_plain.is_empty() {
        return None;
    }
    let mut slot_options: Vec<Vec<SlotOption>> = Vec::new();
    for slot in &decl.slots {
        let options = match slot.source {
            CompositeSource::Own => own_plain
                .iter()
                .map(|(id, name)| SlotOption {
                    id: id.clone(),
                    name: name.clone(),
                })
                .collect(),
            CompositeSource::All => qualified_options(list_key, &own_plain, lists, connected),
        };
        if options.is_empty() {
            return None;
        }
        slot_options.push(options);
    }
    Some(CachedModel {
        id: decl.id.clone(),
        name: decl.name.clone(),
        reasoning_efforts: Vec::new(),
        variants: Vec::new(),
        slots: decl
            .slots
            .iter()
            .zip(slot_options)
            .map(|(s, options)| ModelSlot {
                key: s.key.clone(),
                label: s.label.clone(),
                options,
            })
            .collect(),
        declared: false,
        price_cliff_tokens: None,
        own_slot: Some(own_key),
        shared: true,
    })
}

type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn decls_from_lock(
    lock_path: &Path,
    plugins_dir: &Path,
    project: &LockFile,
    read: &mut Vec<(PathBuf, Stamp)>,
) -> Vec<CompositeRowDecl> {
    read.push((lock_path.to_path_buf(), stamp(lock_path)));
    let Ok(lock) = LockFile::load(lock_path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, entry) in &lock.plugins {
        if !gray_plugin::lock::effective_enabled(&lock, project, name) || !entry.enabled {
            continue;
        }
        let path = plugins_dir.join(format!("{name}-manifest.json"));
        read.push((path.clone(), stamp(&path)));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        out.extend(gray_plugin::Manifest::from_result(&v).composite_rows);
    }
    out
}

struct DeclsMemo {
    home: PathBuf,
    project: Option<PathBuf>,
    global: Option<PathBuf>,
    read: Vec<(PathBuf, Stamp)>,
    decls: Vec<CompositeRowDecl>,
}

static DECLS_MEMO: std::sync::Mutex<Option<DeclsMemo>> = std::sync::Mutex::new(None);

fn composite_decls(home: &Path) -> Vec<CompositeRowDecl> {
    let project_path = std::env::current_dir()
        .ok()
        .map(|d| gray_plugin::lock::project_lock_path(&d));
    let global = gray_core::paths::gray_user_home().filter(|g| g != home);
    let mut memo = DECLS_MEMO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = memo.as_ref()
        && m.home == home
        && m.project == project_path
        && m.global == global
        && m.read.iter().all(|(path, was)| stamp(path) == *was)
    {
        return m.decls.clone();
    }
    let mut read = Vec::new();
    if let Some(p) = &project_path {
        read.push((p.clone(), stamp(p)));
    }
    let project = project_path
        .as_deref()
        .and_then(|p| LockFile::load(p).ok())
        .unwrap_or_default();
    let mut out = decls_from_lock(
        &gray_plugin::lock::lock_path(home),
        &home.join("plugins"),
        &project,
        &mut read,
    );
    if let Some(global) = &global {
        out.extend(decls_from_lock(
            &gray_plugin::lock::lock_path(global),
            &global.join("plugins"),
            &project,
            &mut read,
        ));
    }
    *memo = Some(DeclsMemo {
        home: home.to_path_buf(),
        project: project_path,
        global,
        read,
        decls: out.clone(),
    });
    out
}

pub(crate) fn extend_with_composites(home: &Path, list_key: &str, rows: &mut Vec<CachedRow>) {
    if composite_decls(home).is_empty() {
        return;
    }
    let mut lists = crate::setup::context::provider_model_lists(home);
    lists.insert(list_key.to_string(), rows.clone());
    extend_with_composites_in(home, &lists, list_key, rows);
}

pub(crate) fn extend_with_composites_in(
    home: &Path,
    lists: &BTreeMap<String, Vec<CachedRow>>,
    list_key: &str,
    rows: &mut Vec<CachedRow>,
) {
    let decls = composite_decls(home);
    if decls.is_empty() {
        return;
    }
    let connected = connected_list_keys(home);
    for decl in &decls {
        if let Some(model) = synthesize(decl, list_key, rows, lists, connected.as_ref()) {
            rows.push(CachedRow::Full(model));
        }
    }
}

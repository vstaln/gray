use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gray_core::credential::{CredentialEnvelope, CredentialMaterial};

use crate::setup::catalog::{self, AuthEntry, PluginAccount, PluginAuthPool};

pub type StoredCredential = CredentialEnvelope;

#[derive(Clone, Debug)]
pub struct CredentialStore {
    path: PathBuf,
}

pub struct AuthLock {
    _file: File,
}

impl CredentialStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> anyhow::Result<BTreeMap<String, AuthEntry>> {
        validate_path(&self.path)?;
        let mut map = catalog::load_mixed_store_strict(&self.path)?;
        for entry in map.values_mut() {
            if let AuthEntry::Plugin(env) = entry.clone() {
                *entry = AuthEntry::PluginPool(PluginAuthPool::from_envelope(&env));
            }
        }
        Ok(map)
    }

    pub fn migrate_to_v2(&self) -> anyhow::Result<bool> {
        let _lock = self.lock()?;
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(body) => body,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if !v1_entries(&raw) {
            return Ok(false);
        }
        self.backup_v1()?;
        let map = self.load()?;
        self.replace_locked(&map)?;
        Ok(true)
    }

    fn backup_v1(&self) -> anyhow::Result<()> {
        let bak = self.path.with_file_name("auth.json.v1.bak");
        if !bak.exists() {
            std::fs::copy(&self.path, &bak)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o600));
            }
        }
        Ok(())
    }

    pub fn replace(&self, next: &BTreeMap<String, AuthEntry>) -> anyhow::Result<()> {
        let _lock = self.lock()?;
        self.replace_locked(next)
    }

    pub(crate) fn replace_locked(&self, next: &BTreeMap<String, AuthEntry>) -> anyhow::Result<()> {
        if next.values().any(|e| matches!(e, AuthEntry::PluginPool(_)))
            && let Ok(raw) = std::fs::read_to_string(&self.path)
            && v1_entries(&raw)
        {
            let _ = self.backup_v1();
        }
        let value = serde_json::to_value(next)?;
        if serde_json::to_vec(&value)?.len() > MAX_AUTH_BYTES {
            anyhow::bail!("auth store exceeds the maximum size");
        }
        validate_path(&self.path)?;
        crate::util::atomic_write_json(&self.path, &value)
    }

    pub(crate) fn migrate_chatgpt_plan(
        &self,
        installed: &crate::providers::registry::InstalledProvider,
    ) -> anyhow::Result<()> {
        let old = crate::providers::registry::LEGACY_CHATGPT_AUTH;
        let new = installed.auth_ref();
        let store = self.load()?;
        if store.contains_key(&new) || !store.contains_key(old) {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut store = self.load()?;
        if !store.contains_key(&new)
            && let Some(AuthEntry::PluginPool(mut pool)) = store.get(old).cloned()
            && pool.plugin == "chatgpt"
            && pool.provider == installed.provider.id
            && pool.auth_method == installed.auth_method.id
            && pool
                .accounts
                .iter()
                .all(|account| account.profile_binding == installed.profile_binding)
        {
            pool.plugin = installed.plugin.clone();
            store.insert(new, AuthEntry::PluginPool(pool));
            store.remove(old);
            self.replace_locked(&store)?;
        }
        Ok(())
    }

    pub fn put_plugin(
        &self,
        value: StoredCredential,
    ) -> anyhow::Result<BTreeMap<String, AuthEntry>> {
        let auth_ref = plugin_auth_ref(&value)?;
        let _lock = self.lock()?;
        let mut store = self.load()?;
        match store.get_mut(&auth_ref) {
            Some(AuthEntry::PluginPool(pool)) => {
                let label = pool.selected.clone().unwrap_or_else(|| "default".into());
                match pool.accounts.iter_mut().find(|a| a.label == label) {
                    Some(a) => {
                        a.profile_binding = value.profile_binding.clone();
                        a.credential = value.credential.clone();
                        a.cooldown_until = 0;
                        a.last_error = None;
                    }
                    None => pool.accounts.push(PluginAccount {
                        label,
                        profile_binding: value.profile_binding.clone(),
                        credential: value.credential.clone(),
                        email: None,
                        added_at: gray_core::time::now_secs(),
                        cooldown_until: 0,
                        last_error: None,
                        request_count: 0,
                        last_used_at: 0,
                    }),
                }
            }
            _ => {
                store.insert(auth_ref, AuthEntry::Plugin(value));
            }
        }
        self.replace_locked(&store)?;
        Ok(store)
    }

    pub fn read_plugin(&self, auth_ref: &str) -> anyhow::Result<Option<StoredCredential>> {
        Ok(self.load()?.get(auth_ref).and_then(|entry| match entry {
            AuthEntry::Plugin(value) => Some(value.clone()),
            AuthEntry::PluginPool(pool) => pick_account(auth_ref, pool)
                .map(|(_, a)| a)
                .or_else(|| pool.accounts.first())
                .map(|a| pool.envelope_for(a)),
            _ => None,
        }))
    }

    pub fn serving_plugin(
        &self,
        auth_ref: &str,
    ) -> anyhow::Result<Option<(String, StoredCredential)>> {
        let store = self.load()?;
        let Some(entry) = store.get(auth_ref) else {
            return Ok(None);
        };
        Ok(match entry {
            AuthEntry::Plugin(value) => Some(("default".to_string(), value.clone())),
            AuthEntry::PluginPool(pool) => pick_account(auth_ref, pool)
                .map(|(label, a)| (label.to_string(), pool.envelope_for(a))),
            _ => None,
        })
    }

    pub fn pool_reset_secs(&self, auth_ref: &str) -> anyhow::Result<Option<u64>> {
        let store = self.load()?;
        let now = gray_core::time::now_secs();
        Ok(match store.get(auth_ref) {
            Some(AuthEntry::PluginPool(pool)) if !pool.accounts.is_empty() => {
                let earliest = pool
                    .accounts
                    .iter()
                    .map(|a| a.cooldown_until)
                    .filter(|u| *u > now)
                    .min();
                earliest.map(|u| u.saturating_sub(now))
            }
            _ => None,
        })
    }

    pub fn replace_plugin_if_bound(
        &self,
        auth_ref: &str,
        expected_binding: &str,
        next: CredentialMaterial,
        account_label: Option<String>,
    ) -> anyhow::Result<BTreeMap<String, AuthEntry>> {
        let _lock = self.lock()?;
        let mut store = self.load()?;
        let label = account_label.unwrap_or_else(|| match store.get(auth_ref) {
            Some(AuthEntry::PluginPool(pool)) => pool
                .selected
                .clone()
                .unwrap_or_else(|| "default".to_string()),
            _ => "default".to_string(),
        });
        let Some(entry) = store.get_mut(auth_ref) else {
            anyhow::bail!("plugin credential is not installed");
        };
        match entry {
            AuthEntry::Plugin(current) => {
                if current.profile_binding != expected_binding {
                    anyhow::bail!("plugin credential profile binding changed");
                }
                let replacement = StoredCredential {
                    version: current.version,
                    plugin: current.plugin.clone(),
                    provider: current.provider.clone(),
                    auth_method: current.auth_method.clone(),
                    profile_binding: current.profile_binding.clone(),
                    credential: next,
                };
                *entry = AuthEntry::Plugin(replacement);
            }
            AuthEntry::PluginPool(pool) => {
                let Some(a) = pool.accounts.iter_mut().find(|a| a.label == label) else {
                    anyhow::bail!("plugin account {label:?} is not installed");
                };
                if a.profile_binding != expected_binding {
                    anyhow::bail!("plugin credential profile binding changed");
                }
                a.credential = next;
            }
            _ => anyhow::bail!("plugin credential is not installed"),
        }
        self.replace_locked(&store)?;
        let store = store.clone();
        Ok(store)
    }

    pub fn remove(&self, key: &str) -> anyhow::Result<bool> {
        let _lock = self.lock()?;
        let mut store = self.load()?;
        let removed = store.remove(key).is_some();
        if removed {
            self.replace_locked(&store)?;
        }
        Ok(removed)
    }

    pub fn drop_account(&self, key: &str, label: &str) -> anyhow::Result<usize> {
        let _lock = self.lock()?;
        let mut store = self.load()?;
        let left = match store.get_mut(key) {
            Some(AuthEntry::PluginPool(pool)) => {
                pool.accounts.retain(|a| a.label != label);
                if pool.selected.as_deref() == Some(label) {
                    pool.selected = None;
                }
                pool.accounts.len()
            }
            _ => 0,
        };
        if left == 0 {
            store.remove(key);
        }
        self.replace_locked(&store)?;
        Ok(left)
    }

    pub(crate) fn lock(&self) -> anyhow::Result<AuthLock> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        #[cfg(unix)]
        let existed = parent.symlink_metadata().is_ok();
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        if !existed {
            std::fs::set_permissions(parent, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        }
        validate_parent(parent)?;
        let lock_path = self.path.with_extension("json.lock");
        validate_path(&lock_path)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&lock_path)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(AuthLock { _file: file }),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!("auth store lock timeout"),
                Err(std::fs::TryLockError::Error(e)) => {
                    anyhow::bail!("auth store lock unavailable: {e}")
                }
            }
        }
    }
}

const MAX_AUTH_BYTES: usize = 4 * 1024 * 1024;

fn v1_entries(raw: &str) -> bool {
    if !raw.contains("\"plugin:") {
        return false;
    }
    let Ok(values) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(raw) else {
        return false;
    };
    values.iter().any(|(k, v)| {
        k.starts_with("plugin:")
            && v.is_object()
            && v.get("credential").is_some()
            && v.get("accounts").is_none()
    })
}

fn plugin_auth_ref(value: &StoredCredential) -> anyhow::Result<String> {
    let auth_ref = format!(
        "plugin:{}:{}:{}",
        value.plugin, value.provider, value.auth_method
    );
    if value.plugin.is_empty()
        || value.provider.is_empty()
        || value.auth_method.is_empty()
        || value.plugin.contains(':')
        || value.provider.contains(':')
        || value.auth_method.contains(':')
    {
        anyhow::bail!("invalid plugin credential identity");
    }
    Ok(auth_ref)
}

fn validate_path(path: &Path) -> anyhow::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    validate_parent(parent)?;
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        anyhow::bail!("auth path is not a regular file");
    }
    if metadata.len() > MAX_AUTH_BYTES as u64 {
        anyhow::bail!("auth store exceeds the maximum size");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            anyhow::bail!("auth store permissions are too open");
        }
        if metadata.nlink() != 1 {
            anyhow::bail!("auth store has multiple hard links");
        }
    }
    Ok(())
}

fn validate_parent(parent: &Path) -> anyhow::Result<()> {
    let metadata = std::fs::symlink_metadata(parent)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        anyhow::bail!("auth parent is not a directory");
    }
    Ok(())
}

fn pick_account<'a>(
    auth_ref: &str,
    pool: &'a PluginAuthPool,
) -> Option<(&'a str, &'a PluginAccount)> {
    let slots: Vec<catalog::PoolSlot<'_>> = pool
        .accounts
        .iter()
        .map(|a| catalog::PoolSlot {
            label: &a.label,
            cooldown_until: a.cooldown_until,
            last_used_at: a.last_used_at,
        })
        .collect();
    let own = super::chat_account::chosen(auth_ref);
    let selected = own.as_deref().or(pool.selected.as_deref());
    let picked = catalog::pick_from_pool(selected, &pool.strategy, &slots)?;
    pool.accounts
        .iter()
        .find(|a| a.label == picked.label)
        .map(|a| (a.label.as_str(), a))
}

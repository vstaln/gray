use super::*;

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct ProviderMeta {
    #[serde(default)]
    pub catalog: crate::setup::catalog::Catalog,
    #[serde(default)]
    pub popular: Vec<PopularProvider>,
    #[serde(default)]
    pub env_keys: std::collections::BTreeMap<String, EnvKeyMeta>,
    #[serde(default)]
    pub local_endpoints: Vec<LocalEndpoint>,
    #[serde(default)]
    pub key_check: KeyCheckMeta,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct PopularProvider {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sublabel: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub no_auth: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct EnvKeyMeta {
    #[serde(default)]
    pub vars: Vec<String>,
    #[serde(default)]
    pub key_url: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct LocalEndpoint {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct KeyCheckMeta {
    #[serde(default)]
    pub url_hosts: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub anthropic_hosts: Vec<String>,
    #[serde(default)]
    pub reject_400_hosts: Vec<String>,
}

pub(super) const PROVIDER_META_SNAPSHOT: &str = include_str!("../../../../assets/providers.json");

pub(super) static EMBEDDED_PROVIDER_META: std::sync::OnceLock<std::sync::Arc<ProviderMeta>> =
    std::sync::OnceLock::new();

pub(super) fn embedded_provider_meta() -> std::sync::Arc<ProviderMeta> {
    std::sync::Arc::clone(EMBEDDED_PROVIDER_META.get_or_init(|| {
        std::sync::Arc::new(serde_json::from_str(PROVIDER_META_SNAPSHOT).unwrap_or_default())
    }))
}

pub(crate) fn load_provider_meta_at(path: &std::path::Path) -> Option<ProviderMeta> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub(super) fn backfill(mut meta: ProviderMeta) -> Option<ProviderMeta> {
    if meta.catalog.is_empty() {
        return None;
    }
    let embedded = embedded_provider_meta();
    // The downloaded list wins, and the built-in one fills its gaps.
    for (id, row) in &embedded.catalog {
        meta.catalog
            .entry(id.clone())
            .or_insert_with(|| row.clone());
    }
    if meta.popular.is_empty() {
        meta.popular = embedded.popular.clone();
    }
    for (id, row) in &embedded.env_keys {
        meta.env_keys
            .entry(id.clone())
            .or_insert_with(|| row.clone());
    }
    if meta.local_endpoints.is_empty() {
        meta.local_endpoints = embedded.local_endpoints.clone();
    }
    if meta.key_check.url_hosts.is_empty()
        && meta.key_check.anthropic_hosts.is_empty()
        && meta.key_check.reject_400_hosts.is_empty()
    {
        meta.key_check = embedded.key_check.clone();
    }
    Some(meta)
}

pub(super) fn provider_meta_cache_path() -> Option<std::path::PathBuf> {
    crate::setup::catalog::gray_home()
        .ok()
        .map(|h| h.join("cache").join("providers.json"))
}

pub(super) static PROVIDER_META: std::sync::OnceLock<
    std::sync::RwLock<std::sync::Arc<ProviderMeta>>,
> = std::sync::OnceLock::new();

pub(super) fn provider_meta_cell() -> &'static std::sync::RwLock<std::sync::Arc<ProviderMeta>> {
    PROVIDER_META.get_or_init(|| {
        let disk = provider_meta_cache_path()
            .and_then(|p| load_provider_meta_at(&p))
            .and_then(backfill);
        std::sync::RwLock::new(disk.map_or_else(embedded_provider_meta, std::sync::Arc::new))
    })
}

pub fn provider_meta() -> std::sync::Arc<ProviderMeta> {
    provider_meta_cell()
        .read()
        .map(|g| std::sync::Arc::clone(&g))
        .unwrap_or_else(|_| embedded_provider_meta())
}

pub(super) fn apply_provider_meta(meta: ProviderMeta) -> usize {
    let Some(meta) = backfill(meta) else {
        return 0;
    };
    let n = meta.catalog.len();
    if let Ok(mut g) = provider_meta_cell().write() {
        *g = std::sync::Arc::new(meta);
    }
    n
}

pub async fn fetch_provider_metadata() -> usize {
    load_catalog(
        "providers.json",
        "https://gray.alignment.id/models/providers.json",
        apply_provider_meta,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_downloaded_list_keeps_the_providers_gray_ships_with() {
        let downloaded: ProviderMeta = serde_json::from_str(
            r#"{"catalog": {"deepseek": {"name": "Moved", "base_url": "https://new.example/v1"}}}"#,
        )
        .unwrap();
        let meta = backfill(downloaded).unwrap();
        let nous = &meta.catalog["nous"];
        assert_eq!(nous.base_url, "https://inference-api.nousresearch.com/v1");
        assert_eq!(meta.env_keys["nous"].vars, ["NOUS_API_KEY"]);
        assert_eq!(meta.catalog["deepseek"].name, "Moved");
        assert!(backfill(ProviderMeta::default()).is_none());
    }
}

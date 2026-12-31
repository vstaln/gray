use super::*;

pub(crate) struct PaneProvider {
    pub(crate) item: ConnectItem,
    pub(crate) list_key: String,
    pub(crate) connected: bool,
    pub(super) native_connected: bool,
    pub(crate) removable: bool,
    pub(crate) installed: Option<InstalledProvider>,
    pub(crate) detected: bool,
    pub(crate) pending: bool,
    pub(crate) install: Option<String>,
}

impl PaneProvider {
    pub(crate) fn list_key(item: &ConnectItem) -> String {
        match &item.auth {
            ConnectAuth::Plugin { .. } => plugin_models_key(&item.id),
            _ => item.base_url.clone(),
        }
    }

    pub(crate) fn adoptable(&self, keys: &BTreeMap<String, String>) -> bool {
        self.install.is_none()
            && (self.connected || self.item.no_auth || keys.contains_key(&self.item.id))
    }

    pub(crate) fn key(&self, keys: &BTreeMap<String, String>, config: &Config) -> Option<String> {
        keys.get(&self.item.id)
            .cloned()
            .or_else(|| {
                provider_is_active(self, config)
                    .then(|| config.api_key.clone())
                    .flatten()
            })
            .filter(|k| !k.is_empty())
    }
}

pub(super) fn fetch_provider_index() -> Option<gray_pkg::index::Index> {
    let client = gray_pkg::fetch::client().ok()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let secs = std::time::Duration::from_secs(5);
        if let Ok(Ok(index)) =
            tokio::time::timeout(secs, gray_pkg::index::fetch_hub_index(&client)).await
        {
            return Some(index);
        }
        tokio::time::timeout(secs, gray_pkg::index::fetch_index(&client))
            .await
            .ok()?
            .ok()
    })
}

pub(crate) fn build_rail(
    config: &Config,
    ollama: bool,
    index: Option<&gray_pkg::index::Index>,
) -> (Vec<PaneProvider>, BTreeMap<String, String>) {
    let catalog = catalog::load_catalog().unwrap_or_default();
    let home = crate::setup::catalog::gray_home().ok();
    let providers = home
        .as_ref()
        .map(|home| ProviderRegistry::load_cached(home).installed())
        .unwrap_or_default();
    let mut customs = load_custom_endpoints();
    let mut items = build_connect_items(&catalog, &providers, &customs);
    let base = normalize_custom_base_url(&config.base_url);
    let listed = config.credential_source == "plugin"
        || items.iter().any(|i| {
            !matches!(i.auth, ConnectAuth::Plugin { .. })
                && normalize_custom_base_url(&i.base_url) == base
        });
    let unsaved = (config.model.is_some() && !listed).then(|| catalog::custom_key_id(&base));
    if unsaved.is_some() {
        customs.push(catalog::CustomEndpoint {
            name: catalog::custom_display_name(&base),
            base_url: base,
            keyless: config.api_key.as_deref().unwrap_or_default().is_empty(),
        });
        items = build_connect_items(&catalog, &providers, &customs);
    }
    let mut auth = load_connect_auth();
    let registry_token = catalog::load_registry_token();
    if let Some(token) = registry_token.clone() {
        auth.entry(catalog::GRAY_PORTAL_ID.to_string())
            .or_insert(AuthEntry::Key(token));
    }
    let detected = detect_connect_candidates(ollama, |k| std::env::var(k).ok());
    sort_connect_items(&mut items, config, &auth, &detected);
    let mut keys = load_auth_keys();
    if let Some(token) = registry_token {
        keys.entry(catalog::GRAY_PORTAL_ID.to_string())
            .or_insert(token);
    }

    let mut rail: Vec<PaneProvider> = items
        .into_iter()
        .map(|item| {
            let installed = match &item.auth {
                ConnectAuth::Plugin { .. } => providers
                    .iter()
                    .find(|p| p.provider_id() == item.id)
                    .cloned(),
                _ => None,
            };
            PaneProvider {
                connected: item.is_connected(config, &auth),
                native_connected: false,
                removable: unsaved.as_ref() != Some(&item.id)
                    && super::super::connect::is_removable(&item, config, &auth),
                list_key: PaneProvider::list_key(&item),
                detected: detected.contains_key(&item.id),
                pending: false,
                installed,
                install: None,
                item,
            }
        })
        .collect();

    if let (Some(index), Some(home)) = (index, home.as_ref()) {
        let installed_names = crate::plugin_cli::installed_names(home);
        for (key, entry) in &index.plugins {
            if installed_names.contains(key.as_str()) || entry.providers.is_empty() {
                continue;
            }
            rail.push(PaneProvider {
                item: ConnectItem {
                    id: format!("plugin:{key}"),
                    name: entry
                        .providers
                        .first()
                        .map(|d| d.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| key.clone()),
                    sublabel: "(not installed)".to_string(),
                    base_url: String::new(),
                    no_auth: false,
                    auth: ConnectAuth::None,
                },
                list_key: format!("plugin:{key}"),
                connected: false,
                native_connected: false,
                removable: false,
                installed: None,
                detected: false,
                pending: false,
                install: Some(key.to_string()),
            });
        }
    }
    (rail, keys)
}

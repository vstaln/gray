use super::*;

#[derive(Default)]
pub(super) struct PaneEfforts {
    pub(super) stepped: HashMap<String, &'static str>,
}

impl PaneEfforts {
    pub(super) fn key(p: &PaneProvider, model: &str) -> String {
        format!("{}\u{1f}{model}", p.list_key)
    }

    pub(super) fn shown(
        &self,
        scoped: &Config,
        saved: &SavedConfig,
        p: &PaneProvider,
        model: &str,
    ) -> Option<&'static str> {
        let levels = row_levels(&p.list_key, model, false, &Parts::new());
        let initial = initial_effort_in(&p.list_key, scoped, saved, model, &levels)?;
        let want = self
            .stepped
            .get(&Self::key(p, model))
            .copied()
            .unwrap_or(initial);
        if levels.contains(&want) {
            Some(want)
        } else {
            super::super::variants::clamp_to_levels(&levels, want).or(Some(initial))
        }
    }

    pub(super) fn was_stepped(&self, p: &PaneProvider, model: &str) -> bool {
        self.stepped.contains_key(&Self::key(p, model))
    }

    pub(super) fn step(
        &mut self,
        scoped: &Config,
        saved: &SavedConfig,
        p: &PaneProvider,
        model: &str,
        forward: bool,
    ) -> bool {
        let Some(cur) = self.shown(scoped, saved, p, model) else {
            return false;
        };
        let levels = row_levels(&p.list_key, model, false, &Parts::new());
        let pos = levels.iter().position(|l| *l == cur).unwrap_or(0);
        let next = if forward {
            (pos + 1).min(levels.len().saturating_sub(1))
        } else {
            pos.saturating_sub(1)
        };
        match levels.get(next) {
            Some(level) if next != pos || levels.get(pos) != Some(&cur) => {
                self.stepped.insert(Self::key(p, model), level);
                true
            }
            _ => false,
        }
    }
}

pub(super) fn is_composite(scope: &str, model: &str) -> bool {
    super::super::variants::row_shape(scope, model).is_some_and(|s| s.is_composite())
}

pub(super) fn start_row(scope: &str, models: &[(String, String)], active: Option<&str>) -> usize {
    active
        .and_then(|cur| models.iter().position(|(id, _)| id == cur))
        .or_else(|| models.iter().position(|(id, _)| !is_composite(scope, id)))
        .unwrap_or(0)
}

pub(crate) struct SavedLists {
    pub(super) home: std::path::PathBuf,
    lists: BTreeMap<String, Vec<super::super::variants::CachedRow>>,
}

impl SavedLists {
    pub(crate) fn load() -> Option<Self> {
        let home = catalog::gray_home().ok()?;
        let lists = super::super::context::provider_model_lists(&home);
        Some(Self { home, lists })
    }

    pub(crate) fn models(
        &self,
        saved: &SavedConfig,
        list_key: &str,
        sort_base: &str,
    ) -> Vec<(String, String)> {
        let mut models =
            super::super::context::provider_model_list_in(&self.home, &self.lists, list_key);
        saved.sort_models(list_key, sort_base, &mut models);
        models
    }
}

pub(crate) fn cached_models(
    lists: Option<&SavedLists>,
    saved: &SavedConfig,
    list_key: &str,
    base_url: &str,
) -> Vec<(String, String)> {
    let load = |key: &str| match lists {
        Some(l) => l.models(saved, key, base_url),
        None => saved_models_for(key, base_url),
    };
    let mut models = load(list_key);
    if models.is_empty() {
        let alt = normalize_custom_base_url(base_url);
        if alt != list_key {
            models = load(&alt);
        }
    }
    models
}

pub(super) fn models_for<'a>(
    p: &PaneProvider,
    cache: &'a mut HashMap<String, Vec<(String, String)>>,
    lists: Option<&SavedLists>,
    saved: &SavedConfig,
    viewed: &mut String,
) -> &'a [(String, String)] {
    if *viewed != p.list_key {
        viewed.clone_from(&p.list_key);
        let fresh = cached_models(lists, saved, &p.list_key, &p.item.base_url);
        cache.entry(p.list_key.clone()).or_insert(fresh);
    }
    cache
        .entry(p.list_key.clone())
        .or_insert_with(|| cached_models(lists, saved, &p.list_key, &p.item.base_url))
        .as_slice()
}

pub(in crate::setup) fn fast_wire(
    scope: &str,
    model: &str,
    effort: Option<&str>,
    models: &[(String, String)],
    parts: &Parts,
) -> Option<String> {
    match super::super::variants::row_shape(scope, model) {
        Some(shape) if shape.is_unconstrained() => {
            let parts = selection_parts(&shape, parts);
            let own = shape.own_model(&parts)?;
            fast_wire(scope, own, effort, models, &Parts::new())
        }
        Some(shape) if !shape.variants.is_empty() => {
            let parts = selection_parts(&shape, parts);
            super::super::variants::has_variant(&shape.variants, true, &parts)
                .then(|| {
                    super::super::variants::resolve_variant(&shape.variants, effort, true, &parts)
                })
                .flatten()
                .map(|v| v.id.clone())
        }
        _ => compose_fast_model(model, effort, models),
    }
}

pub(in crate::setup) fn has_fast(
    scope: &str,
    model: &str,
    levels: &[&str],
    models: &[(String, String)],
) -> bool {
    std::iter::once(None)
        .chain(levels.iter().copied().map(Some))
        .any(|effort| fast_wire(scope, model, effort, models, &Parts::new()).is_some())
}

fn active_fast_wire(config: &Config) -> Option<String> {
    let scope = super::super::variants::models_scope(config);
    let rows = super::super::model_modal::canonical_model_rows(config);
    fast_wire(
        &scope,
        config.model.as_deref()?,
        config.thinking_effort.as_deref(),
        &rows,
        &config.model_parts,
    )
}

pub(crate) fn runs_fast(config: &Config) -> bool {
    config.fast_mode == Some(true) && active_fast_wire(config).is_some()
}

pub(crate) fn offers_fast(config: &Config) -> bool {
    active_fast_wire(config).is_some()
}

pub(crate) fn model_label<'a>(id: &'a str, name: &'a str) -> &'a str {
    if name.is_empty() { id } else { name }
}

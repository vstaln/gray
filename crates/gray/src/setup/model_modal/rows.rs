use super::*;

pub(crate) fn head_first<'a>(
    list: &[&'a (String, String)],
    head: &[String],
) -> Vec<&'a (String, String)> {
    let mut out = Vec::with_capacity(list.len());
    for h in head {
        if let Some(entry) = list.iter().find(|(id, _)| id == h) {
            out.push(*entry);
        }
    }
    out.extend(
        list.iter()
            .copied()
            .filter(|(id, _)| !head.iter().any(|h| h == id)),
    );
    out
}

pub(crate) fn is_composite_id(scope: &str, id: &str) -> bool {
    super::super::variants::row_shape(scope, id).is_some_and(|s| s.is_composite())
}

pub(crate) fn composites_first<'a>(
    scope: &str,
    list: &[&'a (String, String)],
) -> Vec<&'a (String, String)> {
    let (mut out, plain): (Vec<_>, Vec<_>) = list
        .iter()
        .copied()
        .partition(|(id, _)| is_composite_id(scope, id));
    out.extend(plain);
    out
}

pub(crate) struct RowOrder<'a> {
    pub(crate) ordered: Vec<&'a (String, String)>,
    pub(crate) lead: usize,
    pub(crate) sep: usize,
    pub(crate) div_at: usize,
    pub(crate) all_head: bool,
}

pub(crate) fn picker_row_order<'a>(
    scope: &str,
    matched: &[&'a (String, String)],
    models: &[(String, String)],
    current: Option<&str>,
    recents: &[String],
    curated: Option<&[String]>,
    filter_empty: bool,
) -> RowOrder<'a> {
    let lead = matched
        .iter()
        .filter(|(id, _)| is_composite_id(scope, id))
        .count();
    let mut ordered = composites_first(scope, matched);
    let mut plain = ordered.split_off(lead);
    let sep = recent_prefix_len(current, recents, plain.iter().map(|(id, _)| id.as_str()));
    let mut all_head = false;
    let mut div_at = sep;
    if sep == 0 && filter_empty {
        let head: Vec<String> = super::super::recommend::recommended_ids(
            models,
            curated,
            super::super::context::model_meta,
            RECOMMENDED_HEAD,
        )
        .into_iter()
        .filter(|id| !is_composite_id(scope, id))
        .collect();
        plain = head_first(&plain, &head);
        if !head.is_empty() && head.len() < plain.len() {
            div_at = head.len();
            all_head = true;
        }
    }
    ordered.extend(plain);
    RowOrder {
        ordered,
        lead,
        sep,
        div_at,
        all_head,
    }
}

pub(crate) fn effort_owner(
    scope: &str,
    model: &str,
    parts: &super::super::variants::Parts,
) -> String {
    let Some(shape) = super::super::variants::row_shape(scope, model).filter(|s| {
        s.is_composite()
            && (s.is_unconstrained() || s.variants.iter().all(|v| v.effort.is_none()))
    }) else {
        return model.to_string();
    };
    let parts = selection_parts(&shape, parts);
    if let Some(own) = shape.own_model(&parts) {
        return own.to_string();
    }
    super::super::variants::resolve_variant(&shape.variants, None, false, &parts)
        .map_or_else(|| model.to_string(), |v| v.id.clone())
}

pub(crate) fn row_levels(
    scope: &str,
    model: &str,
    fast: bool,
    parts: &super::super::variants::Parts,
) -> Vec<&'static str> {
    if let Some(shape) = super::super::variants::row_shape(scope, model)
        && (shape.is_unconstrained() || !shape.variants.is_empty())
    {
        let owner = effort_owner(scope, model, parts);
        if owner != model {
            return row_levels(scope, &owner, fast, &super::super::variants::Parts::new());
        }
        let parts = selection_parts(&shape, parts);
        return super::super::variants::variant_levels(&shape.variants, fast, &parts);
    }
    super::super::context::supported_thinking_levels(scope, model)
        .iter()
        .map(|(l, _)| *l)
        .collect()
}

pub(super) fn has_declared_variants(scope: &str, model: &str) -> bool {
    super::super::variants::row_shape(scope, model).is_some_and(|s| !s.variants.is_empty())
}

pub(crate) fn initial_effort_in(
    scope: &str,
    config: &Config,
    saved: &SavedConfig,
    model: &str,
    levels: &[&'static str],
) -> Option<&'static str> {
    if levels.len() <= 1 {
        return None;
    }
    let live = (config.model.as_deref() == Some(model)
        || std::env::var_os("GRAY_THINKING_EFFORT").is_some())
    .then(|| config.thinking_effort.clone())
    .flatten();
    let want = live
        .or_else(|| {
            saved.remembered_effort(&crate::setup::effort_memory_key(
                &config.provider_id,
                &config.base_url,
                model,
            ))
        })
        .unwrap_or_else(|| "high".to_string());
    if has_declared_variants(scope, model) {
        super::super::variants::clamp_to_levels(levels, &want)
    } else {
        Some(super::super::context::clamp_thinking_level(
            scope, model, &want,
        ))
    }
}

pub(crate) fn commit_row_effort(
    config: &mut Config,
    saved: &mut SavedConfig,
    shown: Option<&str>,
    stepped: bool,
) {
    config.fast_mode = saved.fast_for(&crate::setup::context::limits_key(config));
    crate::setup::context::apply_model_limits(config, saved);
    match shown {
        Some(eff) if stepped || std::env::var_os("GRAY_THINKING_EFFORT").is_none() => {
            config.thinking_effort = Some(eff.to_string());
            saved.remember_effort(
                &crate::setup::effort_memory_key(
                    &config.provider_id,
                    &config.base_url,
                    config.model.as_deref().unwrap_or_default(),
                ),
                eff,
            );
        }
        _ => super::super::provider_auth::apply_connection_effort(config, saved),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PickerToggles {
    pub(crate) fast: bool,
    pub(crate) show_reasoning: bool,
    pub(super) opened_fast: bool,
    pub(super) opened_show: bool,
}

impl PickerToggles {
    pub(crate) fn from_config(config: &Config) -> Self {
        let fast = config.fast_mode == Some(true);
        let show_reasoning = config.show_reasoning.unwrap_or(true);
        Self {
            fast,
            show_reasoning,
            opened_fast: fast,
            opened_show: show_reasoning,
        }
    }

    pub(crate) fn toggle_fast(&mut self, supported: bool) {
        if supported || self.fast {
            self.fast = !self.fast;
        }
    }

    pub(crate) fn toggle_reasoning(&mut self) {
        self.show_reasoning = !self.show_reasoning;
    }

    pub(crate) fn commit(&self, config: &mut Config, saved: &mut SavedConfig) {
        if self.fast != self.opened_fast {
            config.fast_mode = Some(self.fast);
            saved.remember_fast(&crate::setup::context::limits_key(config), self.fast);
        }
        if self.show_reasoning != self.opened_show {
            config.show_reasoning = Some(self.show_reasoning);
            saved.show_reasoning = Some(self.show_reasoning);
        }
    }
}

pub(super) fn effort_label(level: &str) -> String {
    super::super::variants::effort_word(level)
}

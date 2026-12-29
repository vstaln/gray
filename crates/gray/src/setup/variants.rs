use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock, RwLock};

use gray_plugin::{ModelSlot, ModelVariant};
use serde::{Deserialize, Serialize};

pub(crate) type Parts = BTreeMap<String, String>;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RowShape {
    #[serde(default)]
    pub variants: Vec<ModelVariant>,
    #[serde(default)]
    pub slots: Vec<ModelSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_slot: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

impl RowShape {
    pub(crate) fn is_composite(&self) -> bool {
        !self.slots.is_empty()
    }

    pub(crate) fn is_unconstrained(&self) -> bool {
        self.own_slot.is_some() && self.variants.is_empty()
    }

    pub(crate) fn own_model<'a>(&self, parts: &'a Parts) -> Option<&'a str> {
        let key = self.own_slot.as_deref()?;
        parts.get(key).map(String::as_str)
    }

    pub(crate) fn option_name(&self, key: &str, option: &str) -> Option<&str> {
        self.slots
            .iter()
            .find(|s| s.key == key)?
            .options
            .iter()
            .find(|o| o.id == option)
            .map(|o| o.name.as_str())
    }

    pub(crate) fn serves(&self, parts: &Parts) -> bool {
        if self.is_unconstrained() {
            return !self.slots.is_empty()
                && self.slots.iter().all(|s| {
                    parts
                        .get(&s.key)
                        .is_some_and(|val| s.options.iter().any(|o| o.id == *val))
                });
        }
        self.variants.iter().any(|v| v.parts == *parts)
    }

    pub(crate) fn settle_parts(&self, want: Option<&Parts>) -> Parts {
        if self.is_unconstrained() {
            let mut out = Parts::new();
            for s in &self.slots {
                let picked = want
                    .and_then(|p| p.get(&s.key))
                    .filter(|val| s.options.iter().any(|o| o.id == **val))
                    .cloned()
                    .or_else(|| s.options.first().map(|o| o.id.clone()));
                if let Some(val) = picked {
                    out.insert(s.key.clone(), val);
                }
            }
            return out;
        }
        match want {
            Some(p) if self.serves(p) => p.clone(),
            _ => self
                .variants
                .first()
                .map(|v| v.parts.clone())
                .unwrap_or_default(),
        }
    }

    pub(crate) fn option_parts(&self, cur: &Parts, key: &str, option: &str) -> Option<Parts> {
        let slot = self.slots.iter().position(|s| s.key == key)?;
        if self.is_unconstrained() {
            if !self.slots[slot].options.iter().any(|o| o.id == option) {
                return None;
            }
            let mut want = self.settle_parts(Some(cur));
            want.insert(key.to_string(), option.to_string());
            return Some(want);
        }
        let mut want = cur.clone();
        want.insert(key.to_string(), option.to_string());
        if self.serves(&want) {
            return Some(want);
        }
        let earlier: Vec<&String> = self.slots[..slot].iter().map(|s| &s.key).collect();
        self.variants
            .iter()
            .find(|v| {
                v.parts.get(key).map(String::as_str) == Some(option)
                    && earlier.iter().all(|k| v.parts.get(*k) == cur.get(*k))
            })
            .map(|v| v.parts.clone())
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct ModelFacts {
    pub shape: Option<Arc<RowShape>>,
    pub efforts: Option<Vec<String>>,
    pub reasoning: Option<bool>,
    pub price_cliff: Option<u32>,
}

type FactsByProvider = HashMap<String, HashMap<String, ModelFacts>>;

static FACTS: OnceLock<RwLock<FactsByProvider>> = OnceLock::new();

pub(crate) fn models_scope(config: &crate::Config) -> String {
    if config.uses_plugin_credentials() {
        super::catalog::plugin_models_key(&config.provider_id)
    } else {
        config.base_url.clone()
    }
}

pub(crate) fn note_facts(scope: &str, id: &str, note: impl FnOnce(&mut ModelFacts)) {
    let scope = super::catalog::normalize_custom_base_url(scope);
    if let Ok(mut all) = FACTS.get_or_init(Default::default).write() {
        note(
            all.entry(scope)
                .or_default()
                .entry(id.to_string())
                .or_default(),
        );
    }
}

pub(crate) fn register_rows(scope: &str, rows: &[CachedRow]) {
    let key = super::catalog::normalize_custom_base_url(scope);
    if let Ok(mut all) = FACTS.get_or_init(Default::default).write() {
        all.entry(key).or_default();
    }
    for row in rows {
        row.register(scope);
    }
}

pub(crate) fn model_facts(scope: &str, id: &str) -> Option<ModelFacts> {
    let scope = super::catalog::normalize_custom_base_url(scope);
    if scope.is_empty() {
        return None;
    }
    let known = FACTS
        .get_or_init(Default::default)
        .read()
        .ok()?
        .contains_key(&scope);
    if !known {
        super::context::load_provider_model_list(&scope);
    }
    let all = FACTS.get()?.read().ok()?;
    let rows = all.get(&scope)?;
    rows.get(id)
        .or_else(|| {
            rows.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(id))
                .map(|(_, f)| f)
        })
        .cloned()
}

pub(crate) fn row_shape(scope: &str, id: &str) -> Option<Arc<RowShape>> {
    model_facts(scope, id)?.shape
}

fn norm_level(level: &str) -> &str {
    if level.eq_ignore_ascii_case("none") {
        "off"
    } else {
        level
    }
}

fn level_rank(level: &str) -> Option<usize> {
    let level = norm_level(level);
    super::THINKING_LEVELS.iter().position(|(l, _)| *l == level)
}

pub(crate) fn static_level(level: &str) -> Option<&'static str> {
    level_rank(level).map(|i| super::THINKING_LEVELS[i].0)
}

fn candidates<'a>(
    variants: &'a [ModelVariant],
    fast: bool,
    parts: &'a Parts,
) -> impl Iterator<Item = &'a ModelVariant> + 'a {
    variants
        .iter()
        .filter(move |v| v.fast == fast && v.parts == *parts)
}

pub(crate) fn has_variant(variants: &[ModelVariant], fast: bool, parts: &Parts) -> bool {
    candidates(variants, fast, parts).next().is_some()
}

pub(crate) fn effective_fast(variants: &[ModelVariant], fast: bool, parts: &Parts) -> bool {
    fast && has_variant(variants, true, parts)
}

pub(crate) fn resolve_variant<'a>(
    variants: &'a [ModelVariant],
    effort: Option<&str>,
    fast: bool,
    parts: &Parts,
) -> Option<&'a ModelVariant> {
    let pick = |fast: bool| -> Option<&'a ModelVariant> {
        let cands: Vec<&'a ModelVariant> = variants
            .iter()
            .filter(|v| v.fast == fast && v.parts == *parts)
            .collect();
        let want = effort.map(norm_level);
        if let Some(want) = want
            && let Some(v) = cands
                .iter()
                .find(|v| v.effort.as_deref().map(norm_level) == Some(want))
        {
            return Some(*v);
        }
        if let Some(v) = cands.iter().find(|v| v.effort.is_none()) {
            return Some(*v);
        }
        let Some(target) = want.and_then(level_rank) else {
            return cands.first().copied();
        };
        cands
            .iter()
            .filter_map(|v| Some((level_rank(v.effort.as_deref()?)?, *v)))
            .min_by_key(|(rank, _)| (rank.abs_diff(target), *rank < target))
            .map(|(_, v)| v)
            .or_else(|| cands.first().copied())
    };
    pick(fast).or_else(|| if fast { pick(false) } else { None })
}

pub(crate) fn variant_levels(
    variants: &[ModelVariant],
    fast: bool,
    parts: &Parts,
) -> Vec<&'static str> {
    let fast = effective_fast(variants, fast, parts);
    let mut levels: Vec<&'static str> = candidates(variants, fast, parts)
        .filter_map(|v| static_level(v.effort.as_deref()?))
        .collect();
    levels.sort_by_key(|l| level_rank(l));
    levels.dedup();
    levels
}

pub(crate) fn clamp_to_levels(levels: &[&'static str], want: &str) -> Option<&'static str> {
    if let Some(l) = levels.iter().find(|l| **l == norm_level(want)) {
        return Some(l);
    }
    let target = level_rank(want).unwrap_or(0);
    levels
        .iter()
        .filter_map(|l| Some((level_rank(l)?, *l)))
        .min_by_key(|(rank, _)| (rank.abs_diff(target), *rank < target))
        .map(|(_, l)| l)
}

fn short_name(name: &str) -> &str {
    name.strip_prefix("Claude ").unwrap_or(name)
}

pub(crate) fn composite_label_parts(
    shape: &RowShape,
    row_name: &str,
    parts: &Parts,
    effort: Option<&str>,
) -> Option<Vec<(String, Option<usize>)>> {
    if !shape.is_composite() {
        return None;
    }
    let mut segs: Vec<(String, Option<usize>)> = vec![(format!("{row_name} · "), None)];
    for (i, slot) in shape.slots.iter().enumerate() {
        let id = parts.get(&slot.key)?;
        let name = short_name(shape.option_name(&slot.key, id).unwrap_or(id));
        if i > 0 {
            segs.push((" × ".to_string(), None));
        }
        segs.push((name.to_string(), Some(i)));
        if let Some(e) = effort.filter(|e| i == 0 && *e != "off") {
            segs.push((format!(" {}", effort_word(e)), None));
        }
    }
    Some(segs)
}

pub(crate) fn effort_word(level: &str) -> String {
    if level == "xhigh" {
        return "XHigh".to_string();
    }
    let mut chars = level.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum CachedRow {
    Pair(String, String),
    Full(CachedModel),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CachedModel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<ModelVariant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<ModelSlot>,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub declared: bool,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_cliff_tokens: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_slot: Option<String>,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

impl CachedRow {
    pub(crate) fn id(&self) -> &str {
        match self {
            CachedRow::Pair(id, _) => id,
            CachedRow::Full(m) => &m.id,
        }
    }

    pub(crate) fn pair(&self) -> (String, String) {
        match self {
            CachedRow::Pair(id, name) => (id.clone(), name.clone()),
            CachedRow::Full(m) => (
                m.id.clone(),
                if m.name.is_empty() {
                    m.id.clone()
                } else {
                    m.name.clone()
                },
            ),
        }
    }

    fn register(&self, scope: &str) {
        let CachedRow::Full(m) = self else {
            return;
        };
        note_facts(scope, &m.id, |facts| {
            if m.declared {
                facts.reasoning = Some(!m.reasoning_efforts.is_empty());
                facts.efforts =
                    (!m.reasoning_efforts.is_empty()).then(|| m.reasoning_efforts.clone());
            }
            facts.shape = (!m.variants.is_empty() || !m.slots.is_empty()).then(|| {
                Arc::new(RowShape {
                    variants: m.variants.clone(),
                    slots: m.slots.clone(),
                    own_slot: m.own_slot.clone(),
                    shared: m.shared,
                })
            });
            facts.price_cliff = m.price_cliff_tokens;
        });
    }
}

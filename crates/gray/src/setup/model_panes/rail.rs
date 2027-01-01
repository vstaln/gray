use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RailRow {
    Provider(usize),
    Group,
    Spacer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupId {
    Logins,
    OAuth,
    ApiKey,
}

impl GroupId {
    pub(crate) fn label(self) -> &'static str {
        match self {
            GroupId::Logins => "Logins",
            GroupId::OAuth => "OAuth",
            GroupId::ApiKey => "API keys",
        }
    }
}

pub(crate) enum Place {
    Flat,
    Group(GroupId),
}

pub(crate) fn place(p: &PaneProvider) -> Place {
    if p.install.is_some() {
        return Place::Group(GroupId::Logins);
    }
    match &p.item.auth {
        ConnectAuth::Plugin { .. } => {
            let oauth = p
                .installed
                .as_ref()
                .is_some_and(|i| i.auth_method.kind == "oauth");
            Place::Group(if oauth {
                GroupId::OAuth
            } else {
                GroupId::Logins
            })
        }
        ConnectAuth::ApiKey => {
            if p.item.id == "custom"
                || p.connected
                || p.detected
                || p.pending
                || p.item.id.starts_with("custom:")
            {
                Place::Flat
            } else {
                Place::Group(GroupId::ApiKey)
            }
        }
        ConnectAuth::None => Place::Flat,
    }
}

pub(super) const NOT_CONNECTED: &str = "Not connected";

pub(super) fn rail_available(p: &PaneProvider) -> bool {
    p.install.is_none()
        && (p.connected || p.native_connected || p.pending || (p.item.id == "ollama" && p.detected))
}

pub(super) fn rail_rows(rail: &[PaneProvider], open: bool) -> Vec<RailRow> {
    let mut rows = Vec::new();
    let mut unavailable = Vec::new();
    let mut custom = None;
    for (i, p) in rail.iter().enumerate() {
        let row = RailRow::Provider(i);
        match p.item.id.as_str() {
            catalog::GRAY_PORTAL_ID => {
                rows.insert(0, row);
                rows.insert(1, RailRow::Spacer);
            }
            "custom" => custom = Some(row),
            _ if rail_available(p) => rows.push(row),
            _ => unavailable.push(row),
        }
    }
    if !unavailable.is_empty() || custom.is_some() {
        rows.push(RailRow::Group);
        if open {
            rows.extend(unavailable);
            rows.extend(custom);
        }
    }
    rows
}

pub(super) fn rail_filter_hits(rail: &[PaneProvider], filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    !f.is_empty() && rail.iter().any(|p| p.item.name.to_lowercase().contains(&f))
}

pub(super) fn rail_rows_for(rail: &[PaneProvider], open: bool, filter: &str) -> Vec<RailRow> {
    if !rail_filter_hits(rail, filter) {
        return rail_rows(rail, open);
    }
    let f = filter.trim().to_lowercase();
    let mut out = Vec::new();
    let mut header = None;
    for r in rail_rows(rail, true) {
        match r {
            RailRow::Group => header = Some(r),
            RailRow::Provider(i)
                if rail[i].item.id == catalog::GRAY_PORTAL_ID
                    || rail[i].item.name.to_lowercase().contains(&f) =>
            {
                out.extend(header.take());
                out.push(r);
            }
            RailRow::Provider(_) | RailRow::Spacer => {}
        }
    }
    out
}

pub(super) fn group_count(rail: &[PaneProvider]) -> usize {
    rail.iter()
        .filter(|p| p.item.id != catalog::GRAY_PORTAL_ID)
        .filter(|p| p.item.id == "custom" || !rail_available(p))
        .count()
}

pub(super) fn enclosing_group(rows: &[RailRow], sel: usize) -> Option<usize> {
    let mut parent = None;
    for (i, r) in rows.iter().enumerate() {
        if i == sel {
            return parent;
        }
        if matches!(r, RailRow::Group) {
            parent = Some(i);
        }
    }
    None
}

pub(super) fn row_provider<'a>(
    rail: &'a [PaneProvider],
    rows: &[RailRow],
    sel: usize,
) -> Option<&'a PaneProvider> {
    match rows.get(sel) {
        Some(RailRow::Provider(i)) => rail.get(*i),
        _ => None,
    }
}

pub(super) fn rail_step(rows: &[RailRow], sel: usize, up: bool) -> usize {
    let mut at = sel;
    loop {
        let next = if up {
            at.checked_sub(1)
        } else {
            (at + 1 < rows.len()).then_some(at + 1)
        };
        let Some(next) = next else {
            return sel;
        };
        if !matches!(rows[next], RailRow::Spacer) {
            return next;
        }
        at = next;
    }
}

fn active_rail_index(rail: &[PaneProvider], config: &Config) -> usize {
    rail.iter()
        .position(|p| p.pending)
        .or_else(|| rail.iter().position(|p| provider_is_active(p, config)))
        .unwrap_or(0)
}

pub(super) fn active_row_index(rail: &[PaneProvider], rows: &[RailRow], config: &Config) -> usize {
    let target = active_rail_index(rail, config);
    rows.iter()
        .position(|r| *r == RailRow::Provider(target))
        .unwrap_or(0)
}

pub(crate) fn provider_is_active(p: &PaneProvider, config: &Config) -> bool {
    if config.credential_source == "plugin" || matches!(p.item.auth, ConnectAuth::Plugin { .. }) {
        return config.credential_source == "plugin" && config.provider_id == p.item.id;
    }
    !p.item.base_url.is_empty()
        && normalize_custom_base_url(&p.item.base_url)
            == normalize_custom_base_url(&config.base_url)
}

pub(crate) fn scoped_config(
    config: &Config,
    p: &PaneProvider,
    keys: &BTreeMap<String, String>,
) -> Config {
    let mut scoped = config.clone();
    if !provider_is_active(p, config) {
        scoped.model = None;
    }
    if let Some(installed) = &p.installed {
        scoped.base_url = installed.provider.transport.base_url.to_string();
        scoped.provider_id = installed.provider_id();
        scoped.credential_source = "plugin".to_string();
        scoped.auth_ref = installed.auth_ref();
        scoped.api_key = None;
    } else {
        scoped.base_url = p.item.base_url.clone();
        scoped.provider_id.clear();
        scoped.credential_source.clear();
        scoped.auth_ref.clear();
        scoped.api_key = p.key(keys, config);
    }
    scoped
}

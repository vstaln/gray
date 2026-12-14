pub(super) const METER_W: usize = 6;

pub(super) fn meter_fill(levels: &[&str], level: &str, width: usize) -> usize {
    let tiers: Vec<&str> = levels.iter().copied().filter(|l| *l != "off").collect();
    let Some(k) = tiers.iter().position(|l| *l == level) else {
        return 0;
    };
    let n = tiers.len();
    ((k + 1) * width * 2 + n) / (2 * n)
}

pub(super) fn per_million(rate: f64) -> String {
    let s = format!("{:.3}", rate * 1_000_000.0);
    format!("${}", s.trim_end_matches('0').trim_end_matches('.'))
}

pub(crate) fn rate_text(r: &super::super::context::ModelRate, room: usize) -> String {
    let build = |cached: bool, suffix: bool| {
        let mut segs = vec![format!("in {}", per_million(r.input))];
        if cached && r.has_cache_prices {
            segs.push(format!("cached {}", per_million(r.cache_read)));
        }
        segs.push(format!("out {}", per_million(r.output)));
        let mut s = segs.join(" · ");
        if suffix {
            s.push_str(" / 1M");
        }
        s
    };
    for (cached, suffix) in [(true, true), (false, true), (false, false)] {
        let s = build(cached, suffix);
        if s.chars().count() <= room {
            return s;
        }
    }
    fit_chars(&build(false, false), room)
}

pub(crate) fn known_context(model: &str) -> Option<usize> {
    super::super::context::ensure_disk_loaded();
    let tail = model.rsplit('/').next().unwrap_or(model);
    [model, tail]
        .into_iter()
        .find_map(super::super::context::get_cached_model_context)
}

pub(crate) use crate::text_width::fit_chars;

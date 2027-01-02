use super::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PartInfo {
    pub name: String,
    pub default: bool,
    pub enabled: bool,
    pub description: String,
}

const PICKED_UP: &str =
    "Open chats use it from their next step, or after /reload if the plugin checks commands.";

pub fn parts_of(home: &Path, bundle: &str) -> Vec<PartInfo> {
    let Ok(manifest) = metadata(home, bundle) else {
        return Vec::new();
    };
    let overrides = gray_pkg::parts::bundle(bundle);
    manifest["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = p["name"].as_str()?.to_string();
            let default = p["default"].as_bool().unwrap_or(true);
            let enabled = overrides
                .get(&name)
                .copied()
                .or_else(|| p["enabled"].as_bool())
                .unwrap_or(default);
            Some(PartInfo {
                name,
                default,
                enabled,
                description: p["description"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

pub fn part_count(home: &Path, bundle: &str) -> Option<(usize, usize)> {
    let parts = parts_of(home, bundle);
    if parts.is_empty() {
        return None;
    }
    let on = parts.iter().filter(|p| p.enabled).count();
    Some((on, parts.len()))
}

pub(super) fn jaro_winkler(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (la, lb) = (a.len(), b.len());
    if la == 0 || lb == 0 {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let window = (la.max(lb) / 2).saturating_sub(1);
    let mut am = vec![false; la];
    let mut bm = vec![false; lb];
    let mut matches = 0usize;
    for i in 0..la {
        let lo = i.saturating_sub(window);
        let hi = (i + window + 1).min(lb);
        for j in lo..hi {
            if !bm[j] && a[i] == b[j] {
                am[i] = true;
                bm[j] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut t = 0usize;
    let mut k = 0usize;
    for i in 0..la {
        if am[i] {
            while !bm[k] {
                k += 1;
            }
            if a[i] != b[k] {
                t += 1;
            }
            k += 1;
        }
    }
    let m = matches as f64;
    let jaro = (m / la as f64 + m / lb as f64 + (m - t as f64 / 2.0) / m) / 3.0;
    let prefix = a
        .iter()
        .zip(b.iter())
        .take(4)
        .take_while(|(x, y)| x == y)
        .count();
    jaro + prefix as f64 * 0.1 * (1.0 - jaro)
}

fn unknown_part(bundle: &str, part: &str, parts: &[PartInfo]) -> anyhow::Error {
    if parts.is_empty() {
        return anyhow::anyhow!(
            "{bundle} has no parts in this version — run: gray plugin update {bundle}"
        );
    }
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    let mut scored: Vec<(String, f64)> = names
        .iter()
        .map(|n| (n.to_string(), jaro_winkler(part, n)))
        .filter(|(n, score)| *score >= 0.85 && n != part)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let hint = scored
        .first()
        .map(|(n, _)| format!(" — did you mean '{n}'?"))
        .unwrap_or_default();
    anyhow::anyhow!(
        "unknown part '{part}' for {bundle}{hint} (parts: {})",
        names.join(", ")
    )
}

pub fn print_parts(home: &Path, target: &str, json: bool) -> anyhow::Result<()> {
    let bundle = &installed_name(&load_lock(home)?, target);
    ensure_installed(home, bundle)?;
    let parts = parts_of(home, bundle);
    if parts.is_empty() {
        return Err(unknown_part(bundle, "", &parts));
    }
    if json {
        println!("{}", serde_json::to_string(&parts)?);
        return Ok(());
    }
    let name_w = parts.iter().map(|p| p.name.len()).max().unwrap_or(0).max(4);
    let desc_w = parts
        .iter()
        .map(|p| p.description.chars().count())
        .max()
        .unwrap_or(0)
        .max(6);
    println!(
        "{:<name_w$}  {:<8}  {:<8}  {:<desc_w$}",
        "part", "state", "default", "description"
    );
    for p in &parts {
        println!(
            "{:<name_w$}  {:<8}  {:<8}  {:<desc_w$}",
            p.name,
            if p.enabled { "on" } else { "off" },
            if p.default { "on" } else { "off" },
            p.description
        );
    }
    Ok(())
}

fn pick_parts(bundle: &str, parts: &[PartInfo]) -> anyhow::Result<Option<BTreeMap<String, bool>>> {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use crossterm::terminal;
    let mut on: Vec<bool> = parts.iter().map(|p| p.enabled).collect();
    let mut cursor = 0usize;
    let mut top = 0usize;
    let mut drawn = 0u16;
    let mut out = std::io::stdout();
    terminal::enable_raw_mode()?;
    let mut run = || -> std::io::Result<Option<()>> {
        loop {
            let (cols, rows) = terminal::size().unwrap_or((80, 24));
            let view = (rows.saturating_sub(4) as usize).max(3).min(parts.len());
            if cursor < top {
                top = cursor;
            } else if cursor >= top + view {
                top = cursor + 1 - view;
            }
            drawn = draw_parts(&mut out, bundle, parts, &on, cursor, top, view, cols, drawn)?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Char('c') if ctrl => return Ok(None),
                KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
                KeyCode::Enter => return Ok(Some(())),
                KeyCode::Up | KeyCode::Char('k') => {
                    cursor = cursor.checked_sub(1).unwrap_or(parts.len() - 1)
                }
                KeyCode::Down | KeyCode::Char('j') => cursor = (cursor + 1) % parts.len(),
                KeyCode::PageUp => cursor = cursor.saturating_sub(view),
                KeyCode::PageDown => cursor = (cursor + view).min(parts.len() - 1),
                KeyCode::Home | KeyCode::Char('g') => cursor = 0,
                KeyCode::End | KeyCode::Char('G') => cursor = parts.len() - 1,
                KeyCode::Char(' ') | KeyCode::Char('x') => on[cursor] = !on[cursor],
                KeyCode::Char('a') => {
                    let all = on.iter().all(|v| *v);
                    on.iter_mut().for_each(|v| *v = !all);
                }
                KeyCode::Char('d') => {
                    for (v, p) in on.iter_mut().zip(parts) {
                        *v = p.default;
                    }
                }
                _ => {}
            }
        }
    };
    let result = run();
    let _ = clear_drawn(&mut out, drawn);
    terminal::disable_raw_mode()?;
    let result = result?;
    Ok(result.map(|()| {
        parts
            .iter()
            .zip(&on)
            .map(|(p, on)| (p.name.clone(), *on))
            .collect()
    }))
}

fn clear_drawn(out: &mut std::io::Stdout, drawn: u16) -> std::io::Result<()> {
    use crossterm::{cursor, queue, terminal};
    use std::io::Write;
    queue!(out, cursor::MoveToColumn(0))?;
    if drawn > 1 {
        queue!(out, cursor::MoveUp(drawn - 1))?;
    }
    queue!(out, terminal::Clear(terminal::ClearType::FromCursorDown))?;
    out.flush()
}

#[allow(clippy::too_many_arguments)]
fn draw_parts(
    out: &mut std::io::Stdout,
    bundle: &str,
    parts: &[PartInfo],
    on: &[bool],
    cursor: usize,
    top: usize,
    view: usize,
    cols: u16,
    drawn: u16,
) -> std::io::Result<u16> {
    use crossterm::queue;
    use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
    use std::io::Write;
    clear_drawn(out, drawn)?;
    let width = cols.saturating_sub(1) as usize;
    let fit = |text: String| -> String {
        if text.chars().count() <= width {
            text
        } else {
            let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
            cut.push('…');
            cut
        }
    };
    let name_w = parts
        .iter()
        .map(|p| p.name.chars().count())
        .max()
        .unwrap_or(0);
    let count = on.iter().filter(|v| **v).count();
    let mut lines = 0u16;
    let newline = |out: &mut std::io::Stdout, lines: &mut u16| -> std::io::Result<()> {
        if *lines > 0 {
            queue!(out, Print("\r\n"))?;
        }
        *lines += 1;
        Ok(())
    };
    newline(out, &mut lines)?;
    let header = fit(format!(" {bundle} · {count} of {} parts on", parts.len()));
    let split = (bundle.chars().count() + 1).min(header.chars().count());
    queue!(
        out,
        SetAttribute(Attribute::Bold),
        Print(header.chars().take(split).collect::<String>()),
        SetAttribute(Attribute::Reset),
        SetForegroundColor(Color::DarkGrey),
        Print(header.chars().skip(split).collect::<String>()),
        ResetColor
    )?;
    for i in top..(top + view).min(parts.len()) {
        newline(out, &mut lines)?;
        let p = &parts[i];
        let here = i == cursor;
        let mark = if on[i] { "◉" } else { "○" };
        let pointer = if here { "›" } else { " " };
        let head = format!(" {pointer} {mark} {:<name_w$}  ", p.name);
        let line = fit(format!("{head}{}", p.description));
        let split = head.chars().count().min(line.chars().count());
        let (left, right): (String, String) = (
            line.chars().take(split).collect(),
            line.chars().skip(split).collect(),
        );
        if here {
            queue!(out, SetAttribute(Attribute::Bold))?;
        }
        queue!(
            out,
            SetForegroundColor(if here || on[i] {
                Color::Reset
            } else {
                Color::DarkGrey
            }),
            Print(left),
            SetAttribute(Attribute::Reset),
            SetForegroundColor(Color::DarkGrey),
            Print(right),
            ResetColor
        )?;
    }
    newline(out, &mut lines)?;
    let more = if parts.len() > view {
        format!(
            " · {}–{} of {}",
            top + 1,
            (top + view).min(parts.len()),
            parts.len()
        )
    } else {
        String::new()
    };
    queue!(
        out,
        SetForegroundColor(Color::DarkGrey),
        Print(fit(format!(
            " ↑↓ move · space toggle · a all · d defaults · enter save · esc cancel{more}"
        ))),
        ResetColor
    )?;
    out.flush()?;
    Ok(lines)
}

pub(super) fn write_parts(
    home: &Path,
    bundle: &str,
    parts: &[PartInfo],
    chosen: &BTreeMap<String, bool>,
    announce: bool,
) -> anyhow::Result<()> {
    gray_pkg::parts::replace(bundle, chosen)?;
    refresh_manifest(home, bundle);
    if !announce {
        return Ok(());
    }
    let (on, off): (Vec<&PartInfo>, Vec<&PartInfo>) = parts
        .iter()
        .partition(|p| chosen.get(&p.name).copied().unwrap_or(false));
    let names = |list: &[&PartInfo]| {
        list.iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let detail = match (on.len(), off.len()) {
        (_, 0) => String::new(),
        (0, _) => String::new(),
        (n, m) if m <= n => format!(" (off: {})", names(&off)),
        _ => format!(" (on: {})", names(&on)),
    };
    println!(
        "{bundle}: {} of {} parts on{detail}. {PICKED_UP}",
        on.len(),
        parts.len(),
    );
    Ok(())
}

pub(super) fn resolve_part(bundle: &str, raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('/');
    let tail = match trimmed.split_once('/') {
        Some((head, rest)) if head == bundle => rest,
        _ => trimmed,
    };
    gray_pkg::ops::part_of(tail)
        .filter(|(b, _)| b == bundle)
        .map(|(_, part)| part)
        .unwrap_or_else(|| tail.to_string())
}

pub(super) fn apply_parts_after_install(
    home: &Path,
    bundle: &str,
    explicit: Option<&[String]>,
    yes: bool,
) -> anyhow::Result<()> {
    let parts = parts_of(home, bundle);
    if parts.is_empty() {
        return match explicit {
            Some(_) => Err(unknown_part(bundle, "", &parts)),
            None => Ok(()),
        };
    }
    if let Some(list) = explicit {
        let mut chosen = BTreeMap::new();
        for p in &parts {
            chosen.insert(p.name.clone(), false);
        }
        for name in list {
            let part = resolve_part(bundle, name);
            if part.is_empty() {
                continue;
            }
            match parts.iter().find(|p| p.name == part) {
                Some(p) => {
                    chosen.insert(p.name.clone(), true);
                }
                None => return Err(unknown_part(bundle, &part, &parts)),
            }
        }
        return write_parts(home, bundle, &parts, &chosen, true);
    }
    if yes || !interactive() || parts.len() < 2 {
        return Ok(());
    }
    match pick_parts(bundle, &parts)? {
        Some(chosen) => write_parts(home, bundle, &parts, &chosen, true),
        None => {
            println!("{bundle} installed with its default parts");
            Ok(())
        }
    }
}

pub(super) fn toggle_part(
    home: &Path,
    bundle: &str,
    part: &str,
    on: bool,
) -> anyhow::Result<String> {
    ensure_installed(home, bundle)?;
    let parts = parts_of(home, bundle);
    if parts.is_empty() || !parts.iter().any(|p| p.name == part) {
        return Err(unknown_part(bundle, part, &parts));
    }
    gray_pkg::parts::set(bundle, part, on)?;
    refresh_manifest(home, bundle);
    Ok(format!(
        "{part} is part of {bundle}: turned it {}. {PICKED_UP}",
        if on { "on" } else { "off" }
    ))
}

pub(super) fn multi_part_note(alias: &str, bundle: &str, installed: bool) -> String {
    let parts = gray_pkg::ops::alias_parts(alias)
        .map(|(_, p)| p.to_vec())
        .unwrap_or_default();
    let list = parts.join(", ");
    if !installed {
        return format!(
            "'{alias}' is now part of the {bundle} bundle — install it with: gray plugin install {bundle}"
        );
    }
    let hints: Vec<String> = parts
        .iter()
        .map(|p| format!("gray plugin enable {bundle}/{p}"))
        .collect();
    format!(
        "'{alias}' is now part of the {bundle} bundle, split across its parts ({list}) — toggle them with: {}",
        hints.join(", ")
    )
}

pub(super) fn disabled_bundle_note(lock: &LockFile, bundle: &str, line: String) -> String {
    if lock.plugins.get(bundle).is_some_and(|e| !e.enabled) {
        return format!(
            "{line}\nnote: {bundle} itself is disabled — turn it back on with: gray plugin enable {bundle}"
        );
    }
    line
}

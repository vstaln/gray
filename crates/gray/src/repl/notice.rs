use std::path::Path;

fn idle_ctx(cwd: &Path, sid: &str) -> gray_core::agent::ToolContext {
    gray_core::agent::ToolContext {
        cwd: cwd.to_path_buf(),
        cancel: tokio_util::sync::CancellationToken::new(),
        session_id: Some(sid.to_string()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WakeCard {
    Cron(crate::session_mailbox::CronCard),

    Job(JobCard),

    Monitor(crate::composer::transcript::MonitorCard),

    Spec(gray_core::agent::CardSpec),

    Text(String),
}

pub(crate) fn spec_card_lines(
    spec: &gray_core::agent::CardSpec,
    width: usize,
) -> (
    ratatui::text::Line<'static>,
    Vec<ratatui::text::Line<'static>>,
) {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::{Line, Span};
    use unicode_width::UnicodeWidthStr;
    let th = crate::theme::theme();
    let dim = Style::default().fg(th.tool_dim);
    let mut spans = card_header_spans(&spec.title, String::new(), false);
    if let Some((done, total)) = spec.meter.filter(|(_, t)| *t > 0) {
        const CELLS: u32 = 10;
        let filled = (done * CELLS).div_ceil(total).min(CELLS) as usize;
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            crate::tui::glyph("\u{25b0}", "#").repeat(filled),
            Style::default().fg(th.tool_accent),
        ));
        spans.push(Span::styled(
            crate::tui::glyph("\u{25b1}", "-").repeat(CELLS as usize - filled),
            dim,
        ));
        spans.push(Span::styled(
            format!("  {done}/{total}"),
            Style::default()
                .fg(th.text_body)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(status) = spec.status.as_deref().filter(|s| !s.is_empty()) {
        spans.push(Span::styled(format!("  {status}"), dim));
    }
    let mark_w = spec
        .rows
        .iter()
        .filter_map(|r| r.mark.as_deref())
        .map(UnicodeWidthStr::width)
        .max()
        .unwrap_or(0);
    let gutter = if mark_w > 0 { mark_w + 1 } else { 0 };
    let text_w = width.saturating_sub(4 + gutter).max(10);
    let mut body = Vec::new();
    for row in &spec.rows {
        let style = if row.dim {
            dim
        } else {
            Style::default().fg(th.text_body)
        };
        let mut first = true;
        let room = if row.mark.is_some() {
            text_w
        } else {
            width.saturating_sub(4).max(10)
        };
        for piece in wrap_words(&row.text, room) {
            let lead = if first {
                let mut v = vec![Span::raw("  ")];
                if let Some(mark) = row.mark.as_deref() {
                    let pad = mark_w.saturating_sub(mark.width());
                    v.push(Span::styled(
                        format!("{mark}{} ", " ".repeat(pad)),
                        Style::default().fg(th.tool_accent),
                    ));
                }
                v
            } else if row.mark.is_some() {
                vec![Span::raw(" ".repeat(2 + gutter))]
            } else {
                vec![Span::raw("  ")]
            };
            first = false;
            let mut line = lead;
            line.push(Span::styled(piece, style));
            body.push(Line::from(line));
        }
    }
    (Line::from(spans), body)
}

pub(crate) fn spec_card_plain(spec: &gray_core::agent::CardSpec) -> String {
    let mut head = spec.title.clone();
    if let Some((done, total)) = spec.meter {
        head.push_str(&format!(" {done}/{total}"));
    }
    if let Some(status) = spec.status.as_deref().filter(|s| !s.is_empty()) {
        head.push_str(&format!("  {status}"));
    }
    let mut out = format!("{head}\n");
    for row in &spec.rows {
        match row.mark.as_deref() {
            Some(m) => out.push_str(&format!("  {m} {}\n", row.text)),
            None => out.push_str(&format!("  {}\n", row.text)),
        }
    }
    out
}

fn wrap_words(text: &str, width: usize) -> Vec<String> {
    use unicode_width::UnicodeWidthStr;
    let mut out = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            if !cur.is_empty() && cur.width() + 1 + word.width() > width {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct JobCard {
    pub id: String,

    pub outcome: String,
    pub elapsed: String,
    pub log: String,
}

pub(crate) fn parse_job_notice(notice: &str) -> Option<JobCard> {
    let head = notice.lines().next()?;
    let rest = head.strip_prefix("Background job ")?;
    let (id, rest) = rest.split_once(" finished (")?;
    let (outcome, rest) = rest.split_once(") after ")?;
    let (elapsed, log) = rest.split_once(" \u{b7} log ")?;
    Some(JobCard {
        id: id.to_string(),
        outcome: outcome.to_string(),
        elapsed: elapsed.to_string(),
        log: log.trim().to_string(),
    })
}

pub(super) fn card_header_spans(
    verb: &str,
    title: String,
    failed: bool,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::Span;
    let th = crate::theme::theme();
    let bullet = if failed {
        th.error_soft
    } else {
        th.tool_accent
    };
    vec![
        Span::styled(
            format!("{} ", crate::tui::glyph("\u{2b22}", "#")),
            Style::default().fg(bullet).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            verb.to_string(),
            Style::default()
                .fg(th.text_body)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            title,
            Style::default()
                .fg(th.tool_command)
                .add_modifier(Modifier::BOLD),
        ),
    ]
}

pub(super) fn push_notice(t: &mut crate::composer::Tui, verb: &str, detail: &str, failed: bool) {
    if failed {
        t.push_error(&format!("{verb}: {detail}"));
    } else {
        t.push_action(verb, (!detail.is_empty()).then_some(detail));
    }
}

pub(super) fn tell(
    tui: Option<&crate::composer::SharedTui>,
    verb: &str,
    detail: &str,
    failed: bool,
    plain: &str,
) {
    match tui {
        Some(shared) => {
            let mut t = shared.lock().expect("tui lock");
            push_notice(&mut t, verb, detail, failed);
        }
        None if failed && crate::stdio::is_active() => crate::stdio::emit_say("warn", plain),
        None => super::say(None, plain),
    }
}

pub(crate) fn job_card_lines(
    card: &JobCard,
) -> (
    ratatui::text::Line<'static>,
    Vec<ratatui::text::Line<'static>>,
) {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::{Line, Span};
    let th = crate::theme::theme();
    let ok = card.outcome == "exit 0" || card.outcome == "done";
    let dim = Style::default().fg(th.tool_dim);
    let mut spans = card_header_spans("Background job ", card.id.clone(), !ok);
    spans.push(Span::styled("  ", dim));
    spans.push(if ok {
        Span::styled(card.outcome.clone(), dim)
    } else {
        Span::styled(
            card.outcome.clone(),
            Style::default()
                .fg(th.error_soft)
                .add_modifier(Modifier::BOLD),
        )
    });
    spans.push(Span::styled(format!("  {}", card.elapsed), dim));
    let log = match gray_core::paths::user_home() {
        Some(home) => {
            let home = home.to_string_lossy();
            card.log
                .strip_prefix(home.as_ref())
                .map_or_else(|| card.log.clone(), |rest| format!("~{rest}"))
        }
        None => card.log.clone(),
    };
    let body = vec![Line::from(vec![
        Span::styled("  log ", dim),
        Span::styled(log, Style::default().fg(th.tool_path)),
    ])];
    (Line::from(spans), body)
}

pub(crate) fn monitor_card_lines(
    card: &crate::composer::transcript::MonitorCard,
) -> (
    ratatui::text::Line<'static>,
    Vec<ratatui::text::Line<'static>>,
) {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::{Line, Span};
    let th = crate::theme::theme();
    let failed = card.failed();
    let mut spans = card_header_spans("Monitor ", card.name.clone(), failed);
    let dim = Style::default().fg(th.tool_dim);
    spans.push(Span::styled("  ", dim));
    spans.push(Span::styled(
        card.summary().to_string(),
        match failed {
            true => Style::default()
                .fg(th.error_soft)
                .add_modifier(Modifier::BOLD),
            false => dim,
        },
    ));
    let body = match failed {
        true => card
            .body
            .lines()
            .map(|l| Line::from(format!("  {l}")))
            .collect(),
        false => Vec::new(),
    };
    (Line::from(spans), body)
}

pub(crate) fn format_delivery_plain(
    name: &str,
    body: &str,
    reminder: bool,
    failed: bool,
) -> String {
    if reminder && !failed {
        return body.to_string();
    }
    let title = if failed {
        format!("{name} failed")
    } else {
        name.to_string()
    };
    format!("{title}\n\n{}", body.trim())
}

pub(crate) fn cron_card_lines(
    card: &crate::session_mailbox::CronCard,
    width: usize,
) -> (
    ratatui::text::Line<'static>,
    Vec<ratatui::text::Line<'static>>,
) {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::{Line, Span};
    let th = crate::theme::theme();

    let subagent = card.name.strip_prefix("subagent/");
    let mut spans = if card.reminder && !card.failed {
        card_header_spans("Reminder", String::new(), false)
    } else if let Some(name) = subagent {
        card_header_spans("Subagent ", name.to_string(), card.failed)
    } else {
        card_header_spans("Cron ", card.name.clone(), card.failed)
    };
    let dim = Style::default().fg(th.tool_dim);
    if card.failed {
        spans.push(Span::styled("  ", dim));
        spans.push(Span::styled(
            "failed",
            Style::default()
                .fg(th.error_soft)
                .add_modifier(Modifier::BOLD),
        ));
    } else if !card.reminder {
        spans.push(Span::styled("  done", dim));
    }
    if card.elapsed_ms > 0 {
        spans.push(Span::styled(
            format!("  {}", super::format::fmt_duration_ms(card.elapsed_ms)),
            dim,
        ));
    }
    let header = Line::from(spans);
    let text = card.body.trim();
    let body = if card.reminder || card.failed {
        text.lines()
            .map(|l| Line::from(vec![Span::raw("  "), Span::raw(l.to_string())]))
            .collect()
    } else {
        let (rows, _) = crate::composer::transcript::render_markdown_lines(
            text,
            Some(width.saturating_sub(4).max(10)),
        );
        rows.into_iter()
            .map(|mut l| {
                l.spans.insert(0, Span::raw("  "));
                l
            })
            .collect()
    };
    (header, body)
}

pub(crate) fn idle_wake(
    agent: Option<&gray_core::agent::Agent>,
    sid: Option<&str>,
    cwd: &Path,
) -> Option<(Vec<WakeCard>, String, Vec<crate::session_send::SendMsg>)> {
    let sid = sid?;
    let mut cards = Vec::new();
    let mut prompts = Vec::new();
    let mut sends = Vec::new();
    if let Ok(home) = crate::setup::gray_home() {
        for d in crate::session_mailbox::drain_session_inbox(&home, sid) {
            let monitor = crate::composer::transcript::MonitorCard::of(&d.prompt);
            cards.push(match (d.cron, d.spec, monitor) {
                (Some(c), _, _) => WakeCard::Cron(c),
                (None, Some(spec), _) => WakeCard::Spec(spec),
                (None, None, Some(card)) => WakeCard::Monitor(card),
                (None, None, None) => WakeCard::Text(d.card),
            });
            prompts.push(d.prompt);
        }

        for m in crate::session_send::claim_all(&home, sid) {
            prompts.push(crate::session_send::prompt_for(&m.from, &m.text));
            sends.push(m);
        }
    }
    if let Some(agent) = agent {
        for notice in agent.drain_background_notifications(&idle_ctx(cwd, sid)) {
            cards.push(match parse_job_notice(&notice) {
                Some(job) => WakeCard::Job(job),
                None => WakeCard::Text(notice.lines().next().unwrap_or_default().to_string()),
            });

            prompts.push(format!(
                "{}\n{notice}",
                crate::composer::transcript::BG_NOTICE_MARKER
            ));
        }
    }
    (!prompts.is_empty()).then(|| (cards, prompts.join("\n\n"), sends))
}

pub(super) fn arm_background_wake(
    agent: Option<&gray_core::agent::Agent>,
    sid: Option<&str>,
    cwd: &Path,
) -> Option<tokio::task::JoinHandle<()>> {
    let ctx = idle_ctx(cwd, sid?);
    let exec = agent?.executor_handle();
    if !exec.has_pending_background(&ctx) {
        return None;
    }
    Some(tokio::spawn(wait_then_wake(exec, ctx, WAKE_WAIT_SLICE)))
}

const WAKE_WAIT_SLICE: std::time::Duration = std::time::Duration::from_secs(3600);

async fn wait_then_wake(
    exec: std::sync::Arc<dyn gray_core::agent::ToolExecutor>,
    ctx: gray_core::agent::ToolContext,
    slice: std::time::Duration,
) {
    loop {
        if exec.wait_for_notification(&ctx, slice).await.is_some() {
            crate::host::request_wake();
            return;
        }
        if !exec.has_pending_background(&ctx) {
            return;
        }
    }
}

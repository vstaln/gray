use std::sync::Arc;

use crate::agent::{Agent, Provider, complete_isolated_detached};
use crate::compact::{
    PRICE_CLIFF_KEEP_DIVISOR, RETAINED_MESSAGE_TOKEN_BUDGET, SUMMARY_ENVELOPE_PREFIX,
};
use crate::error::CoreError;
use crate::event::Usage;
use crate::message::{Message, ToolDef};

pub fn summary_with_records(summary: &str, records: &crate::records::Records) -> Message {
    if records.is_empty() {
        return summary_message(summary);
    }
    let s = records.lint(summary.trim());
    Message::user_injected(format!(
        "{SUMMARY_ENVELOPE_PREFIX}\n\n<summary>\n{s}\n</summary>\n\n<records>\n{}</records>",
        records.render()
    ))
}

pub fn summary_message(summary: &str) -> Message {
    let s = summary.trim();
    Message::user_injected(format!(
        "{SUMMARY_ENVELOPE_PREFIX}\n\n<summary>\n{s}\n</summary>"
    ))
}

pub fn summary_in(message: &Message) -> Option<String> {
    let text = crate::records::text_of(message);
    let (_, rest) = text
        .strip_prefix(SUMMARY_ENVELOPE_PREFIX)?
        .split_once("<summary>\n")?;
    let end = rest.rfind("\n</summary>").unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

pub fn last_summary(messages: &[Message]) -> String {
    let mut found = messages.iter().rev().filter_map(summary_in);
    found.next().unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaPressure {
    Clear,
    Stub,
    Compact,
}

pub(crate) struct SummaryRequest {
    provider: Arc<dyn Provider>,
    session_id: Option<String>,
    system: Option<String>,
    tools: Vec<ToolDef>,
    shared_messages: Option<Vec<Message>>,
    candidate: Vec<Message>,
    instructions: Option<String>,
    records_index: Option<String>,
    fallback: Option<Arc<dyn Provider>>,
}

pub(crate) struct PreparedCompaction {
    pub(crate) request: SummaryRequest,
    pub(crate) candidate: Vec<Message>,
    pub(crate) anchor: Option<Message>,
    retained_budget: usize,
}

impl PreparedCompaction {
    pub(crate) fn attach_records(&mut self, index: String) {
        if index.is_empty() {
            return;
        }
        if let Some(last) = self
            .request
            .shared_messages
            .as_mut()
            .and_then(|m| m.last_mut())
        {
            *last = crate::compact::trigger_message_with(
                self.request.instructions.as_deref(),
                Some(&index),
            );
        }
        self.request.records_index = Some(index);
    }

    pub(crate) fn retained_tail(&self, session_id: Option<&str>) -> Vec<Message> {
        let walk = if self.anchor.is_some() {
            &self.candidate[1..]
        } else {
            &self.candidate[..]
        };
        crate::compact::build_retained_with_session(walk, self.retained_budget, session_id)
    }
}

impl Agent {
    pub(crate) fn ceiling_reason(&self, estimate: usize) -> crate::event::CompactReason {
        use crate::event::CompactReason;
        match self.compact_ceiling.filter(|&c| estimate >= c) {
            Some(_) => match self.price_cliff {
                Some(cliff) => CompactReason::PriceCliff { cliff },
                None => CompactReason::UserCeiling,
            },
            None => CompactReason::Window,
        }
    }

    pub(crate) fn prepare_compaction(
        &self,
        history: &[Message],
        instructions: Option<&str>,
        retained_budget: Option<usize>,
    ) -> Option<PreparedCompaction> {
        if history.is_empty() {
            return None;
        }
        let mut candidate = self.scrubbed_messages();
        candidate.truncate(history.len());
        let shared_messages =
            crate::compact::shared_prefix_compaction_messages(self, &candidate, instructions);
        crate::compact::elide_media_over_payload_budget(&mut candidate);

        let budget = retained_message_budget(
            retained_budget,
            self.context_window,
            self.compact_reserve,
            self.compact_ceiling,
        );
        if est_tokens(&candidate) <= budget {
            return None;
        }

        let candidate_anchor = crate::compact::anchor_message(&candidate);
        let anchor_tokens = candidate_anchor
            .as_ref()
            .map(estimate_message_tokens)
            .unwrap_or(0);
        let anchor = candidate_anchor.filter(|_| anchor_tokens < budget);
        let retained_budget =
            budget.saturating_sub(if anchor.is_some() { anchor_tokens } else { 0 });
        let system = self.system_text();
        Some(PreparedCompaction {
            request: SummaryRequest {
                provider: self
                    .compaction_provider
                    .clone()
                    .unwrap_or_else(|| self.provider.clone()),
                fallback: self
                    .compaction_provider
                    .as_ref()
                    .map(|_| self.provider.clone()),
                session_id: self.session_id.clone(),
                system: (!system.is_empty()).then(|| system.to_string()),
                tools: self.request_tools(),
                shared_messages,
                candidate: candidate.clone(),
                instructions: instructions.map(str::to_string),
                records_index: None,
            },
            candidate,
            anchor,
            retained_budget,
        })
    }

    pub(crate) async fn apply_compaction(
        &mut self,
        summary: &str,
        anchor: Option<Message>,
        mut tail: Vec<Message>,
        cut: usize,
        keep: Option<usize>,
    ) -> bool {
        if summary.trim().is_empty() {
            return false;
        }
        let cut = cut.min(self.messages.len());
        let own = crate::own_messages::carry(
            &self.messages,
            cut,
            &tail,
            anchor.is_some(),
            crate::own_messages::budget(keep, self.context_window, self.compact_ceiling),
        );
        tail.retain(|m| !crate::own_messages::is_carrier(m));
        let mut next = Vec::with_capacity(tail.len() + 3);
        next.extend(anchor);
        next.extend(own);
        let records = crate::records::build(&self.messages[..cut]);
        let at = next.len();
        next.push(summary_with_records(summary, &records));
        next.extend(tail);
        let before = est_tokens(&self.messages);
        if est_tokens(&next) >= before {
            next[at] = summary_message(summary);
        }
        let after = est_tokens(&next);
        if after >= before {
            log::info!(target: "gray_agent", "compaction: discarded reason=no_gain before={before} after={after}");
            return false;
        }
        self.set_messages(next);
        self.prefix_guard.expect_change("compacted");
        self.background_failures = 0;
        true
    }

    pub(crate) async fn try_compact_budgeted(&mut self) -> Result<bool, CoreError> {
        let before = self.estimate_tokens();
        let started = std::time::Instant::now();
        let compacted = self.compact_v2(None, self.compact_keep).await?.is_some();
        log::info!(
            target: "gray_agent",
            "compaction: ok={compacted} before={before} after={} source=inline elapsed_ms={}",
            self.estimate_tokens(),
            started.elapsed().as_millis()
        );
        Ok(compacted)
    }

    pub(crate) async fn try_compact_pre_turn(&mut self) -> Result<bool, CoreError> {
        let before = self.estimate_tokens();
        if let Some(mut held) = self.held_summary.take() {
            if let Some(reason) = held.discard_reason(self) {
                if reason != "digest" && reason != "system" && reason != "model" {
                    self.background_failures = self.background_failures.saturating_add(1);
                }
                log::info!(target: "gray_agent", "background compaction: discarded reason={reason}");
            } else {
                let result = (&mut held.task).await;
                log::info!(
                    target: "gray_agent",
                    "background compaction: ready ms={}",
                    held.started.elapsed().as_millis()
                );
                match result {
                    Ok(Ok((summary, spent))) if !summary.trim().is_empty() => {
                        self.unbilled.accumulate(&spent);
                        let apply_started = std::time::Instant::now();
                        let tail = self.messages[held.covered..].to_vec();
                        if self
                            .apply_compaction(
                                &summary,
                                held.anchor.clone(),
                                tail,
                                held.covered,
                                self.compact_keep,
                            )
                            .await
                        {
                            log::info!(
                                target: "gray_agent",
                                "compaction: ok=true before={before} after={} source=background elapsed_ms={}",
                                self.estimate_tokens(),
                                apply_started.elapsed().as_millis()
                            );
                            return Ok(true);
                        }
                        self.background_failures = self.background_failures.saturating_add(1);
                        log::info!(target: "gray_agent", "background compaction: discarded reason=no_gain");
                    }
                    Ok(Ok((_, spent))) => {
                        self.unbilled.accumulate(&spent);
                        self.background_failures = self.background_failures.saturating_add(1);
                        log::info!(target: "gray_agent", "background compaction: discarded reason=empty");
                    }
                    Ok(Err(e)) => {
                        self.background_failures = self.background_failures.saturating_add(1);
                        log::warn!(
                            target: "gray_agent",
                            "background compaction: failed ({}/{}): {e}",
                            self.background_failures,
                            crate::background_compact::MAX_BACKGROUND_FAILURES
                        );
                    }
                    Err(e) => {
                        self.background_failures = self.background_failures.saturating_add(1);
                        log::warn!(
                            target: "gray_agent",
                            "background compaction: task failed ({}/{}): {e}",
                            self.background_failures,
                            crate::background_compact::MAX_BACKGROUND_FAILURES
                        );
                    }
                }
            }
        }
        self.try_compact_budgeted().await
    }

    pub async fn compact_v2(
        &mut self,
        instructions: Option<&str>,
        retained_budget: Option<usize>,
    ) -> Result<Option<String>, CoreError> {
        self.held_summary = None;
        let Some(prepared) =
            self.prepare_compaction(&self.messages.clone(), instructions, retained_budget)
        else {
            return Ok(None);
        };
        let mut prepared = prepared;
        let mut tail = prepared.retained_tail(self.session_id.as_deref());
        let cut = crate::records::cut_for_tail(&self.messages, &mut tail);
        prepared.attach_records(crate::records::build(&self.messages[..cut]).index());
        let (summary, spent) = run_compaction_summary(prepared.request).await?;
        self.unbilled.accumulate(&spent);
        if self
            .apply_compaction(&summary, prepared.anchor, tail, cut, retained_budget)
            .await
        {
            Ok(Some(summary))
        } else {
            Ok(None)
        }
    }
}

pub(crate) async fn run_compaction_summary(
    request: SummaryRequest,
) -> Result<(String, Usage), CoreError> {
    let SummaryRequest {
        provider,
        session_id,
        system,
        tools,
        shared_messages,
        candidate,
        instructions,
        records_index,
        fallback,
    } = request;
    if let Some(chat) = fallback {
        match fallback_compaction_summary(
            provider,
            session_id.clone(),
            system.clone(),
            tools.clone(),
            candidate.clone(),
            instructions.clone(),
            records_index.clone(),
        )
        .await
        {
            Ok((summary, spent)) if !summary.trim().is_empty() => return Ok((summary, spent)),
            outcome => {
                log::info!(
                    target: "gray_agent",
                    "compaction: separate model failed ({}), retrying on chat model",
                    outcome.err().map(|e| e.to_string()).unwrap_or_else(|| "empty".into())
                );
            }
        }
        return Box::pin(run_compaction_summary(SummaryRequest {
            provider: chat,
            session_id,
            system,
            tools,
            shared_messages,
            candidate,
            instructions,
            records_index,
            fallback: None,
        }))
        .await;
    }
    let mut spent = Usage::default();
    if let Some(messages) = shared_messages {
        match complete_isolated_detached(
            provider.clone(),
            session_id.clone(),
            system.clone(),
            messages,
            tools.clone(),
            true,
        )
        .await
        {
            Ok((summary, usage)) if !summary.trim().is_empty() => return Ok((summary, usage)),
            Ok((_, usage)) => {
                spent.accumulate(&usage);
                log::info!(
                    target: "gray_agent",
                    "compaction: shared-prefix summary was empty, retrying with clipped fallback"
                );
            }
            Err(error) if matches!(error.class(), CoreError::ContextOverflow(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let (summary, fallback_spent) = fallback_compaction_summary(
        provider,
        session_id,
        system,
        tools,
        candidate,
        instructions,
        records_index,
    )
    .await?;
    spent.accumulate(&fallback_spent);
    Ok((summary, spent))
}

const CLIP_LEVELS: [usize; 3] = [4_000, 800, 200];

async fn fallback_compaction_summary(
    provider: Arc<dyn Provider>,
    session_id: Option<String>,
    system: Option<String>,
    tools: Vec<ToolDef>,
    candidate: Vec<Message>,
    instructions: Option<String>,
    records_index: Option<String>,
) -> Result<(String, Usage), CoreError> {
    let ask = |mut messages: Vec<Message>| {
        messages.push(crate::compact::trigger_message_with(
            instructions.as_deref(),
            records_index.as_deref(),
        ));
        complete_isolated_detached(
            provider.clone(),
            session_id.clone(),
            system.clone(),
            messages,
            tools.clone(),
            false,
        )
    };
    let needs_shorter = |result: &Result<(String, Usage), CoreError>| match result {
        Err(error) => matches!(error.class(), CoreError::ContextOverflow(_)),
        Ok((summary, _)) => summary.trim().is_empty(),
    };
    let mut spent = Usage::default();
    let mut result = ask(candidate.clone()).await;
    if !needs_shorter(&result) {
        return result;
    }
    if let Ok((_, ref usage)) = result {
        spent.accumulate(usage);
    }
    let mut shorter = candidate;
    if crate::compact::stub_all_media(&mut shorter) > 0 {
        result = ask(shorter.clone()).await;
        if let Ok((_, ref usage)) = result {
            spent.accumulate(usage);
        }
    }
    for most in CLIP_LEVELS {
        if !needs_shorter(&result) {
            break;
        }
        if crate::compact::clip_long_text(&mut shorter, most) == 0 {
            continue;
        }
        log::info!(target: "gray_agent", "compaction: summary request too long or empty, clipped to {most} characters per block");
        result = ask(shorter.clone()).await;
        if let Ok((_, ref usage)) = result {
            spent.accumulate(usage);
        }
    }
    result.map(|(summary, _)| (summary, spent))
}

pub fn estimate_message_tokens(m: &Message) -> usize {
    if m.content.iter().any(|b| {
        matches!(
            b,
            crate::message::ContentBlock::Image { .. } | crate::message::ContentBlock::Media { .. }
        )
    }) {
        m.content.iter().map(crate::compact::block_tokens).sum()
    } else {
        m.context_text_len() / 4
    }
}

pub(crate) fn est_tokens(msgs: &[Message]) -> usize {
    msgs.iter().map(estimate_message_tokens).sum()
}

pub const COMPACT_RESERVE_TOKENS: usize = 16_000;

pub(crate) fn retained_message_budget(
    keep: Option<usize>,
    context_window: Option<usize>,
    reserve: Option<usize>,
    ceiling: Option<usize>,
) -> usize {
    let budget = keep.unwrap_or(match context_window {
        None => RETAINED_MESSAGE_TOKEN_BUDGET,
        Some(window) => RETAINED_MESSAGE_TOKEN_BUDGET
            .min(window.saturating_sub(reserve.unwrap_or(COMPACT_RESERVE_TOKENS))),
    });
    match ceiling {
        Some(ceiling) => budget.min(ceiling / PRICE_CLIFF_KEEP_DIVISOR),
        None => budget,
    }
}

pub(crate) fn needs_pre_turn_compact(
    estimate: usize,
    window: Option<usize>,
    reserve: Option<usize>,
    ceiling: Option<usize>,
) -> bool {
    match window {
        None => false,
        Some(w) => {
            estimate.saturating_add(reserve.unwrap_or(COMPACT_RESERVE_TOKENS)) >= w
                || ceiling.is_some_and(|c| estimate >= c)
        }
    }
}

pub(crate) fn needs_soft_elide(estimate: usize, window: Option<usize>) -> bool {
    window.is_some_and(|w| estimate >= crate::compact::soft_elide_threshold(w))
}

impl Agent {
    pub(crate) fn media_pressure(&self) -> MediaPressure {
        if !crate::compact::media_over_budget(&self.messages) {
            return MediaPressure::Clear;
        }
        if self.prefix_rewrite_ok && self.warm_cache_reported != Some(true) {
            MediaPressure::Stub
        } else {
            MediaPressure::Compact
        }
    }

    pub(crate) fn elide_media_over_budget(&mut self) -> usize {
        let elided = crate::compact::elide_media_over_payload_budget(&mut self.messages);
        if elided > 0 {
            self.history_edited_in_place("media payload budget");
        }
        elided
    }

    pub(crate) fn soft_elide(&mut self) -> usize {
        let Some(window) = self.context_window else {
            return 0;
        };
        if self.estimate_tokens() < self.soft_elide_rearm {
            return 0;
        }
        let keep =
            crate::compact::soft_elide_keep_budget(window).max(self.compact_keep.unwrap_or(0));
        let measured = self.estimate_tokens();
        let raw_before = est_tokens(&self.messages);
        let elided = crate::compact::elide_stale_tool_results(
            &mut self.messages,
            keep,
            self.session_id.as_deref(),
        );
        if elided > 0 {
            let saved = raw_before.saturating_sub(est_tokens(&self.messages));
            self.history_rewritten();
            self.prefix_guard.expect_change("soft elide");
            self.context_usage = Some((measured.saturating_sub(saved), self.messages.len()));
            self.soft_elide_rearm = self
                .estimate_tokens()
                .saturating_add(crate::compact::soft_elide_rearm_step(window));
        }
        elided
    }
}

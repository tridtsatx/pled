//! Run compaction for each trigger and persist and publish the resulting history rewrite.

use std::sync::Arc;

use pled_harness_types::{Message, ModelRoute, PruningMode};

use super::boundary::newest_user_index;
use super::summarizer::{ProviderSummarizer, RefusedSummarizer};
use super::transport::TransportSummarizer;
use super::trigger::{Cached, CachedPrefix, Trigger, cached_prefix};
use super::{
    Choice, PipelineInput, REPLY_RESERVE_TOKENS, Summarizer, collect_pinned, context_window, hot,
    needs_compaction, pipeline, select, selection,
};
use crate::CoreError;
use crate::agent::Agent;
use crate::session::Session;

/// Manual compaction (`/compact`): runs the pipeline without the threshold gates.
/// Returns false when there was nothing to do.
pub async fn compact(session: &Arc<Session>, agent: &Arc<Agent>) -> Result<bool, CoreError> {
    compact_cancellable(session, agent, None).await
}

/// Manual compaction with an optional cancellation token so `session.interrupt()` can abort
/// the summary call cleanly without holding `submit_lock`.
pub(crate) async fn compact_cancellable(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<bool, CoreError> {
    if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(CoreError::Provider(
            pled_harness_provider::ProviderError::Cancelled,
        ));
    }
    // Nothing runs: the last request's prefix is still what the provider caches.
    let cached = cached_prefix(session, agent, &agent.info().model).await;
    run_compaction(
        session,
        agent,
        Trigger::Manual {
            cached: cached.as_ref().map(CachedPrefix::as_cached),
            cancel,
        },
        None,
    )
    .await
    .map(|compacted| compacted.changed)
}

/// Compaction the model asked for (`context compact` on the freehand profile). Unlike
/// `/compact` it is skipped when the span it would fold is too small to shrink the prompt.
pub(crate) async fn compact_requested(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<bool, CoreError> {
    if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(CoreError::Provider(
            pled_harness_provider::ProviderError::Cancelled,
        ));
    }
    let cached = cached_prefix(session, agent, &agent.info().model).await;
    run_compaction(
        session,
        agent,
        Trigger::Requested {
            cached: cached.as_ref().map(CachedPrefix::as_cached),
            cancel,
        },
        None,
    )
    .await
    .map(|compacted| compacted.changed)
}

/// The rejected request was not cached. Reuse the normal pipeline and accounting,
/// without asking the model to read that same oversized prefix plus an instruction.
pub(crate) async fn compact_overflow(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    route: &ModelRoute,
    tokens: u32,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<bool, CoreError> {
    let trigger = Trigger::Overflow {
        route,
        tokens,
        cancel,
    };
    run_compaction(session, agent, trigger, None)
        .await
        .map(|out| out.changed)
}

/// Compaction the economy decided (`crate::economy`). `observed_tokens` is the last
/// reported input size; whatever it exceeds the history estimate by is treated as fixed
/// overhead (system prompt, tool definitions). `force` runs the summary whatever the
/// size (a cost decision); otherwise the pipeline is gated at `threshold` of the window
/// (a hard ceiling: shake first, summary only if still above it). `cached` is the
/// request prefix the provider still holds and its route: when the summary goes to the
/// same route it is asked of the cached prompt (see `hot`).
pub(crate) async fn compact_decided(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    observed_tokens: u32,
    cached: Option<Cached<'_>>,
    force: bool,
    threshold: f32,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<Compacted, CoreError> {
    let trigger = Trigger::Auto {
        tokens: observed_tokens,
        cached,
        force,
        threshold,
        cancel,
    };
    run_compaction(session, agent, trigger, None).await
}

/// Optional compaction must still be the request whose cost beat keeping history.
pub(crate) async fn compact_priced(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    tokens: u32,
    cached: Option<Cached<'_>>,
    threshold: f32,
    expected: &Choice,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<Compacted, CoreError> {
    let trigger = Trigger::Auto {
        tokens,
        cached,
        force: true,
        threshold,
        cancel,
    };
    run_compaction(session, agent, trigger, Some(expected)).await
}

/// What a compaction did. Its summary calls are already accounted
/// (`Session::record_side_request`).
pub(crate) struct Compacted {
    pub changed: bool,
    /// Summary requests made (0: nothing was summarized).
    pub summary_requests: usize,
}

/// Pre-expiry compaction of an idle agent (`[context.idle]`): no threshold gate (the
/// caller applied `compact_min_tokens`), overhead as in [`compact_decided`], and its own
/// notice. `prefix` (the cached request without messages) went to `route`: when the
/// summary goes there too it is asked of that cached prompt (see `hot`). The caller
/// holds the agent's turn lock.
pub(crate) async fn compact_idle(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    context_tokens: u32,
    prefix: &pled_harness_provider::CompletionRequest,
    route: &ModelRoute,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<Compacted, CoreError> {
    let trigger = Trigger::Idle {
        context_tokens,
        cached: Cached { prefix, route },
        cancel,
    };
    run_compaction(session, agent, trigger, None).await
}

/// Turns whose tool results stay unshaken: `[context] keep_recent_turns`, lowered to
/// `keep_turns` for a profile that prunes aggressively (nano).
pub(crate) fn keep_recent_turns(configured: usize, pruning: PruningMode) -> usize {
    match pruning {
        PruningMode::AggressiveRules { keep_turns } => configured.min(keep_turns as usize),
        PruningMode::ModelMarks | PruningMode::RulesWithHints | PruningMode::Rules => configured,
    }
}

/// The fraction of `window` a prompt may fill and still leave the next reply its room:
/// the larger of the last reply and [`REPLY_RESERVE_TOKENS`]. The freehand profile's
/// whole ceiling, as a pipeline threshold.
pub(crate) fn reply_room_threshold(window: u32, last_output: u32) -> f32 {
    if window == 0 {
        return 1.0;
    }
    let room = last_output.max(REPLY_RESERVE_TOKENS);
    window.saturating_sub(room) as f32 / window as f32
}

fn history_tokens(summary: Option<&str>, messages: &[Arc<Message>]) -> u32 {
    messages.iter().map(|m| m.estimate_tokens()).fold(
        summary
            .map(pled_harness_types::estimate_tokens)
            .unwrap_or(0),
        u32::saturating_add,
    )
}

async fn run_compaction(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    trigger: Trigger<'_>,
    expected: Option<&Choice>,
) -> Result<Compacted, CoreError> {
    let cancel = trigger.cancel();
    if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(CoreError::Provider(
            pled_harness_provider::ProviderError::Cancelled,
        ));
    }
    let observed_tokens = trigger.observed_tokens();
    let agent_info = agent.info();
    let near = if let Trigger::Overflow { route, .. } = trigger {
        route
    } else {
        trigger
            .cached()
            .map_or(&agent_info.model, |cached| cached.route)
    };

    // An idle compaction also keeps what the provider caches (the unshaken wire
    // history), taken under the same lock so it matches the rows exactly.
    let (rows, prev_summary, conversation) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        // What the provider holds is the unshaken wire history: kept as is.
        let conversation = trigger.cached().map(|_| hist.for_model());
        (hist.rows(), hist.summary.clone(), conversation)
    };
    let snapshot_len = rows.len();
    let messages: Vec<Arc<Message>> = rows.iter().map(|(_, message)| message.clone()).collect();

    // Keep the prefix raw until the whole prompt is sized.
    let history_estimate = history_tokens(None, &messages)
        .saturating_add(pipeline::summary_tokens(prev_summary.as_deref()));
    // The economy's one source of sizes for the route being compacted for.
    let basis = agent
        .economy
        .lock(agent.compaction_generation())
        .basis(near);
    let overhead_tokens = basis.overhead.unwrap_or_else(|| {
        observed_tokens
            .unwrap_or(0)
            .saturating_sub(history_estimate)
    });
    let density = pipeline::Density(basis.density);
    let agent_is_transport = session
        .providers
        .get(&agent_info.model.provider)
        .is_some_and(|p| p.loop_transport().is_some());
    let threshold = if crate::economy::is_freehand(session, agent) {
        // No ceiling: only the room the next reply needs limits the fold.
        reply_room_threshold(context_window(session, near), basis.last_output)
    } else {
        trigger
            .threshold()
            .unwrap_or_else(|| crate::economy::ceiling(session, near).fraction)
    };
    let mut cfg = selection::config(session, near, overhead_tokens, threshold);
    // The economy's own compactions and the model's never pay for a summary of a span too
    // small to shrink. `/compact`, the idle floor the user set and an overflow retry are
    // asked for.
    cfg.require_gain = matches!(trigger, Trigger::Auto { .. } | Trigger::Requested { .. });
    let tokens_before = density.prompt(overhead_tokens, history_estimate, 0);
    let transport_should_summarize = agent_is_transport
        && (trigger.force() || needs_compaction(tokens_before, cfg.context_window, cfg.threshold));
    cfg.force = trigger.force() || transport_should_summarize;
    if transport_should_summarize && messages.len() <= cfg.keep_recent_messages {
        cfg.keep_recent_messages = 0;
    }
    let overflow = matches!(trigger, Trigger::Overflow { .. });
    if overflow && let Some(current) = newest_user_index(&rows) {
        // Tail validation can otherwise halve the tail down to a lone
        // <state_update> and summarize away the user's only message.
        if current == 0
            && messages[1..]
                .iter()
                .all(|m| m.meta.kind == pled_harness_types::MessageKind::SystemReminder)
        {
            return Ok(Compacted {
                changed: false,
                summary_requests: 0,
            });
        }
        // Even a short history may have a large previous turn.
        cfg.keep_recent_messages = cfg.keep_recent_messages.max(1).min(rows.len() - current);
    }
    let has_previous = prev_summary.is_some();
    let preview = pipeline::prepare(&messages, prev_summary.as_deref(), &cfg, density);
    let choice = select(
        session,
        agent,
        &preview,
        has_previous,
        near,
        trigger.cached().is_some(),
        observed_tokens.unwrap_or(tokens_before),
    );
    if expected.is_some_and(|expected| *expected != choice) {
        log::debug!("economy: summary quote changed before dispatch; keeping history");
        return Ok(Compacted {
            changed: false,
            summary_requests: 0,
        });
    }
    let Choice {
        route,
        refusal,
        hot,
        ..
    } = choice;
    // No route may see the conversation: the summary stage is refused, but the
    // stages that never leave the process (shake, the digest fallback, the
    // pinned blocks) still run.
    if let Some(reason) = &refusal {
        log::warn!(
            "compaction without a summary model: session={} agent={}: {reason}",
            session.id,
            agent.id()
        );
    }
    let route_is_transport = session
        .providers
        .get(&route.provider)
        .is_some_and(|p| p.loop_transport().is_some());

    let active_request = preview.active.clone();

    let trigger_name = match trigger {
        Trigger::Manual { .. } => "manual",
        Trigger::Requested { .. } => "requested",
        Trigger::Overflow { .. } => "overflow",
        Trigger::Auto { .. } => "auto",
        Trigger::Idle { .. } => "idle",
    };
    let hook_pinned = match crate::hooks::pre_compact(session, agent, trigger_name, overflow).await
    {
        crate::hooks::PreCompactDecision::Proceed { pinned } => pinned,
        crate::hooks::PreCompactDecision::Block(reason) => {
            if overflow {
                Vec::new()
            } else {
                session.emit_notice(
                    agent,
                    pled_harness_types::ToastLevel::Info,
                    format!("Compaction skipped by pre_compact hook: {reason}"),
                );
                return Ok(Compacted {
                    changed: false,
                    summary_requests: 0,
                });
            }
        }
    };
    if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(CoreError::Provider(
            pled_harness_provider::ProviderError::Cancelled,
        ));
    }

    log::info!(
        "compaction starting: session={} agent={} messages={snapshot_len} forced={}",
        session.id,
        agent.id(),
        trigger.force()
    );

    let mut pinned = collect_pinned(session, &agent.id());
    pinned.extend(hook_pinned);
    let input = PipelineInput {
        messages,
        previous_summary: prev_summary,
        pinned,
    };
    let cache_key = crate::turn::thread_cache_key(&session.id, &agent.id());
    let transport_summarizer = route_is_transport.then(|| {
        TransportSummarizer::new(
            session.as_ref(),
            agent.as_ref(),
            route.clone(),
            has_previous,
            active_request.clone(),
        )
    });
    let provider_summarizer =
        ProviderSummarizer::new(session.as_ref(), route, Some(cache_key), active_request);
    let refused_summarizer = refusal.clone().map(RefusedSummarizer);
    // The summary goes where the cached prompt went: ask that prompt.
    let hot_summarizer = match (trigger.cached(), conversation) {
        (Some(cached), Some(conversation)) if hot => Some(hot::HotSummarizer {
            prefix: cached.prefix,
            history_cut_at: crate::economy::mid_edit_point(
                session,
                agent,
                cached.route,
                &conversation,
            ),
            conversation,
            has_previous,
            active_request: provider_summarizer.active_request.clone(),
            fallback: &provider_summarizer,
        }),
        _ => None,
    };
    let summarizer: &dyn Summarizer =
        match (&refused_summarizer, &transport_summarizer, &hot_summarizer) {
            (Some(refused), _, _) => refused,
            (None, Some(transport), _) => transport,
            (None, None, Some(hot)) => hot,
            (None, None, None) => &provider_summarizer,
        };
    // A hard ceiling requires local recovery. Idle and priced rewrites are optional;
    // an explicit /compact without a ZDR-capable route still works entirely locally.
    let allow_digest = match trigger {
        Trigger::Auto { force, .. } => !force,
        Trigger::Manual { .. } | Trigger::Requested { .. } => refusal.is_some(),
        Trigger::Idle { .. } | Trigger::Overflow { .. } => false,
    };
    let pipeline = pipeline::run_prepared(input, &cfg, summarizer, preview, allow_digest);
    // Cancellation may drop the model call, never a partly committed rewrite.
    let out = if let Some(cancel) = cancel {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(CoreError::Provider(pled_harness_provider::ProviderError::Cancelled)),
            out = pipeline => out,
        }
    } else {
        pipeline.await
    };
    // Loop transports settle as they stream. The hot and transcript attempts
    // share the selected route, but each is billed at its own size.
    let requests = provider_summarizer.take_requests();
    for &(usage, observation) in &requests {
        session
            .record_side_request(
                agent,
                &provider_summarizer.route,
                usage,
                crate::session_usage::SideRequest::Summary,
                observation,
            )
            .await;
    }
    let mut compacted = Compacted {
        changed: false,
        summary_requests: transport_summarizer
            .as_ref()
            .map_or(requests.len(), TransportSummarizer::sends),
    };
    // A failed summary (including another overflow) must not replace the
    // conversation with a digest or spend the retry on an unshrunk prompt.
    if overflow && (out.summary_failed || out.tokens_after >= out.tokens_before) {
        return Ok(compacted);
    }
    let Some(method) = out.method else {
        return Ok(compacted);
    };

    // Message seqs have gaps (cancelled admissions never land): the folded prefix ends
    // at the seq of its last row, and the kept rows keep their own seqs.
    let upto_seq = (out.folded > 0).then(|| rows[out.folded - 1].0);
    let rewritten: std::collections::HashMap<u64, Arc<Message>> = rows[out.folded..]
        .iter()
        .map(|(seq, _)| *seq)
        .zip(out.messages.iter().cloned())
        .collect();

    let _message_guard = agent.message_write_lock.clone().lock_owned().await;
    session
        .store
        .record_compaction(
            &session.id,
            &agent.id(),
            pled_harness_store::CompactionRecord {
                summary: upto_seq.and_then(|_| out.summary.clone()),
                upto_seq: upto_seq.unwrap_or(0),
                method: method.as_str().to_string(),
                tokens_before: out.tokens_before,
                tokens_after: out.tokens_after,
            },
        )
        .await?;

    {
        agent.note_compacted();
        let mut hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        // Rows appended while the pipeline ran are kept as they are, after the
        // compacted ones; shaken rows replace their originals in place.
        let keep = hist
            .rows()
            .into_iter()
            .filter(|(seq, _)| upto_seq.is_none_or(|upto| *seq > upto))
            .map(|(seq, message)| {
                let mut message = rewritten.get(&seq).cloned().unwrap_or(message);
                if message.meta.effort_before.is_some() {
                    let mut updated = (*message).clone();
                    updated.meta.effort_before = None;
                    message = Arc::new(updated);
                }
                (seq, message)
            })
            .collect::<Vec<_>>();
        if let Some(upto) = upto_seq {
            hist.summary = out.summary.clone();
            hist.summary_upto = hist.summary_upto.max(upto);
            hist.free_seqs.clear();
        }
        hist.messages = keep.iter().map(|(_, message)| message.clone()).collect();
        hist.message_seqs = keep.into_iter().map(|(seq, _)| seq).collect();
        // The prompt is rewritten: nothing of the old prefix is cached any more.
        hist.forget_wire();
        agent.clear_effort_tracking();
        hist.estimated_tokens = history_tokens(hist.summary.as_deref(), &hist.messages);
    }
    drop(_message_guard);
    // The context gauge only moves with a turn's usage; tell it the history shrank now.
    session.publish_compacted_context(agent, out.tokens_after);
    if agent.id().is_main() {
        crate::fusion::note(session, crate::fusion::rules::Signal::LeadCompacted);
    }

    // Close the live external session and drop its persisted resume id so the
    // next turn opens a fresh CLI session seeded with the compacted summary.
    if agent_is_transport || agent.persisted_external_session().is_some() {
        agent.reset_external_session(session).await;
    }

    log::info!(
        "compaction finished: session={} agent={} method={} tokens {} -> {} rounds={} stubbed={} folded={} summary_failed={} summary_requests={}",
        session.id,
        agent.id(),
        method.as_str(),
        out.tokens_before,
        out.tokens_after,
        out.rounds,
        out.stubbed,
        out.folded,
        out.summary_failed,
        compacted.summary_requests
    );

    let mut text = match trigger {
        Trigger::Idle { .. } => format!(
            "Compacted while idle: {} → {} tokens",
            pled_harness_types::time::format_tokens(u64::from(out.tokens_before)),
            pled_harness_types::time::format_tokens(u64::from(out.tokens_after))
        ),
        Trigger::Manual { .. }
        | Trigger::Requested { .. }
        | Trigger::Auto { .. }
        | Trigger::Overflow { .. } => format!(
            "Context compacted ({}): ~{} -> ~{} tokens",
            method.as_str(),
            out.tokens_before,
            out.tokens_after
        ),
    };
    if out.summary_failed && refusal.is_some() {
        text.push_str("; no zdr_capable summary route, used a deterministic digest");
    } else if out.summary_failed {
        text.push_str("; summary model failed, used a deterministic digest");
    }
    session.emit_notice(agent, pled_harness_types::ToastLevel::Info, text);

    compacted.changed = true;
    Ok(compacted)
}

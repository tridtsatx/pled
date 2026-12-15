//! The compaction pipeline over an in-memory message list (no session, no I/O besides
//! the injected [`Summarizer`]), so every stage is unit-testable.
//!
//! Order: 1) mechanical shake, 2) LLM summary of the older part (iterative), 3) pinned
//! data re-injected after the summary, 4) validation against the target: while the
//! result is over it and K > 1, K is halved and shake runs again (at most
//! [`max_rounds`] rounds in all). Only mandatory reductions can fall back to a
//! deterministic digest when the summary fails.

use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_types::{ContentBlock, Message, Role, estimate_tokens, truncate_head_tail};

use super::ActiveRequest;
use super::fold;
use super::pinned::{PinnedBlock, attach_pinned, digest, split_pinned};
use super::prompt;
use super::shake::{ShakeParams, history_call, shake_scaled};
use crate::CoreError;

/// Hard cap on shake rounds per compaction when K starts at `keep_recent_turns`:
/// the first round plus one per halving until K reaches 1, `⌊log2 K⌋ + 1`.
pub fn max_rounds(keep_recent_turns: usize) -> u8 {
    // K <= usize::BITS, so the log always fits.
    keep_recent_turns.max(1).ilog2() as u8 + 1
}
/// Tool results smaller than this are never shaken.
pub const SHAKE_MIN_CHARS: usize = 1_000;
/// Per tool result cap when rendering the span for the summary model.
const RENDER_RESULT_CAP: usize = 2_000;
/// Per tool call argument cap when rendering the span.
const RENDER_ARGS_CAP: usize = 600;
/// Cap for a summary body, model-written or the fallback digest: it enters history.
const SUMMARY_BODY_CAP: usize = 16_000;
/// Room kept for the model's reply when deciding what fits the window.
pub(crate) const REPLY_RESERVE_TOKENS: u32 = 4_096;
/// The smallest summary the pipeline accepts (`prompt::is_summary`: six headed sections
/// with at least one line each): a span of this size or less cannot get smaller.
pub(super) const MIN_SUMMARY_TOKENS: u32 = 256;

/// Which stage produced the result; persisted in the `compaction` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactionMethod {
    /// Only mechanical stubbing (or the deterministic digest fallback).
    Shake,
    /// An LLM summary was produced.
    Summary,
}

impl CompactionMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            CompactionMethod::Shake => "shake",
            CompactionMethod::Summary => "summary",
        }
    }
}

/// Produces summary text from a prepared request (the provider call in production).
#[async_trait]
pub trait Summarizer: Send + Sync {
    async fn summarize(&self, request: Vec<Message>) -> Result<String, CoreError>;

    /// Summarize the WHOLE conversation where it already stands: the summarizer holds
    /// it exactly as the provider cached it. The pipeline still keeps its tail; that
    /// the summary covers the tail too only repeats information, it cannot lose any
    /// (asking for a boundary could). `None` when it cannot; the pipeline then
    /// renders the folded span for [`Summarizer::summarize`], as it also does for an
    /// answer that fails or is not a summary.
    async fn summarize_in_place(&self) -> Option<Result<String, CoreError>> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct PipelineConfig {
    pub context_window: u32,
    /// Fraction of the window at which compaction triggers.
    pub threshold: f32,
    /// Fraction of the window compaction aims for.
    pub target_ratio: f32,
    pub keep_recent_turns: usize,
    pub keep_recent_messages: usize,
    /// Tokens outside history and summary (system prompt, tool definitions).
    pub overhead_tokens: u32,
    /// Manual compaction: skip the threshold gates and always summarise if possible.
    pub force: bool,
    /// Fold only a span a summary can shrink. An automatic compaction never pays for a
    /// summary of a span no bigger than the smallest valid one ([`MIN_SUMMARY_TOKENS`]);
    /// `/compact` is the user's call and folds whatever it can.
    pub require_gain: bool,
    /// An automatic fold leaves a prompt under the ceiling or is not made (see `fold`);
    /// false on a loop transport, whose compaction resets its own context anyway.
    pub must_fit: bool,
}

impl PipelineConfig {
    /// The hard cap in whole tokens: rounded, as `f32` math on `cap / window` lands below.
    fn threshold_tokens(&self) -> u32 {
        (f64::from(self.context_window) * f64::from(self.threshold)).round() as u32
    }

    fn target_tokens(&self) -> u32 {
        (self.context_window as f32 * self.target_ratio) as u32
    }
}

pub struct PipelineInput {
    pub messages: Vec<Arc<Message>>,
    /// The stored summary (body plus pinned section), if any.
    pub previous_summary: Option<String>,
    pub pinned: Vec<PinnedBlock>,
}

#[derive(Clone, Debug)]
pub struct PipelineOutput {
    pub messages: Vec<Arc<Message>>,
    /// Summary (body plus pinned section) valid for `messages`.
    pub summary: Option<String>,
    /// Number of leading input messages folded into the summary.
    pub folded: usize,
    /// `None` when nothing changed.
    pub method: Option<CompactionMethod>,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub rounds: u8,
    pub stubbed: usize,
    /// No usable summary: local digest if permitted, otherwise no rewrite.
    pub summary_failed: bool,
}

pub(super) fn messages_tokens(messages: &[Arc<Message>]) -> u32 {
    messages
        .iter()
        .map(|m| m.estimate_tokens())
        .fold(0, u32::saturating_add)
}

pub(super) fn summary_tokens(summary: Option<&str>) -> u32 {
    summary.map_or(0, |body| summary_tokens_for_chars(body.chars().count()))
}

fn summary_tokens_for_chars(chars: usize) -> u32 {
    pled_harness_types::estimate_tokens_for_chars(crate::agent::SUMMARY_PREFIX.len() + chars)
}

/// Round once, after adding the raw system and tool prefix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Density(pub f64);

impl Density {
    pub(crate) fn scale(self, estimate: u32) -> u32 {
        (f64::from(estimate) * self.0) as u32
    }

    pub(crate) fn prompt(self, overhead: u32, history: u32, summary: u32) -> u32 {
        self.scale(overhead.saturating_add(history).saturating_add(summary))
    }
}

/// Render a span as plain text for the summary model. Tool results are capped; the
/// span is text, so no tool definitions are needed on the summary request.
pub fn render_transcript(messages: &[Arc<Message>]) -> String {
    let mut out = String::new();
    write_transcript(&mut out, messages);
    out
}

fn write_transcript(out: &mut impl std::fmt::Write, messages: &[Arc<Message>]) {
    for msg in messages {
        let label = match msg.role {
            Role::System => "System",
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::Tool => "Tool",
        };
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    let _ = writeln!(out, "[{label}]\n{text}\n");
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    let (name, input) = history_call(name, input);
                    let args = truncate_head_tail(&input.to_string(), RENDER_ARGS_CAP);
                    let _ = writeln!(out, "[Tool call] {name} {args}\n");
                }
                ContentBlock::ToolResult {
                    content, is_error, ..
                } => {
                    let tag = if *is_error {
                        "Tool result (error)"
                    } else {
                        "Tool result"
                    };
                    let body = truncate_head_tail(content, RENDER_RESULT_CAP);
                    let _ = writeln!(out, "[{tag}]\n{body}\n");
                }
                ContentBlock::Reasoning { .. } => {}
                ContentBlock::Image { source } => {
                    let _ = writeln!(out, "[{label}] {}\n", source.placeholder());
                }
            }
        }
    }
}

/// The summary request: previous summary body (if any) + the span to fold in, followed
/// by the structured instructions. A previous summary switches to the UPDATE prompt.
pub fn build_summary_request(
    previous_summary: Option<&str>,
    messages: &[Arc<Message>],
) -> Vec<Message> {
    let mut text = String::new();
    write_request(&mut text, previous_summary, messages);
    vec![Message::user(text)]
}

fn write_request(text: &mut impl std::fmt::Write, previous: Option<&str>, span: &[Arc<Message>]) {
    if let Some(prev) = previous {
        let _ = writeln!(text, "<previous-summary>\n{prev}\n</previous-summary>\n");
    }
    let _ = writeln!(text, "<conversation>");
    write_transcript(text, span);
    let _ = writeln!(text, "</conversation>\n");
    let _ = text.write_str(&prompt::instructions(previous.is_some()));
}

#[derive(Default)]
struct Chars(usize);

impl std::fmt::Write for Chars {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 += text.chars().count();
        Ok(())
    }
}

/// The first shake and actual fold boundary, shared by pricing and execution.
pub(crate) struct Preview {
    pub(super) density: Density,
    shaken: super::ShakeOutcome,
    pub folded: usize,
    pub tail: u32,
    pub active: Option<ActiveRequest>,
    pub transcript: u32,
    pub(super) output_chars: usize,
}

impl Preview {
    pub(crate) fn compacted_prompt(&self, overhead: u32, pins: &[PinnedBlock]) -> u32 {
        let chars = self.output_chars + attach_pinned("", pins).chars().count();
        self.density
            .prompt(overhead, self.tail, summary_tokens_for_chars(chars))
    }
}

pub(super) fn prepare(
    messages: &[Arc<Message>],
    previous: Option<&str>,
    cfg: &PipelineConfig,
    density: Density,
) -> Preview {
    let base = cfg.overhead_tokens;
    let shaken = shake_scaled(
        messages,
        &ShakeParams {
            keep_recent_turns: cfg.keep_recent_turns.max(1),
            min_chars: SHAKE_MIN_CHARS,
            target_tokens: cfg.target_tokens(),
            overhead_tokens: base.saturating_add(summary_tokens(previous)),
        },
        |estimate| density.scale(estimate),
    );
    // What the prompt after the fold must fit: the window (less the reply's room) and the
    // ceiling the compaction exists to get under. A kept tail that alone is over the
    // ceiling would leave the very next step forced to fold again, paying a summary
    // each time without ever shrinking.
    let limit = cfg
        .context_window
        .saturating_sub(REPLY_RESERVE_TOKENS)
        .min(cfg.threshold_tokens());
    let rows: Vec<_> = shaken
        .messages
        .iter()
        .enumerate()
        .map(|(i, m)| (i as u64, m.clone()))
        .collect();
    let keep = cfg.keep_recent_messages;
    let fold::Fold {
        mut folded,
        mut tail,
        mut active,
    } = if cfg.context_window == 0 || shaken.tokens <= limit {
        fold::at(&rows, &shaken.messages, keep)
    } else {
        let budget = fold::FoldBudget {
            density,
            base,
            summary_room: pled_harness_types::estimate_tokens_for_chars(SUMMARY_BODY_CAP),
            limit,
            // Aim at the configured target; a loop transport resets its own context
            // whatever the tail, so nothing there is to fit.
            strict: (cfg.must_fit && cfg.require_gain).then(|| cfg.target_tokens().min(limit)),
        };
        fold::choose(&rows, &shaken.messages, keep, &budget)
    };
    // Size the actual capped text, without allocating a second copy of the history.
    let size_request = |folded: usize, active: &Option<ActiveRequest>| {
        let mut chars = Chars::default();
        if folded > 0 {
            write_request(
                &mut chars,
                previous.map(|s| split_pinned(s).0),
                &messages[..folded],
            );
            if let Some(request) = active {
                chars.0 += super::active_request_note(request).chars().count() + 2;
            }
        }
        chars
    };
    let mut chars = size_request(folded, &active);
    // A span no bigger than the smallest valid summary cannot shrink the prompt.
    if cfg.require_gain
        && folded > 0
        && messages_tokens(&shaken.messages[..folded]) <= MIN_SUMMARY_TOKENS
    {
        folded = 0;
        tail = messages_tokens(&shaken.messages);
        active = None;
        chars = size_request(folded, &active);
    }
    let transcript = pled_harness_types::estimate_tokens_for_chars(chars.0)
        .saturating_add(estimate_tokens(prompt::SUMMARY_SYSTEM));
    // No answer exists yet. Budget at most the text being summarized and the
    // pipeline's body cap, not a full-sized answer for a short transcript.
    Preview {
        density,
        shaken,
        folded,
        tail,
        active,
        transcript,
        output_chars: chars.0.min(SUMMARY_BODY_CAP),
    }
}

fn usable_summary(mut text: String) -> Result<String, CoreError> {
    // Drop echoed pins, but never cut sections out of a model-written summary to fit.
    text.truncate(split_pinned(&text).0.len());
    if text.chars().nth(SUMMARY_BODY_CAP).is_some() || !prompt::is_summary(&text) {
        return Err(CoreError::Invalid("invalid summary document".into()));
    }
    Ok(text)
}

#[cfg(test)]
async fn run(
    input: PipelineInput,
    cfg: &PipelineConfig,
    summarizer: &dyn Summarizer,
) -> PipelineOutput {
    let preview = prepare(
        &input.messages,
        input.previous_summary.as_deref(),
        cfg,
        Density(1.0),
    );
    run_prepared(input, cfg, summarizer, preview, true).await
}

pub(super) async fn run_prepared(
    input: PipelineInput,
    cfg: &PipelineConfig,
    summarizer: &dyn Summarizer,
    preview: Preview,
    allow_digest: bool,
) -> PipelineOutput {
    let threshold = cfg.threshold_tokens();
    let target = cfg.target_tokens();
    let base = cfg.overhead_tokens;
    let prev_body: Option<String> = input
        .previous_summary
        .as_deref()
        .map(|s| split_pinned(s).0.to_string());

    let mut summary = input.previous_summary.clone();
    let density = preview.density;
    let tokens_before = density.prompt(
        base,
        messages_tokens(&input.messages),
        summary_tokens(summary.as_deref()),
    );
    let mut out = PipelineOutput {
        messages: input.messages.clone(),
        summary: input.previous_summary.clone(),
        folded: 0,
        method: None,
        tokens_before,
        tokens_after: tokens_before,
        rounds: 0,
        stubbed: 0,
        summary_failed: false,
    };
    if !cfg.force && tokens_before < threshold {
        return out;
    }

    // Round 1, stage 1: mechanical shake.
    let mut k = cfg.keep_recent_turns.max(1);
    let mut rounds = 1;
    let sh = preview.shaken;
    let mut stubbed = sh.stubbed;
    let mut messages = sh.messages;
    let mut tokens = sh.tokens;
    let mut method = (stubbed > 0).then_some(CompactionMethod::Shake);

    // Stage 2 + 3: summary of the older part with pinned blocks, only if still needed.
    let mut folded = 0;
    let mut summary_failed = false;
    if (cfg.force || tokens >= threshold) && preview.folded > 0 {
        folded = preview.folded;
        // Summarise the originals (same indices; shake never changes the length).
        let span = &input.messages[..folded];
        let in_place = summarizer.summarize_in_place().await.and_then(|reply| {
            reply
                .and_then(usable_summary)
                .inspect_err(|error| {
                    log::warn!("in-place summary failed ({error}); using the transcript");
                })
                .ok()
        });
        let summarized = match in_place {
            Some(text) => Ok(text),
            None => {
                let request = build_summary_request(prev_body.as_deref(), span);
                summarizer.summarize(request).await.and_then(usable_summary)
            }
        };
        let body = match summarized {
            Ok(text) => {
                method = Some(CompactionMethod::Summary);
                text
            }
            Err(error) => {
                log::warn!("transcript summary failed: {error}");
                if !allow_digest {
                    out.summary_failed = true;
                    return out;
                }
                summary_failed = true;
                method = Some(CompactionMethod::Shake);
                let mut fallback = prev_body.unwrap_or_default();
                if !fallback.is_empty() {
                    fallback.push_str("\n\n");
                }
                fallback.push_str(&digest(span));
                truncate_head_tail(&fallback, SUMMARY_BODY_CAP)
            }
        };
        summary = Some(attach_pinned(body.trim(), &input.pinned));
        messages.drain(..folded);
        tokens = density.prompt(base, preview.tail, summary_tokens(summary.as_deref()));
    }

    // Stage 4: validation. Over target: while K > 1 halve it and shake again. K falls
    // every round, so this ends after `max_rounds(K)` rounds whatever the history.
    while tokens > target && k > 1 {
        rounds += 1;
        k = (k / 2).max(1);
        let sh = shake_scaled(
            &messages,
            &ShakeParams {
                keep_recent_turns: k,
                min_chars: SHAKE_MIN_CHARS,
                target_tokens: target,
                overhead_tokens: base.saturating_add(summary_tokens(summary.as_deref())),
            },
            |estimate| density.scale(estimate),
        );
        if sh.stubbed > 0 {
            stubbed += sh.stubbed;
            messages = sh.messages;
            tokens = sh.tokens;
            method = method.or(Some(CompactionMethod::Shake));
        }
    }

    out.messages = messages;
    out.summary = summary;
    out.folded = folded;
    out.method = method;
    out.tokens_after = tokens;
    out.rounds = rounds;
    out.stubbed = stubbed;
    out.summary_failed = summary_failed;
    out
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod pipeline_tests;

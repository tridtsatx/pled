//! Candidate cuts over the wire history: what each marked result frees (R), what the
//! next request must rewrite after it (T_eff, from the nearest cache point the
//! provider can still reuse), and batches. A batch costs as its earliest cut point:
//! everything marked after it is free, so the batches worth comparing are the
//! suffixes of the marks in history order.

use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_types::{
    CacheGranularity, CallId, ContentBlock, Message, MidEditLoss, PruningMode, Role,
    estimate_tokens,
};

use super::cost::Cut;
use crate::compaction::{PINNED_TOOLS, STUB_PREFIX, collect_calls, shrinking_stub};

/// The prompt as the provider sees it: tokens and lookback positions
/// ([`lookback_positions`]) per wire message.
pub(crate) struct Layout<'a> {
    /// Current prompt and the part already sent on this route, in provider tokens.
    pub context: u32,
    pub shared: u32,
    pub sent_messages: usize,
    pub tokens: &'a [u32],
    pub blocks: &'a [u32],
    /// Whether a request can have ended after the message (a user message or tool
    /// results: requests end on the user side, never on an assistant's tool call).
    pub request_ends: &'a [bool],
    /// Expected share of the prefix before a cut that is read back
    /// (`CacheProfile::cut_reuse`).
    pub cut_reuse: f64,
    /// Tokens before the history (system prompt, tools).
    pub overhead: u32,
    /// Wire indices that carry a cache milestone (a breakpoint after that message).
    pub milestones: &'a [usize],
}

impl Layout<'_> {
    fn before(&self, index: usize) -> u32 {
        self.tokens[..index.min(self.tokens.len())]
            .iter()
            .fold(self.overhead, |sum, t| sum.saturating_add(*t))
    }

    /// Tokens of the last request's prompt before wire message `first`, in provider
    /// tokens: the most any cache can reuse after the history changed from there, which
    /// is what the next response is compared against (`cache_profile::observe`).
    pub(crate) fn kept(&self, first: usize) -> u32 {
        self.before(first).min(self.shared)
    }

    /// Expected tokens of the prompt read from the cache after the history changed from
    /// wire message `first` on: what the granularity allows, and no more than the share
    /// of the prefix that cuts on this route are seen to read back (`cut_reuse`).
    pub(crate) fn reusable(&self, first: usize, granularity: CacheGranularity) -> u32 {
        // Editing only new results leaves the last request byte-for-byte intact.
        if first >= self.sent_messages {
            return self.shared;
        }
        let exact = self.before(first);
        let expected = (f64::from(exact) * self.cut_reuse.clamp(0.0, 1.0)) as u32;
        self.structural(first, exact, granularity)
            .min(expected)
            .min(self.shared)
    }

    fn structural(&self, first: usize, exact: u32, granularity: CacheGranularity) -> u32 {
        match granularity {
            // A best-effort cache promises no position: the share alone decides (none
            // until cuts on the route read something back, `CacheProfile::cut_reuse`).
            CacheGranularity::ExactToken | CacheGranularity::BestEffort => exact,
            CacheGranularity::Step { tokens } => exact - exact % tokens.max(1),
            CacheGranularity::Breakpoints {
                lookback_blocks, ..
            } => {
                // The last block's breakpoint finds the entry of the latest request that
                // ended before the cut, within its lookback (requests end every step, on
                // the user side).
                let first = first.min(self.blocks.len());
                let end = self.request_ends[..first]
                    .iter()
                    .rposition(|ends| *ends)
                    .map_or(0, |i| i + 1);
                let tail_blocks: u32 = self.blocks[end..].iter().sum();
                if tail_blocks <= lookback_blocks {
                    return self.before(end);
                }
                self.milestones
                    .iter()
                    .filter(|m| **m < first)
                    .max()
                    .map_or(self.overhead, |m| self.before(m + 1))
            }
        }
    }

    /// T_eff of a cut that changes the history from wire message `first` on and frees
    /// `removed` tokens.
    pub(crate) fn rewrite(&self, first: usize, removed: u32, granularity: CacheGranularity) -> u32 {
        self.context
            .saturating_sub(removed)
            .saturating_sub(self.reusable(first, granularity))
    }
}

/// Per wire message: tokens (estimate × `density`, the provider's tokens), lookback
/// positions and whether a request can end after it — what a [`Layout`] reads.
pub(crate) struct WireSizes {
    tokens: Vec<u32>,
    blocks: Vec<u32>,
    request_ends: Vec<bool>,
    density: f64,
}

impl WireSizes {
    pub(crate) fn of(wire: &[Arc<Message>], density: f64) -> Self {
        let density = density.max(0.0);
        Self {
            tokens: wire
                .iter()
                .map(|m| (f64::from(m.estimate_tokens()) * density) as u32)
                .collect(),
            blocks: wire.iter().map(|m| lookback_positions(m)).collect(),
            request_ends: wire.iter().map(|m| ends_request(m)).collect(),
            density,
        }
    }

    pub(crate) fn tokens(&self) -> &[u32] {
        &self.tokens
    }

    pub(crate) fn blocks(&self) -> &[u32] {
        &self.blocks
    }

    pub(crate) fn request_ends(&self) -> &[bool] {
        &self.request_ends
    }

    pub(crate) fn density(&self) -> f64 {
        self.density
    }

    pub(crate) fn layout<'a>(
        &'a self,
        context: u32,
        overhead: u32,
        milestones: &'a [usize],
        cut_reuse: f32,
        sent: (usize, u32),
    ) -> Layout<'a> {
        Layout {
            context,
            sent_messages: sent.0,
            shared: sent.1.min(context),
            tokens: &self.tokens,
            blocks: &self.blocks,
            request_ends: &self.request_ends,
            cut_reuse: f64::from(cut_reuse),
            overhead,
            milestones,
        }
    }
}

/// Positions `message` takes in a breakpoint's lookback: one per content block, a run
/// of tool calls or of tool results counting once (Anthropic's rule, prompt-caching
/// docs checked 2026-12-11).
pub(crate) fn lookback_positions(message: &Message) -> u32 {
    let mut positions = 0;
    let mut prev: Option<bool> = None;
    for block in &message.content {
        // `Some(true)` a tool call, `Some(false)` a tool result: runs of one kind collapse.
        let kind = match block {
            ContentBlock::ToolUse { .. } => Some(true),
            ContentBlock::ToolResult { .. } => Some(false),
            ContentBlock::Text { .. }
            | ContentBlock::Reasoning { .. }
            | ContentBlock::Image { .. } => None,
        };
        if kind.is_none() || kind != prev {
            positions += 1;
        }
        prev = kind;
    }
    positions
}

/// Whether a request can end right after `message`.
pub(crate) fn ends_request(message: &Message) -> bool {
    match message.role {
        Role::User | Role::Tool => true,
        Role::Assistant | Role::System => false,
    }
}

/// The results the agent's pruning mode offers for cutting.
pub(crate) fn targets(
    pruning: PruningMode,
    rows: &[(u64, Arc<Message>)],
    marks: &[CallId],
) -> HashSet<CallId> {
    let rules = || {
        let calls = crate::context_breakdown::marks::collect(rows);
        crate::context_breakdown::marks::marked(rows, &calls)
            .into_keys()
            .collect::<HashSet<_>>()
    };
    let mut out: HashSet<CallId> = match pruning {
        PruningMode::ModelMarks | PruningMode::RulesWithHints => marks.iter().cloned().collect(),
        PruningMode::Rules | PruningMode::AggressiveRules { .. } => HashSet::new(),
    };
    match pruning {
        // The rules' marks cost no request and every cut still has to pay off: a model
        // that marks nothing (no `context` step) is pruned by them as well.
        PruningMode::ModelMarks | PruningMode::RulesWithHints | PruningMode::Rules => {
            out.extend(rules())
        }
        PruningMode::AggressiveRules { keep_turns } => {
            out.extend(rules());
            let messages: Vec<Arc<Message>> = rows.iter().map(|(_, m)| m.clone()).collect();
            let protected = crate::compaction::protected_from(&messages, keep_turns as usize);
            out.extend(
                messages[..protected]
                    .iter()
                    .filter(|m| m.role == Role::Tool)
                    .flat_map(|m| m.content.iter())
                    .filter_map(|block| match block {
                        ContentBlock::ToolResult { call_id, .. } => Some(call_id.clone()),
                        ContentBlock::Text { .. }
                        | ContentBlock::Reasoning { .. }
                        | ContentBlock::ToolUse { .. }
                        | ContentBlock::Image { .. } => None,
                    }),
            );
        }
    }
    out
}

/// One cuttable result.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate<'a> {
    pub call: CallId,
    pub name: &'a str,
    /// Wire index of the message holding the result.
    pub index: usize,
    /// Tokens the stub saves.
    pub removed: u32,
}

/// The results of `targets` in `wire` that can still be cut (not pinned, not a stub, and
/// whose stub — the one the executor writes — is smaller), in history order.
pub(crate) fn candidates<'a>(
    wire: &'a [Arc<Message>],
    targets: &HashSet<CallId>,
) -> Vec<Candidate<'a>> {
    let calls = collect_calls(wire);
    let mut out = Vec::new();
    for (index, message) in wire.iter().enumerate() {
        if message.role != Role::Tool {
            continue;
        }
        for block in &message.content {
            let ContentBlock::ToolResult {
                call_id,
                content,
                is_error,
            } = block
            else {
                continue;
            };
            let (name, input) = calls
                .get(call_id)
                .map_or(("unknown", None), |(n, v)| (*n, Some(v.as_ref())));
            if !targets.contains(call_id)
                || PINNED_TOOLS.contains(&name)
                || content.starts_with(STUB_PREFIX)
            {
                continue;
            }
            let Some(stub) = shrinking_stub(name, input, content, *is_error) else {
                continue;
            };
            out.push(Candidate {
                call: call_id.clone(),
                name,
                index,
                removed: estimate_tokens(content) - estimate_tokens(&stub),
            });
        }
    }
    out
}

/// One cuttable item (either a tool result or a stale injected finished report).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CutItem {
    pub index: usize,
    /// Tokens the stub saves (already scaled to provider tokens when evaluated).
    pub removed: u32,
    pub target: CutTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CutTarget {
    Tool(CallId),
    Injected(u64),
}

/// Stale `<agent_finished`/`<task_finished` injected messages in `wire`, mapped to
/// their history `seq` via pointer identity against `rows`.
pub(crate) fn injected_candidates(
    wire: &[Arc<Message>],
    rows: &[(u64, Arc<Message>)],
) -> Vec<CutItem> {
    let marked = crate::context_breakdown::marks::marked_injected_messages(wire);
    let mut out = Vec::new();
    for index in marked.into_keys() {
        let msg = &wire[index];
        let Some(stub) = crate::context_breakdown::marks::stub_injected_message(msg) else {
            continue;
        };
        let Some((seq, _)) = rows.iter().find(|(_, r)| Arc::ptr_eq(r, msg)) else {
            continue;
        };
        let removed = msg.estimate_tokens().saturating_sub(stub.estimate_tokens());
        if removed > 0 {
            out.push(CutItem {
                index,
                removed,
                target: CutTarget::Injected(*seq),
            });
        }
    }
    out.sort_by_key(|item| item.index);
    out
}

/// Reasoning tokens of one wire message (only an assistant's count), scaled by `density`.
fn reasoning_in(message: &Message, density: f64) -> u32 {
    if message.role != Role::Assistant {
        return 0;
    }
    let raw = message
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Reasoning { text, .. } => estimate_tokens(text),
            ContentBlock::Text { .. }
            | ContentBlock::ToolUse { .. }
            | ContentBlock::ToolResult { .. }
            | ContentBlock::Image { .. } => 0,
        })
        .fold(0, u32::saturating_add);
    (f64::from(raw) * density.max(0.0)) as u32
}

/// The chosen batch: the candidates from its start on, as one cut.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Batch {
    pub calls: Vec<CallId>,
    pub injected: Vec<u64>,
    /// Wire index of the earliest result or injected message it changes.
    pub first: usize,
    pub cut: Cut,
}

/// One suffix of the candidates as a cut, without its call ids: only the winning one
/// is materialized ([`Suffix::batch`]), so costing `k` suffixes stays linear in `k`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Suffix {
    /// Index into the candidates of its earliest one.
    pub start: usize,
    pub first: usize,
    pub cut: Cut,
}

impl Suffix {
    #[cfg(test)]
    pub(crate) fn batch(&self, candidates: &[Candidate<'_>]) -> Batch {
        Batch {
            calls: candidates[self.start..]
                .iter()
                .map(|c| c.call.clone())
                .collect(),
            injected: Vec::new(),
            first: self.first,
            cut: self.cut,
        }
    }

    pub(crate) fn batch_all(&self, items: &[CutItem]) -> Batch {
        let mut calls = Vec::new();
        let mut injected = Vec::new();
        for item in &items[self.start..] {
            match &item.target {
                CutTarget::Tool(id) => calls.push(id.clone()),
                CutTarget::Injected(seq) => injected.push(*seq),
            }
        }
        Batch {
            calls,
            injected,
            first: self.first,
            cut: self.cut,
        }
    }
}

/// Every suffix batch of `candidates` (sorted by index), each costed as its earliest
/// cut point. `loss` decides whether the reasoning after the cut point is lost.
#[cfg(test)]
pub(crate) fn batches(
    wire: &[Arc<Message>],
    layout: &Layout<'_>,
    candidates: &[Candidate<'_>],
    granularity: CacheGranularity,
    loss: MidEditLoss,
) -> Vec<Suffix> {
    let pairs: Vec<(usize, u32)> = candidates.iter().map(|c| (c.index, c.removed)).collect();
    suffixes(wire, layout, &pairs, granularity, loss, 1.0)
}

/// Every suffix batch of merged tool and injected `items` (sorted by index), scaling
/// dropped reasoning by the route's `density`.
pub(crate) fn batches_all(
    wire: &[Arc<Message>],
    layout: &Layout<'_>,
    items: &[CutItem],
    granularity: CacheGranularity,
    loss: MidEditLoss,
    density: f64,
) -> Vec<Suffix> {
    let pairs: Vec<(usize, u32)> = items.iter().map(|c| (c.index, c.removed)).collect();
    suffixes(wire, layout, &pairs, granularity, loss, density)
}

fn suffixes(
    wire: &[Arc<Message>],
    layout: &Layout<'_>,
    candidates: &[(usize, u32)],
    granularity: CacheGranularity,
    loss: MidEditLoss,
    density: f64,
) -> Vec<Suffix> {
    let drops_reasoning = match loss {
        MidEditLoss::SilentDrop | MidEditLoss::Rejected => true,
        MidEditLoss::None | MidEditLoss::RequiresReasoning => false,
    };
    // Reasoning tokens from each wire index on, once for all suffixes.
    let mut reasoning_from = vec![0u32; wire.len() + 1];
    if drops_reasoning && !candidates.is_empty() {
        for i in (0..wire.len()).rev() {
            reasoning_from[i] =
                reasoning_from[i + 1].saturating_add(reasoning_in(&wire[i], density));
        }
    }
    let mut out = Vec::with_capacity(candidates.len());
    let mut removed = 0u32;
    for (i, &(index, item_removed)) in candidates.iter().enumerate().rev() {
        removed = removed.saturating_add(item_removed);
        // Several results in one message: the batch starts at the first of them.
        if i > 0 && candidates[i - 1].0 == index {
            continue;
        }
        out.push(Suffix {
            start: i,
            first: index,
            cut: Cut {
                removed,
                rewrite: layout.rewrite(index, removed, granularity),
                lost_reasoning: reasoning_from[index.min(wire.len())],
            },
        });
    }
    out
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod cuts_tests;

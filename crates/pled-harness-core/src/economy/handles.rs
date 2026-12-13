//! Short handles of tool results (`c17`): the counter line a result ends with carries
//! its handle, so the history itself is the map from handle to call. Stable for an
//! agent's history (persisted with the result, kept by a fork, kept in a stub's tail
//! excerpt) and needing no table of its own.

use std::ops::RangeInclusive;
use std::sync::Arc;

use pled_harness_types::{CallId, ContentBlock, Message, Role};

/// How the counter line of a result starts: `[pled #c17] …`.
pub(crate) const TAG_PREFIX: &str = "[pled #c";

/// The handle in the last line of `content`, if that line is a counter line.
pub(crate) fn handle_of(content: &str) -> Option<u32> {
    let last = content.rsplit('\n').next().unwrap_or(content);
    let rest = last.strip_prefix(TAG_PREFIX)?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    if !rest[end..].starts_with(']') {
        return None;
    }
    rest[..end].parse().ok()
}

/// A handle or an inclusive range as the model writes it: `c17`, `#c17`, `c09-c14`,
/// `c9..c14`.
pub(crate) fn parse_spec(spec: &str) -> Option<RangeInclusive<u32>> {
    let one = |s: &str| -> Option<u32> {
        s.trim()
            .trim_start_matches('#')
            .strip_prefix('c')?
            .parse()
            .ok()
    };
    let (from, to) = match spec.split_once("..").or_else(|| spec.split_once('-')) {
        Some((a, b)) => (one(a)?, one(b)?),
        None => {
            let n = one(spec)?;
            (n, n)
        }
    };
    (from <= to).then_some(from..=to)
}

/// Every `(handle, call id)` of the tool results in `messages`, in history order.
pub(crate) fn tagged(messages: &[Arc<Message>]) -> impl Iterator<Item = (u32, &CallId)> {
    messages
        .iter()
        .filter(|m| m.role == Role::Tool)
        .flat_map(|m| m.content.iter())
        .filter_map(|block| match block {
            ContentBlock::ToolResult {
                call_id, content, ..
            } => handle_of(content).map(|handle| (handle, call_id)),
            ContentBlock::Text { .. }
            | ContentBlock::Reasoning { .. }
            | ContentBlock::ToolUse { .. }
            | ContentBlock::Image { .. } => None,
        })
}

/// The next free handle after everything `messages` already carries.
pub(crate) fn next_after(messages: &[Arc<Message>]) -> u32 {
    tagged(messages)
        .map(|(handle, _)| handle)
        .max()
        .map_or(1, |max| max.saturating_add(1))
}

#[cfg(test)]
#[path = "handles_tests.rs"]
mod handles_tests;

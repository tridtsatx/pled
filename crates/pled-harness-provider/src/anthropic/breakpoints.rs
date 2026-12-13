//! What the Anthropic request does with the history beyond translating it: merging
//! same-role turns while remembering where each source message ended, the cache
//! breakpoints the client asked for, and the thinking blocks of a cut history.
//! Rules: platform.claude.com/docs/en/build-with-claude/prompt-caching and `/thinking`.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use pled_harness_types::{ContentBlock, Message, Role};
use serde_json::Value;

use crate::cache_hints::ANTHROPIC_MAX_BREAKPOINTS;

/// `(message, block)` in the wire `messages` array.
pub(super) type Pos = (usize, usize);

/// The `cache_control` marker (5-minute ephemeral). The 1-hour lifetime
/// (`"ttl": "1h"`, written before any 5-minute entry) is not configurable yet:
/// no provider setting asks for it.
pub(super) fn cache_marker() -> Value {
    serde_json::json!({ "type": "ephemeral" })
}

/// Wire messages under construction: consecutive same-role turns become one message
/// (the API wants alternating roles), and `ends` records where each source message's
/// last block landed, for [`mark_breakpoints`].
pub(super) struct Merged {
    msgs: Vec<(&'static str, Vec<Value>)>,
    ends: Vec<Option<Pos>>,
}

impl Merged {
    pub(super) fn new(sources: usize) -> Self {
        Self {
            msgs: Vec::new(),
            ends: vec![None; sources],
        }
    }

    /// Add the blocks of source message `src`; a message without blocks leaves no trace.
    pub(super) fn push(&mut self, role: &'static str, content: Vec<Value>, src: usize) {
        if content.is_empty() {
            return;
        }
        match self.msgs.last_mut() {
            Some((last_role, blocks)) if *last_role == role => blocks.extend(content),
            _ => self.msgs.push((role, content)),
        }
        if let Some((_, blocks)) = self.msgs.last() {
            self.ends[src] = Some((self.msgs.len() - 1, blocks.len() - 1));
        }
    }

    /// The wire messages (a trailing assistant turn gets a `Continue.` user turn: the
    /// API refuses to end on one) and the end position of each source message.
    pub(super) fn finish(mut self) -> (Vec<Value>, Vec<Option<Pos>>) {
        if self
            .msgs
            .last()
            .is_some_and(|(role, _)| *role == "assistant")
        {
            self.msgs.push((
                "user",
                vec![serde_json::json!({ "type": "text", "text": "Continue." })],
            ));
        }
        let wire = self
            .msgs
            .into_iter()
            .map(|(role, content)| serde_json::json!({ "role": role, "content": content }))
            .collect();
        (wire, self.ends)
    }
}

/// The source messages whose thinking blocks must not be sent: the assistant turns from
/// the cut on, up to the turn in progress.
///
/// The documented rules: a thinking block must come back unmodified, and inside the
/// turn in progress (after the last user message that is not a tool result) all of them
/// must; outside it, earlier turns' thinking may be left out, as a whole, "but not a
/// block between two that you keep". Everything from the cut to the turn in progress is
/// one such suffix. The signature itself is an encrypted copy of the block's own
/// reasoning, so it is not tied to the prefix; these blocks are dropped because their
/// reasoning built on history that is gone, and so the cache is not asked to match them.
pub(super) fn dropped_thinking(messages: &[Arc<Message>], cut: Option<usize>) -> Range<usize> {
    let Some(cut) = cut else { return 0..0 };
    let turn_start = messages
        .iter()
        .rposition(|m| is_user_turn(m))
        .map_or(0, |i| i + 1);
    cut.min(turn_start)..turn_start
}

fn is_user_turn(message: &Message) -> bool {
    match message.role {
        Role::User => message
            .content
            .iter()
            .any(|b| !matches!(b, ContentBlock::ToolResult { .. })),
        Role::System => true,
        Role::Assistant | Role::Tool => false,
    }
}

/// Put `cache_control` on the last block of the last message and on the blocks that end
/// the `requested` source messages (indices into the request's messages), at most
/// `ANTHROPIC_MAX_BREAKPOINTS` markers in the whole request: `used` are already spent
/// (the system prompt), the last block takes one, and the newest requested ones share
/// the rest, so the oldest are the ones dropped.
///
/// A requested message that left no block stands for the nearest earlier one that did.
/// A thinking block cannot carry the marker; the one before it in the same message does.
pub(super) fn mark_breakpoints(
    messages: &mut [Value],
    ends: &[Option<Pos>],
    requested: &[usize],
    used: u32,
) {
    let Some(last) = messages
        .last()
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map(|c| (messages.len() - 1, c.len().saturating_sub(1)))
    else {
        return;
    };
    let room = ANTHROPIC_MAX_BREAKPOINTS.saturating_sub(used + 1) as usize;
    let extras: BTreeSet<Pos> = requested
        .iter()
        .filter(|&&i| i < ends.len())
        .filter_map(|&i| ends[..=i].iter().rev().find_map(|e| *e))
        .filter_map(|pos| cacheable_at_or_before(messages, pos))
        .filter(|&pos| pos != last)
        .collect();
    for pos in extras.into_iter().rev().take(room).chain([last]) {
        if let Some(block) = block_mut(messages, pos) {
            block.insert("cache_control".to_string(), cache_marker());
        }
    }
}

/// `pos`, or the nearest earlier block of the same message that is not a thinking block.
fn cacheable_at_or_before(messages: &[Value], (m, b): Pos) -> Option<Pos> {
    let blocks = messages.get(m)?.get("content")?.as_array()?;
    (0..=b.min(blocks.len().checked_sub(1)?))
        .rev()
        .find(|&i| blocks[i].get("type").and_then(Value::as_str) != Some("thinking"))
        .map(|i| (m, i))
}

fn block_mut(messages: &mut [Value], (m, b): Pos) -> Option<&mut serde_json::Map<String, Value>> {
    messages
        .get_mut(m)?
        .get_mut("content")?
        .as_array_mut()?
        .get_mut(b)?
        .as_object_mut()
}

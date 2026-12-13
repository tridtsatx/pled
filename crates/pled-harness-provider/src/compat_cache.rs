//! Explicit cache breakpoints on an OpenAI-compatible wire: OpenRouter relays
//! `cache_control` on the text parts of system and user messages to Anthropic models,
//! and a request-level `cache_control` as Anthropic's automatic breakpoint on the last
//! cacheable block (openrouter.ai/docs/guides/best-practices/prompt-caching, checked
//! 2026-12-11; four breakpoints in all, the automatic one included; 5 minutes).
//! Gemini behind it takes only the last marker and Qwen's explicit mode changes the bill,
//! so neither is wired (table in [`crate::cache_hints`]).

use serde_json::Value;

use crate::cache_hints::ANTHROPIC_MAX_BREAKPOINTS;

#[cfg(test)]
#[path = "compat_cache_tests.rs"]
mod compat_cache_tests;

/// The marker, also the request-level `cache_control` that asks for automatic caching:
/// the vendor puts that breakpoint on the last cacheable block and walks it forward —
/// inside a tool loop that is a tool result, which a marker on a user message cannot
/// reach (a run of tool steps would otherwise read nothing past the last user message).
pub(crate) fn marker() -> Value {
    serde_json::json!({ "type": "ephemeral" })
}

/// The system message with a marker after its last part: the frozen dynamic part when
/// there is one, so tools plus the whole system prompt are one entry that survives a
/// cut or a compaction of the history.
pub(crate) fn system_message(static_part: &str, dynamic: &str) -> Value {
    let mut parts = vec![serde_json::json!({ "type": "text", "text": static_part })];
    if !dynamic.is_empty() {
        parts.push(serde_json::json!({ "type": "text", "text": dynamic }));
    }
    if let Some(last) = parts.last_mut().and_then(Value::as_object_mut) {
        last.insert("cache_control".to_string(), marker());
    }
    serde_json::json!({ "role": "system", "content": parts })
}

/// Mark the user messages at (or, for a tool or assistant message, before) the wire
/// positions in `requested`, the newest first, within the four-marker limit: `used`
/// are spent and the request-level automatic breakpoint ([`marker`]) takes one.
/// `messages[0]` is the system message.
pub(crate) fn mark_user_messages(messages: &mut [Value], requested: &[usize], used: u32) {
    let Some(last) = messages.len().checked_sub(1) else {
        return;
    };
    let room = ANTHROPIC_MAX_BREAKPOINTS.saturating_sub(used + 1) as usize;
    let mut extras: Vec<usize> = requested
        .iter()
        .filter_map(|&at| user_at_or_before(messages, at.min(last)))
        .collect();
    extras.sort_unstable();
    extras.dedup();
    for at in extras.into_iter().rev().take(room) {
        mark(&mut messages[at]);
    }
}

fn user_at_or_before(messages: &[Value], at: usize) -> Option<usize> {
    (1..=at).rev().find(|&i| messages[i]["role"] == "user")
}

/// Turn the message's content into parts and put the marker on the last text part.
fn mark(message: &mut Value) {
    if let Some(text) = message["content"].as_str().map(str::to_owned) {
        if text.is_empty() {
            return; // an empty text block cannot be cached
        }
        message["content"] = serde_json::json!([{ "type": "text", "text": text }]);
    }
    if let Some(part) = message["content"]
        .as_array_mut()
        .and_then(|parts| parts.iter_mut().rev().find(|p| p["type"] == "text"))
        .and_then(Value::as_object_mut)
    {
        part.insert("cache_control".to_string(), marker());
    }
}

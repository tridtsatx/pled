//! Request body construction for the Anthropic Messages API.

use std::sync::Arc;

use pled_harness_types::{ContentBlock, Effort, ImageSource, Role};
use serde_json::Value;

use super::breakpoints::{Merged, cache_marker, dropped_thinking, mark_breakpoints};
use super::types::{DEFAULT_MAX_OUTPUT_TOKENS, ThinkingWire, effort_wire, model_thinking_wire};
use crate::CompletionRequest;
use crate::effort_updates::{
    EffortUpdateWire, effort_update_wire, has_effort_updates, pinned_initial_effort,
};

/// Whether `req` will emit mid-conversation `output_config.effort` updates on the wire.
pub(super) fn uses_live_effort_updates(
    provider_id: &str,
    base_url: &str,
    req: &CompletionRequest,
    reasoning_enabled: bool,
) -> bool {
    reasoning_enabled
        && model_thinking_wire(&req.model) == ThinkingWire::Adaptive
        && effort_update_wire(
            provider_id,
            base_url,
            pled_harness_types::ProviderDialect::Anthropic,
            &req.model,
        ) == Some(EffortUpdateWire::AnthropicOutputConfig)
        && has_effort_updates(&req.messages)
}

/// Build the JSON payload for an Anthropic Messages API request (default direct endpoint).
///
/// Prompt caching is prefix based (`tools`, `system`, `messages` in that order), so
/// breakpoints are set at the end of the system prompt (tools plus the static and the
/// frozen dynamic part), at the last block of the last message (the whole conversation so far; each
/// turn reads the previous turn's entry) and at the end of the messages the request
/// names in `cache_breakpoints` (the API takes four in all; see `breakpoints`).
/// `history_cut_at` drops the thinking blocks that follow a cut.
///
/// `supports_vision` decides whether `ContentBlock::Image` becomes a base64
/// `image` block or degrades to the `[image file: …]` text placeholder.
pub fn build_body(
    req: &CompletionRequest,
    reasoning_enabled: bool,
    default_effort: Effort,
    supports_vision: bool,
    extra_body: Option<&Value>,
) -> Value {
    build_body_for(
        "anthropic",
        "",
        req,
        reasoning_enabled,
        default_effort,
        supports_vision,
        extra_body,
    )
}

pub(super) fn build_body_for(
    provider_id: &str,
    base_url: &str,
    req: &CompletionRequest,
    reasoning_enabled: bool,
    default_effort: Effort,
    supports_vision: bool,
    extra_body: Option<&Value>,
) -> Value {
    let mut body = serde_json::Map::new();

    body.insert("model".to_string(), serde_json::json!(req.model));
    let max_tokens = req.max_output_tokens.unwrap_or(DEFAULT_MAX_OUTPUT_TOKENS);
    body.insert("max_tokens".to_string(), serde_json::json!(max_tokens));
    body.insert("stream".to_string(), serde_json::json!(true));

    let mut system_blocks = Vec::new();
    for text in [&req.system_static, &req.system_dynamic] {
        if !text.is_empty() {
            system_blocks.push(serde_json::json!({ "type": "text", "text": text }));
        }
    }
    // One marker after the whole system prompt: the dynamic part is frozen per
    // compaction generation, so the entry (tools + system) survives a cut or a
    // compaction of the history instead of rewriting the dynamic part at 1.25×.
    let system_marked = match system_blocks.last_mut().and_then(Value::as_object_mut) {
        Some(last) => {
            last.insert("cache_control".to_string(), cache_marker());
            true
        }
        None => false,
    };
    if !system_blocks.is_empty() {
        body.insert("system".to_string(), Value::Array(system_blocks));
    }

    let live_updates = uses_live_effort_updates(provider_id, base_url, req, reasoning_enabled);
    let (mut messages, ends) = build_messages(
        &req.messages,
        supports_vision,
        req.history_cut_at,
        live_updates.then_some(req.model.as_str()),
    );
    mark_breakpoints(
        &mut messages,
        &ends,
        &req.cache_breakpoints,
        u32::from(system_marked),
    );
    body.insert("messages".to_string(), Value::Array(messages));

    if !req.tools.is_empty() {
        let tools_val: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                serde_json::json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect();
        body.insert("tools".to_string(), Value::Array(tools_val));
    }

    if reasoning_enabled {
        let fallback_effort = req.effort.unwrap_or(default_effort);
        let effort = if live_updates {
            pinned_initial_effort(&req.messages, fallback_effort)
        } else {
            fallback_effort
        };
        // An id the heuristic does not know is a model newer than it: adaptive.
        match model_thinking_wire(&req.model) {
            ThinkingWire::Budget => {
                let budget = match effort {
                    Effort::Low => 1024,
                    Effort::Medium => 4096,
                    Effort::High => 8192,
                    Effort::XHigh | Effort::Max => 16384,
                };
                let clamped_budget = budget.min(max_tokens.saturating_sub(1));
                body.insert(
                    "thinking".to_string(),
                    serde_json::json!({
                        "type": "enabled",
                        "budget_tokens": clamped_budget,
                    }),
                );
            }
            ThinkingWire::Adaptive | ThinkingWire::None => {
                // The newer models omit the thinking text unless asked for a summary.
                body.insert(
                    "thinking".to_string(),
                    serde_json::json!({ "type": "adaptive", "display": "summarized" }),
                );
                body.insert(
                    "output_config".to_string(),
                    serde_json::json!({ "effort": effort_wire(&req.model, effort) }),
                );
            }
        }
    }

    let mut body_val = Value::Object(body);
    if let Some(extra) = extra_body
        && extra.is_object()
    {
        deep_merge(&mut body_val, extra);
    }
    // Even after overrides a budget needs 1024 tokens plus an answer (warm pings: 16).
    if let Some(budget) = body_val["thinking"]["budget_tokens"].as_u64()
        && let Some(max) = body_val["max_tokens"].as_u64()
        && !(1024..max).contains(&budget)
        && let Value::Object(body) = &mut body_val
    {
        body.remove("thinking");
    }
    body_val
}

fn build_messages(
    messages: &[Arc<pled_harness_types::Message>],
    supports_vision: bool,
    cut: Option<usize>,
    live_effort_model: Option<&str>,
) -> (Vec<Value>, Vec<Option<super::breakpoints::Pos>>) {
    let no_thinking = dropped_thinking(messages, cut);
    let mut merged = Merged::new(messages.len());
    for (src, msg) in messages.iter().enumerate() {
        let pending_effort = live_effort_model
            .zip(msg.meta.effort_before)
            .map(|(model, upd)| effort_wire(model, upd.to));
        match msg.role {
            Role::User => {
                let mut content = Vec::new();
                for block in &msg.content {
                    match block {
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                content.push(serde_json::json!({
                                    "type": "text",
                                    "text": text,
                                }));
                            }
                        }
                        ContentBlock::Reasoning { .. } => {}
                        ContentBlock::Image { source } => {
                            content.push(image_block(source, supports_vision));
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            content.push(serde_json::json!({
                                "type": "tool_use",
                                "id": id.as_str(),
                                "name": name,
                                "input": input,
                            }));
                        }
                        ContentBlock::ToolResult {
                            call_id,
                            content: res,
                            is_error,
                        } => {
                            content.push(serde_json::json!({
                                "type": "tool_result",
                                "tool_use_id": call_id.as_str(),
                                "content": res,
                                "is_error": is_error,
                            }));
                        }
                    }
                }
                if !content.is_empty()
                    && let Some(eff) = pending_effort
                {
                    merged.push_effort_update(eff);
                }
                merged.push("user", content, src);
            }
            Role::Assistant => {
                let mut content = Vec::new();
                for block in &msg.content {
                    match block {
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                content.push(serde_json::json!({
                                    "type": "text",
                                    "text": text,
                                }));
                            }
                        }
                        ContentBlock::Reasoning { text, signature } => {
                            if let Some(sig) = signature
                                && !sig.starts_with(crate::codex::REASONING_TAG)
                                && !no_thinking.contains(&src)
                            {
                                content.push(serde_json::json!({
                                    "type": "thinking",
                                    "thinking": text,
                                    "signature": sig,
                                }));
                            }
                        }
                        // The API rejects image blocks on assistant turns.
                        ContentBlock::Image { source } => {
                            content.push(image_block(source, false));
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            content.push(serde_json::json!({
                                "type": "tool_use",
                                "id": id.as_str(),
                                "name": name,
                                "input": input,
                            }));
                        }
                        ContentBlock::ToolResult {
                            call_id,
                            content: res,
                            is_error,
                        } => {
                            content.push(serde_json::json!({
                                "type": "tool_result",
                                "tool_use_id": call_id.as_str(),
                                "content": res,
                                "is_error": is_error,
                            }));
                        }
                    }
                }
                if !content.is_empty()
                    && let Some(eff) = pending_effort
                {
                    merged.push_effort_update(eff);
                }
                merged.push("assistant", content, src);
            }
            Role::Tool => {
                let mut content = Vec::new();
                for block in &msg.content {
                    match block {
                        ContentBlock::ToolResult {
                            call_id,
                            content: res,
                            is_error,
                        } => {
                            content.push(serde_json::json!({
                                "type": "tool_result",
                                "tool_use_id": call_id.as_str(),
                                "content": res,
                                "is_error": is_error,
                            }));
                        }
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                content.push(serde_json::json!({
                                    "type": "text",
                                    "text": text,
                                }));
                            }
                        }
                        ContentBlock::Reasoning { .. } => {}
                        ContentBlock::Image { source } => {
                            let part = image_block(source, supports_vision);
                            // Keep parallel tool results contiguous: pixels belong inside
                            // the preceding result, not between two result blocks.
                            if let Some(result) =
                                content.last_mut().and_then(|b| b.get_mut("content"))
                            {
                                crate::image::append_result_image(result, part);
                            } else {
                                content.push(part);
                            }
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            content.push(serde_json::json!({
                                "type": "tool_use",
                                "id": id.as_str(),
                                "name": name,
                                "input": input,
                            }));
                        }
                    }
                }
                if !content.is_empty()
                    && let Some(eff) = pending_effort
                {
                    merged.push_effort_update(eff);
                }
                merged.push("user", content, src);
            }
            Role::System => {
                let text = msg.text();
                if !text.is_empty() {
                    if let Some(eff) = pending_effort {
                        merged.push_effort_update(eff);
                    }
                    merged.push(
                        "user",
                        vec![serde_json::json!({
                            "type": "text",
                            "text": text,
                        })],
                        src,
                    );
                }
            }
        }
    }

    merged.finish()
}

/// `{type:"image", source:{type:"base64", …}}` when the model takes images and
/// the source resolves under the cap; otherwise the `[image file: …]` text
/// placeholder (spec §1).
fn image_block(source: &ImageSource, supports_vision: bool) -> Value {
    if supports_vision && let Some((mime, b64)) = crate::openai_compat::load_image_payload(source) {
        return serde_json::json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": mime,
                "data": b64,
            },
        });
    }
    serde_json::json!({
        "type": "text",
        "text": crate::image::image_fallback_text(source),
    })
}

pub fn deep_merge(target: &mut Value, source: &Value) {
    match (target, source) {
        (Value::Object(target_map), Value::Object(source_map)) => {
            for (key, val) in source_map {
                match target_map.get_mut(key) {
                    Some(target_val) => deep_merge(target_val, val),
                    None => {
                        target_map.insert(key.clone(), val.clone());
                    }
                }
            }
        }
        (target, source) => {
            *target = source.clone();
        }
    }
}

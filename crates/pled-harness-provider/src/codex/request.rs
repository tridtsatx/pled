//! Request body construction for the OpenAI Responses API.
//!
//! Images: user messages carry `input_image` parts (`image_url` = `data:` URL, bytes
//! loaded lazily from the image store) after the `input_text` part; models without
//! vision get text placeholders. Images returned by tools go into one user follow-up
//! message after the whole run of `function_call_output` items (a plain-string `output`
//! cannot hold pixels).

use pled_harness_types::{
    ContentBlock, Effort, ImageSource, ProviderConfig, ProviderDefaults, Role,
};
use serde_json::Value;

use super::{CHATGPT_RESPONSES_URL, OPENAI_RESPONSES_URL, reasoning};
use crate::CompletionRequest;

pub const REASONING_KEYWORDS: &[&str] = &[
    "codex",
    "gemini",
    "o1",
    "o3",
    "o4",
    "gpt-5",
    "gpt-6",
    "deepseek-r",
    "qwq",
    "thinking",
    "reason",
    "glm-5",
    "kimi-k2",
    "claude",
    "minimax",
];

/// Build the JSON body for `req` in OpenAI Responses API format.
pub fn build_responses_body(
    cfg: &ProviderConfig,
    defaults: &ProviderDefaults,
    is_oauth: bool,
    req: &CompletionRequest,
) -> Value {
    build_body(cfg, defaults, is_oauth, req, None)
}

pub(super) fn build_body(
    cfg: &ProviderConfig,
    defaults: &ProviderDefaults,
    is_oauth: bool,
    req: &CompletionRequest,
    declared: Option<bool>,
) -> Value {
    let pin = cfg.models.iter().find(|m| m.id == req.model);
    let vision = crate::vision::resolve(&req.model, pin, declared, crate::vision::heuristic_vision);
    let mut instructions = if req.system_dynamic.is_empty() {
        req.system_static.clone()
    } else if req.system_static.is_empty() {
        req.system_dynamic.clone()
    } else {
        format!("{}\n\n{}", req.system_static, req.system_dynamic)
    };

    let reasoning_on = reasoning_enabled_for(cfg, &req.model);
    let url = if is_oauth {
        CHATGPT_RESPONSES_URL
    } else if cfg.base_url.trim().is_empty() {
        OPENAI_RESPONSES_URL
    } else {
        cfg.base_url.trim()
    };
    let live_updates = reasoning_on
        && crate::effort_updates::effort_update_wire(
            "codex",
            url,
            pled_harness_types::ProviderDialect::Codex,
            &req.model,
        ) == Some(crate::effort_updates::EffortUpdateWire::OpenAiResponsesConfigUpdate)
        && crate::effort_updates::has_effort_updates(&req.messages);
    let map_effort = |effort: Effort| match cfg.effort_map.get(effort.as_str()) {
        Some(override_val) => override_val.clone(),
        None => match effort {
            Effort::Low => "low".to_string(),
            Effort::Medium => "medium".to_string(),
            Effort::High | Effort::XHigh | Effort::Max => "high".to_string(),
        },
    };
    let scope = std::cell::OnceCell::new();

    let mut input = Vec::new();
    let mut pending_tool_images: Vec<Value> = Vec::new();
    for (index, msg) in req.messages.iter().enumerate() {
        if msg.role != Role::Tool && !pending_tool_images.is_empty() {
            input.push(tool_images_item(std::mem::take(&mut pending_tool_images)));
        }
        if live_updates && let Some(upd) = msg.meta.effort_before {
            if !pending_tool_images.is_empty() {
                input.push(tool_images_item(std::mem::take(&mut pending_tool_images)));
            }
            let item = serde_json::json!({
                "type": "configuration_update",
                "reasoning": { "effort": map_effort(upd.to) },
            });
            if input
                .last()
                .and_then(|v| v.get("type"))
                .and_then(Value::as_str)
                == Some("configuration_update")
            {
                if let Some(last) = input.last_mut() {
                    *last = item;
                }
            } else {
                input.push(item);
            }
        }
        match msg.role {
            Role::User => {
                let has_images = msg
                    .content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::Image { .. }));
                if !vision || !has_images {
                    input.push(serde_json::json!({
                        "type": "message",
                        "role": "user",
                        "content": [{
                            "type": "input_text",
                            "text": crate::image::text_with_image_fallbacks(msg),
                        }]
                    }));
                    continue;
                }
                let mut text = msg.text();
                let mut content: Vec<Value> = Vec::new();
                for block in &msg.content {
                    if let ContentBlock::Image { source } = block {
                        match crate::openai_compat::load_image_payload(source) {
                            Some((mime, b64)) => content.push(serde_json::json!({
                                "type": "input_image",
                                "image_url": format!("data:{mime};base64,{b64}"),
                            })),
                            None => {
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(&crate::image::image_fallback_text(source));
                            }
                        }
                    }
                }
                let mut parts = Vec::with_capacity(content.len() + 1);
                parts.push(serde_json::json!({
                    "type": "input_text",
                    "text": text,
                }));
                parts.extend(content);
                input.push(serde_json::json!({
                    "type": "message",
                    "role": "user",
                    "content": parts,
                }));
            }
            Role::Assistant => {
                let start = input.len();
                // `input_image` is only valid on user input; degrade to text.
                let text = crate::image::text_with_image_fallbacks(msg);
                if !text.is_empty() {
                    input.push(serde_json::json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{
                            "type": "output_text",
                            "text": text,
                        }]
                    }));
                }
                for block in &msg.content {
                    if let ContentBlock::ToolUse {
                        id,
                        name,
                        input: tool_input,
                    } = block
                    {
                        let args = if tool_input.is_object() || tool_input.is_array() {
                            tool_input.to_string()
                        } else {
                            "{}".to_string()
                        };
                        input.push(serde_json::json!({
                            "type": "function_call",
                            "call_id": id.as_str(),
                            "name": name,
                            "arguments": args,
                        }));
                    }
                }
                if reasoning_on && req.history_cut_at.is_none_or(|cut| index < cut) {
                    for block in &msg.content {
                        if let ContentBlock::Reasoning {
                            signature: Some(sig),
                            ..
                        } = block
                            && let Some(scope) =
                                scope.get_or_init(|| reasoning::scope(url, &req.model))
                        {
                            reasoning::replay(sig, scope, start, &mut input);
                        }
                    }
                }
            }
            Role::Tool => {
                for block in &msg.content {
                    match block {
                        ContentBlock::ToolResult {
                            call_id,
                            content,
                            is_error,
                        } => {
                            let output = if *is_error {
                                format!("[Error] {content}")
                            } else {
                                content.clone()
                            };
                            input.push(serde_json::json!({
                                "type": "function_call_output",
                                "call_id": call_id.as_str(),
                                "output": output,
                            }));
                        }
                        ContentBlock::Image { source } => pending_tool_images.push(if vision {
                            image_part(source)
                        } else {
                            serde_json::json!({
                                "type": "input_text",
                                "text": crate::image::image_fallback_text(source),
                            })
                        }),
                        ContentBlock::Text { .. }
                        | ContentBlock::Reasoning { .. }
                        | ContentBlock::ToolUse { .. } => {}
                    }
                }
            }
            Role::System => {
                let text = msg.text();
                if text.is_empty() {
                    continue;
                }
                // Hoisting a mid-history update would invalidate the entire cached prefix.
                if input.is_empty() {
                    if !instructions.is_empty() {
                        instructions.push_str("\n\n");
                    }
                    instructions.push_str(&text);
                } else {
                    input.push(serde_json::json!({
                        "type": "message",
                        "role": "system",
                        "content": [{"type": "input_text", "text": text}],
                    }));
                }
            }
        }
    }
    if !pending_tool_images.is_empty() {
        input.push(tool_images_item(pending_tool_images));
    }

    let mut body = serde_json::Map::new();
    body.insert("model".to_string(), serde_json::json!(req.model));
    body.insert("instructions".to_string(), serde_json::json!(instructions));
    body.insert("input".to_string(), Value::Array(input));
    body.insert("stream".to_string(), serde_json::json!(true));
    body.insert("store".to_string(), serde_json::json!(false));
    // Core keys by session:agent. Forks inherit history, not affinity: their
    // instructions and tool sets can differ, and their continuations diverge.
    if let Some(key) = req.cache_key.as_deref().filter(|s| !s.is_empty()) {
        body.insert("prompt_cache_key".into(), Value::String(key.into()));
    }

    if !req.tools.is_empty() {
        let tools_val: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                serde_json::json!({
                    "type": "function",
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.input_schema,
                    "strict": false,
                })
            })
            .collect();
        body.insert("tools".to_string(), Value::Array(tools_val));
        body.insert("tool_choice".to_string(), serde_json::json!("auto"));
        body.insert("parallel_tool_calls".into(), Value::Bool(true));
    }

    if !is_oauth && let Some(max_tokens) = req.max_output_tokens {
        body.insert(
            "max_output_tokens".to_string(),
            serde_json::json!(max_tokens),
        );
    }

    if reasoning_on {
        body.insert(
            "include".into(),
            serde_json::json!(["reasoning.encrypted_content"]),
        );
        let fallback_effort = req.effort.unwrap_or(defaults.effort.unwrap_or_default());
        let effort = if live_updates {
            crate::effort_updates::pinned_initial_effort(&req.messages, fallback_effort)
        } else {
            fallback_effort
        };
        let effort_str = map_effort(effort);
        body.insert(
            "reasoning".to_string(),
            serde_json::json!({
                "effort": effort_str,
                "summary": "auto"
            }),
        );
    }

    let mut body_val = Value::Object(body);
    if let Some(extra) = &cfg.extra_body
        && extra.is_object()
    {
        deep_merge(&mut body_val, extra);
    }
    body_val
}

pub fn reasoning_enabled_for(cfg: &ProviderConfig, model: &str) -> bool {
    let model_cfg = cfg.models.iter().find(|m| m.id == model);
    if let Some(m) = model_cfg
        && let Some(r) = m.reasoning
    {
        return r;
    }
    if let Some(r) = cfg.reasoning {
        return r;
    }
    model_heuristic_reasoning(model)
}

pub fn model_heuristic_reasoning(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    REASONING_KEYWORDS.iter().any(|&k| lower.contains(k))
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

/// `input_image` part, or an `input_text` note when the bytes are gone.
fn image_part(source: &ImageSource) -> Value {
    match crate::openai_compat::load_image_payload(source) {
        Some((mime, b64)) => serde_json::json!({
            "type": "input_image",
            "image_url": format!("data:{mime};base64,{b64}"),
        }),
        None => serde_json::json!({
            "type": "input_text",
            "text": crate::image::image_fallback_text(source),
        }),
    }
}

fn tool_images_item(parts: Vec<Value>) -> Value {
    let mut content = vec![serde_json::json!({
        "type": "input_text",
        "text": "Images returned by the tool call(s) above:",
    })];
    content.extend(parts);
    serde_json::json!({ "type": "message", "role": "user", "content": content })
}

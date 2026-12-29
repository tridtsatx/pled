//! Build Chat Completions headers, messages and request bodies.

use std::sync::atomic::Ordering;

use pled_harness_types::{
    ContentBlock, ImageSource, ImageTransport, Role, ThinkingMode, ToolResultMode,
};
use serde_json::Value;

use super::OpenAiCompat;
use crate::CompletionRequest;
use crate::compat::{Compat, PLACEHOLDER, ReasoningWire};

impl OpenAiCompat {
    /// Outgoing HTTP headers for one request: opencode client/session/request
    /// headers when enabled by `self.compat`, plus any configured `cfg.headers`
    /// (which win on case-insensitive name collision).
    pub(crate) fn request_headers(&self, cache_key: Option<&str>) -> Vec<(String, String)> {
        let mut headers = if self.compat.opencode_headers {
            let session_id = cache_key
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| crate::opencode::fallback_session_id());
            crate::opencode::opencode_headers(session_id)
        } else {
            Vec::new()
        };
        for (k, v) in &self.cfg.headers {
            if let Some(existing) = headers
                .iter_mut()
                .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
            {
                *existing = (k.clone(), v.clone());
            } else {
                headers.push((k.clone(), v.clone()));
            }
        }
        headers
    }

    /// The JSON body for `req` (public for tests and `pled run --debug-request`).
    pub fn build_body(&self, req: &CompletionRequest) -> Value {
        let system_content = if req.system_dynamic.is_empty() {
            req.system_static.clone()
        } else if req.system_static.is_empty() {
            req.system_dynamic.clone()
        } else {
            format!("{}\n\n{}", req.system_static, req.system_dynamic)
        };

        let model_cfg = self.cfg.models.iter().find(|m| m.id == req.model);
        let wire_tools = if model_cfg.is_none_or(|m| m.tools_or(true)) {
            self.cfg.compat.wire_tools(&req.tools)
        } else {
            Vec::new()
        };
        let replay = self.replay_for(&req.model, model_cfg, !wire_tools.is_empty());
        let replay_start = replay.map_or(0, |rules| rules.start(req));
        // Gateways that relay Anthropic's cache markers get them after the system
        // prompt, on the messages the request names and as the request-level automatic
        // breakpoint on the last block.
        let explicit_cache = !req.system_static.is_empty()
            && self
                .compat
                .explicit_cache_prefixes
                .iter()
                .any(|prefix| req.model.starts_with(prefix));

        let mut messages = Vec::with_capacity(1 + req.messages.len());
        messages.push(if explicit_cache {
            crate::compat_cache::system_message(&req.system_static, &req.system_dynamic)
        } else {
            serde_json::json!({
                "role": "system",
                "content": system_content,
            })
        });
        // `wire_start[i]`: the wire position of the first message source message `i` yields.
        let mut wire_start: Vec<usize> = Vec::with_capacity(req.messages.len());

        // A provider set to `text_only` never sees an image part, even for a
        // model that can read them: some gateways mis-render the unexpected
        // content type instead of erroring, and a wrong image is worse than a
        // clear placeholder.
        let vision = self.vision_for(&req.model)
            && self.cfg.compat.image_transport == ImageTransport::DataUrl;
        let effort_wire = crate::effort_updates::effort_update_wire(
            &self.id,
            &self.cfg.base_url,
            self.cfg.effective_dialect(),
            &req.model,
        );
        let reasoning_on = model_cfg
            .and_then(|m| m.reasoning)
            .or(self.cfg.reasoning)
            .unwrap_or_else(|| {
                effort_wire
                    == Some(crate::effort_updates::EffortUpdateWire::OpenRouterChatConfigUpdate)
                    || self.compat.heuristic_reasoning(&req.model)
            });
        let wire = match self.compat.reasoning_wire(&req.model) {
            // `thinking_mode = "always"` asks for the field even where the
            // endpoint's quirks say nothing: fall back to the plain OpenAI one.
            ReasoningWire::Unsupported if self.cfg.compat.thinking_mode == ThinkingMode::Always => {
                ReasoningWire::ReasoningEffort
            }
            wire => wire,
        };
        let live_updates = self.cfg.compat.sends_thinking_for(reasoning_on)
            && effort_wire
                == Some(crate::effort_updates::EffortUpdateWire::OpenRouterChatConfigUpdate)
            && crate::effort_updates::has_effort_updates(&req.messages);
        let map_effort =
            |effort: pled_harness_types::Effort| match self.cfg.effort_map.get(effort.as_str()) {
                Some(override_val) => override_val.clone(),
                None => Compat::effort_str(wire, effort).to_string(),
            };
        // Images returned by tools: chat completions cannot carry them in `tool`
        // messages, so they follow the whole run of tool results as one user message.
        let mut pending_tool_images: Vec<Value> = Vec::new();

        for (index, msg) in req.messages.iter().enumerate() {
            if msg.role != Role::Tool && !pending_tool_images.is_empty() {
                messages.push(tool_images_message(std::mem::take(
                    &mut pending_tool_images,
                )));
            }
            if live_updates && let Some(upd) = msg.meta.effort_before {
                if !pending_tool_images.is_empty() {
                    messages.push(tool_images_message(std::mem::take(
                        &mut pending_tool_images,
                    )));
                }
                let item = serde_json::json!({
                    "role": "system",
                    "content": "",
                    "configuration_update": { "reasoning": { "effort": map_effort(upd.to) } },
                });
                if messages
                    .last()
                    .and_then(|v| v.get("configuration_update"))
                    .is_some()
                {
                    if let Some(last) = messages.last_mut() {
                        *last = item;
                    }
                } else {
                    messages.push(item);
                }
            }
            wire_start.push(messages.len());
            match msg.role {
                Role::User => {
                    let has_images = msg
                        .content
                        .iter()
                        .any(|b| matches!(b, ContentBlock::Image { .. }));
                    if !vision || !has_images {
                        // No vision (or no images): a plain string keeps the
                        // wire shape unchanged; images degrade to placeholders.
                        messages.push(serde_json::json!({
                            "role": "user",
                            "content": crate::image::text_with_image_fallbacks(msg),
                        }));
                        continue;
                    }
                    let mut text = msg.text();
                    let mut parts: Vec<Value> = Vec::new();
                    for block in &msg.content {
                        if let ContentBlock::Image { source } = block {
                            match load_image_payload(source) {
                                Some((mime, b64)) => parts.push(serde_json::json!({
                                    "type": "image_url",
                                    "image_url": {
                                        "url": format!("data:{mime};base64,{b64}"),
                                    },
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
                    let mut content = Vec::with_capacity(parts.len() + 1);
                    content.push(serde_json::json!({ "type": "text", "text": text }));
                    content.extend(parts);
                    messages.push(serde_json::json!({
                        "role": "user",
                        "content": content,
                    }));
                }
                Role::System => {
                    messages.push(serde_json::json!({
                        "role": "system",
                        "content": crate::image::text_with_image_fallbacks(msg),
                    }));
                }
                Role::Assistant => {
                    // Images are only valid on user turns; degrade any that
                    // ended up in assistant history.
                    let mut text = crate::image::text_with_image_fallbacks(msg);
                    let mut tool_calls = Vec::new();
                    for block in &msg.content {
                        if let ContentBlock::ToolUse { id, name, input } = block {
                            tool_calls.push(serde_json::json!({
                                "id": self.compat.tool_id(id.as_str()),
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": input.to_string(),
                                },
                            }));
                        }
                    }

                    let mut assistant_msg = serde_json::Map::new();
                    assistant_msg.insert("role".to_string(), serde_json::json!("assistant"));
                    if let Some(rules) = replay
                        && let Some(reasoning) = rules.text(
                            msg,
                            &self.id,
                            &req.model,
                            index >= replay_start,
                            !tool_calls.is_empty(),
                        )
                    {
                        assistant_msg.insert(rules.field.into(), Value::String(reasoning));
                    }
                    if tool_calls.is_empty() {
                        assistant_msg.insert("content".to_string(), serde_json::json!(text));
                    } else {
                        if text.is_empty() && self.compat.text_for_tool_calls {
                            text = PLACEHOLDER.to_string();
                        }
                        let content_val =
                            if text.is_empty() && !replay.is_some_and(|r| r.empty_content) {
                                Value::Null
                            } else {
                                Value::String(text)
                            };
                        assistant_msg.insert("content".to_string(), content_val);
                        assistant_msg.insert("tool_calls".to_string(), Value::Array(tool_calls));
                    }
                    messages.push(Value::Object(assistant_msg));
                }
                Role::Tool => {
                    for block in &msg.content {
                        match block {
                            ContentBlock::ToolResult {
                                call_id, content, ..
                            } => {
                                messages.push(serde_json::json!({
                                    "role": "tool",
                                    "tool_call_id": self.compat.tool_id(call_id.as_str()),
                                    "content": self.render_tool_result(content),
                                }));
                            }
                            ContentBlock::Image { source } => {
                                pending_tool_images.push(if vision {
                                    image_part(source)
                                } else {
                                    serde_json::json!({
                                        "type": "text",
                                        "text": crate::image::image_fallback_text(source),
                                    })
                                });
                            }
                            ContentBlock::Text { .. }
                            | ContentBlock::Reasoning { .. }
                            | ContentBlock::ToolUse { .. } => {}
                        }
                    }
                }
            }
        }
        if !pending_tool_images.is_empty() {
            messages.push(tool_images_message(pending_tool_images));
        }
        if explicit_cache {
            // The wire position that ends each requested source message.
            let ends: Vec<usize> = req
                .cache_breakpoints
                .iter()
                .filter(|&&i| i < wire_start.len())
                .map(|&i| wire_start.get(i + 1).map_or(messages.len(), |&next| next) - 1)
                .collect();
            crate::compat_cache::mark_user_messages(&mut messages, &ends, 1);
        }

        let mut body = serde_json::Map::new();
        body.insert("model".to_string(), serde_json::json!(req.model));
        body.insert("messages".to_string(), Value::Array(messages));
        if explicit_cache {
            // The tail breakpoint: on the last block whatever its role (see `compat_cache`).
            body.insert("cache_control".to_string(), crate::compat_cache::marker());
        }
        body.insert("stream".to_string(), serde_json::json!(true));
        body.insert(
            "stream_options".to_string(),
            serde_json::json!({ "include_usage": true }),
        );

        if !wire_tools.is_empty() {
            let tools_val: Vec<Value> = wire_tools
                .iter()
                .map(|def| {
                    serde_json::json!({
                        "type": "function",
                        "function": {
                            "name": def.name,
                            "description": def.description,
                            "parameters": self.compat.clean_schema(&def.input_schema),
                        }
                    })
                })
                .collect();
            body.insert("tools".to_string(), Value::Array(tools_val));
            body.insert("tool_choice".to_string(), serde_json::json!("auto"));
        }

        let max_tokens = req.max_output_tokens.or(self.compat.default_max_tokens);
        if let Some(max_tokens) = max_tokens
            && self.cfg.compat.sends_max_output_tokens()
        {
            body.insert(
                self.compat.max_tokens_field.key().to_string(),
                serde_json::json!(max_tokens),
            );
        }

        if self.cfg.compat.sends_thinking_for(reasoning_on) {
            let fallback_effort = req
                .effort
                .unwrap_or(self.defaults.effort.unwrap_or_default());
            let effort = if live_updates {
                crate::effort_updates::pinned_initial_effort(&req.messages, fallback_effort)
            } else {
                fallback_effort
            };
            let effort_str = map_effort(effort);
            match wire {
                ReasoningWire::Unsupported => {}
                ReasoningWire::ReasoningEffort | ReasoningWire::ReasoningEffortTiered => {
                    body.insert(
                        "reasoning_effort".to_string(),
                        serde_json::json!(effort_str),
                    );
                }
                ReasoningWire::ReasoningObject => {
                    body.insert(
                        "reasoning".to_string(),
                        serde_json::json!({ "effort": effort_str }),
                    );
                }
                ReasoningWire::ThinkingToggle => {
                    body.insert(
                        "thinking".to_string(),
                        serde_json::json!({ "type": "enabled" }),
                    );
                }
            }
        }

        let mut body_val = Value::Object(body);
        if let Some(extra) = &self.cfg.extra_body
            && extra.is_object()
        {
            deep_merge(&mut body_val, extra);
        }
        if let Value::Object(body) = &mut body_val {
            let strict = self
                .zdr_only
                .as_ref()
                .is_some_and(|on| on.load(Ordering::Relaxed));
            crate::zdr::route_zdr_only(body, &self.cfg.base_url, strict);
        }
        body_val
    }

    /// The text a tool result contributes to the conversation. `Text` is the
    /// historical shape; `TextWithJson` keeps the rendered text and appends the
    /// structured payload, for a gateway that wants to parse the result itself
    /// without Pled Harness dropping the human-readable half.
    fn render_tool_result(&self, content: &str) -> Value {
        match self.cfg.compat.tool_result_mode {
            ToolResultMode::Text => Value::String(content.to_string()),
            ToolResultMode::TextWithJson => match serde_json::from_str::<Value>(content) {
                Ok(parsed) if parsed.is_object() || parsed.is_array() => {
                    serde_json::json!([content, parsed])
                }
                // Not JSON, or a bare scalar: there is no structured half to add,
                // so the text stands alone rather than being mangled.
                _ => Value::String(content.to_string()),
            },
        }
    }
}

/// Wire-ready `(mime, base64)` of an image block: stored images come from the
/// content-addressed store through the shared base64 cache (see `image_cache`), files
/// and inline bytes through [`crate::image::load_image_data`]. `None` when the bytes are
/// gone or over the cap; the caller degrades to [`crate::image::image_fallback_text`].
pub(crate) fn load_image_payload(source: &ImageSource) -> Option<(String, String)> {
    match source {
        ImageSource::Stored { mime, hash, .. } => match crate::image_cache::payload(hash) {
            Ok(payload) => Some((mime.clone(), payload.to_string())),
            Err(err) => {
                log::warn!("image {hash} left out of the request: {err}");
                None
            }
        },
        ImageSource::Path(_) | ImageSource::Bytes { .. } | ImageSource::Upload { .. } => {
            crate::image::load_image_data(source, crate::image::MAX_IMAGE_BYTES)
        }
    }
}

/// One `image_url` part for an image, or a text part when its bytes are gone.
fn image_part(source: &ImageSource) -> Value {
    match load_image_payload(source) {
        Some((mime, b64)) => serde_json::json!({
            "type": "image_url",
            "image_url": { "url": format!("data:{mime};base64,{b64}") },
        }),
        None => serde_json::json!({
            "type": "text",
            "text": crate::image::image_fallback_text(source),
        }),
    }
}

/// The user follow-up carrying images that tools returned.
fn tool_images_message(parts: Vec<Value>) -> Value {
    let mut content = vec![serde_json::json!({
        "type": "text",
        "text": "Images returned by the tool call(s) above:",
    })];
    content.extend(parts);
    serde_json::json!({ "role": "user", "content": content })
}

fn deep_merge(target: &mut Value, source: &Value) {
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

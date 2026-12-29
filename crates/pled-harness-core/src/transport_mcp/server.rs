//! `ToolServer` implementation and MCP result/image encoding for loop transports.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use pled_harness_mcp::server::{CancelSignal, Content, ServedTool, ToolCallOutcome, ToolServer};
use pled_harness_types::{ContentBlock, ImageSource, Message, ToolDefinition};
use serde_json::Value;

use super::bridge::{InFlightGuard, TurnBridge};

/// Lists the tools the external session was opened with (`--allowedTools` and the
/// stable-prompt hash are built from the same list), not the agent's whole registry:
/// a tool the CLI lists but does not allow is refused by the CLI itself and never
/// reaches Pled, and lazy tools must stay behind the lazy-tool dispatcher.
/// Holds no `Agent`, so the accept loop forms no cycle with
/// `Agent -> ExternalState -> TransportMcpEndpoint`.
pub(super) struct TransportToolServer {
    pub(super) transport_id: String,
    pub(super) tools: Vec<ToolDefinition>,
    pub(super) bridge: Arc<TurnBridge>,
}

#[async_trait]
impl ToolServer for TransportToolServer {
    fn tools(&self) -> Vec<ServedTool> {
        let always_load = self.transport_id == pled_harness_transport::ANTIGRAVITY_ID;
        let meta = always_load.then(|| serde_json::json!({ "antigravity/alwaysLoad": true }));
        self.tools
            .iter()
            .map(|def| ServedTool {
                name: def.name.clone(),
                description: def.description.clone(),
                input_schema: def.input_schema.clone(),
                meta: meta.clone(),
            })
            .collect()
    }

    async fn call(
        &self,
        name: &str,
        arguments: Value,
        mcp_cancel: CancelSignal,
    ) -> ToolCallOutcome {
        let Some(active) = self.bridge.current() else {
            return ToolCallOutcome::error("tool calls are unavailable outside an active turn");
        };
        if active.cancel.is_cancelled() || mcp_cancel.is_cancelled() {
            return ToolCallOutcome::error("cancelled");
        }

        let _inflight = InFlightGuard::enter(Arc::clone(&active));

        // Link the MCP request's cancel signal with the turn's cancel token.
        let linked_cancel = active.cancel.child_token();
        let linked_clone = linked_cancel.clone();
        let cancel_forwarder = tokio::spawn(async move {
            tokio::select! {
                _ = mcp_cancel.cancelled() => linked_clone.cancel(),
                _ = linked_clone.cancelled() => {}
            }
        });

        let streamed = active.has_streamed_candidate(name);
        let outcome = if streamed {
            match active.claim_or_synthesize(name, &arguments).await {
                Ok(pending) => {
                    let out = crate::turn::tools::execute_one(
                        &active.session,
                        &active.agent,
                        &linked_cancel,
                        pending,
                    )
                    .await;
                    message_to_mcp_outcome(&out.result)
                }
                Err(err) => ToolCallOutcome::error(format!("failed to record tool call: {err}")),
            }
        } else {
            let _serial = active.unstreamed_serial.lock().await;
            if linked_cancel.is_cancelled() {
                ToolCallOutcome::error("cancelled")
            } else {
                match active.claim_or_synthesize(name, &arguments).await {
                    Ok(pending) => {
                        let out = crate::turn::tools::execute_one(
                            &active.session,
                            &active.agent,
                            &linked_cancel,
                            pending,
                        )
                        .await;
                        message_to_mcp_outcome(&out.result)
                    }
                    Err(err) => {
                        ToolCallOutcome::error(format!("failed to record tool call: {err}"))
                    }
                }
            }
        };

        linked_cancel.cancel();
        cancel_forwarder.abort();
        outcome
    }
}

/// Convert a committed `Role::Tool` [`Message`] into an MCP [`ToolCallOutcome`].
pub(crate) fn message_to_mcp_outcome(msg: &Message) -> ToolCallOutcome {
    let mut content = Vec::new();
    let mut is_error = false;
    for block in &msg.content {
        match block {
            ContentBlock::ToolResult {
                content: text,
                is_error: err,
                ..
            } => {
                is_error |= *err;
                content.push(Content::text(text.clone()));
            }
            ContentBlock::Text { text } => {
                content.push(Content::text(text.clone()));
            }
            ContentBlock::Image { source } => {
                if let Some((mime, b64)) = load_image_b64(source) {
                    content.push(Content::image(b64, mime));
                } else {
                    content.push(Content::text(
                        pled_harness_provider::image::image_fallback_text(source),
                    ));
                }
            }
            ContentBlock::Reasoning { .. } | ContentBlock::ToolUse { .. } => {}
        }
    }
    if content.is_empty() {
        content.push(Content::text(String::new()));
    }
    ToolCallOutcome { content, is_error }
}

/// Load any [`ImageSource`] (inline bytes, file path, or image-store hash) into
/// `(mime_type, base64)` within Pled Harness's image cap.
pub(crate) fn load_image_b64(source: &ImageSource) -> Option<(String, String)> {
    match source {
        ImageSource::Stored { hash, mime, .. } => {
            let bytes = pled_harness_image::store::load(hash).ok()?;
            if bytes.len() > pled_harness_provider::image::MAX_IMAGE_BYTES {
                return None;
            }
            Some((
                mime.clone(),
                base64::engine::general_purpose::STANDARD.encode(&bytes),
            ))
        }
        ImageSource::Bytes { .. } | ImageSource::Path(_) => {
            pled_harness_provider::image::load_image_data(
                source,
                pled_harness_provider::image::MAX_IMAGE_BYTES,
            )
        }
        ImageSource::Upload { .. } => None,
    }
}

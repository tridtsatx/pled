//! A loop transport (Claude Code, Antigravity) as a calibration target: the CLI keeps the
//! conversation, so a probe can only extend its session. Cuts and edits are out of reach;
//! what remains is the cache's behaviour on appended turns and over gaps.
//!
//! The first probe of a cache key opens a session whose first message is the whole probe
//! flattened to text; each later probe sends only its last user message.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use pled_harness_transport::{
    LoopTransport, McpServerSpec, SessionSpec, SystemPrompt, TransportEvent, TransportSession,
    UserInput,
};
use pled_harness_types::{ContentBlock, Effort, Message, StreamEvent, Usage};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::target::{Probe, Reading, SendError, Target, elapsed_ms};

#[cfg(test)]
#[path = "loop_target_tests.rs"]
mod loop_target_tests;

/// A probe that repeats the previous one has no new message to send: this stands in.
const REPEAT_TEXT: &str = "Reply OK again.";

struct Slot {
    session: Box<dyn TransportSession>,
    /// Messages of the last probe sent to it.
    sent: usize,
}

pub struct LoopTarget {
    transport: Arc<dyn LoopTransport>,
    model: String,
    effort: Option<Effort>,
    mcp: McpServerSpec,
    cwd: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Mutex<Slot>>>>,
}

impl LoopTarget {
    pub fn new(
        transport: Arc<dyn LoopTransport>,
        model: impl Into<String>,
        effort: Option<Effort>,
        mcp: McpServerSpec,
        cwd: PathBuf,
    ) -> Self {
        Self {
            transport,
            model: model.into(),
            effort,
            mcp,
            cwd,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Ends every session (their CLI processes).
    pub async fn close(&self) {
        let slots: Vec<_> = self.sessions.lock().await.drain().map(|(_, s)| s).collect();
        for slot in slots {
            slot.lock().await.session.close().await;
        }
    }
}

fn text_of(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            ContentBlock::Reasoning { .. }
            | ContentBlock::ToolUse { .. }
            | ContentBlock::ToolResult { .. }
            | ContentBlock::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The whole probe as one message: what a session that has seen nothing needs.
fn flatten(messages: &[Message]) -> String {
    messages
        .iter()
        .map(|m| format!("[{:?}]\n{}", m.role, text_of(m)))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[async_trait]
impl Target for LoopTarget {
    fn label(&self) -> String {
        format!("{}/{}", self.transport.id(), self.model)
    }

    fn can_cut(&self) -> bool {
        false
    }

    async fn close_sessions(&self) {
        self.close().await;
    }

    async fn send(&self, probe: &Probe) -> Result<Reading, SendError> {
        let slot = {
            let mut sessions = self.sessions.lock().await;
            match sessions.get(&probe.cache_key) {
                Some(slot) => Arc::clone(slot),
                None => {
                    let spec = SessionSpec {
                        cwd: self.cwd.clone(),
                        model: self.model.clone(),
                        effort: self.effort,
                        system: SystemPrompt {
                            stable: probe.system.clone(),
                            dynamic: String::new(),
                        },
                        mcp: self.mcp.clone(),
                        native_web_search: false,
                        resume: None,
                        fork_from: None,
                        seed: None,
                    };
                    let session = self
                        .transport
                        .open(spec)
                        .await
                        .map_err(|e| SendError::Failed(e.to_string()))?;
                    let slot = Arc::new(Mutex::new(Slot { session, sent: 0 }));
                    sessions.insert(probe.cache_key.clone(), Arc::clone(&slot));
                    slot
                }
            }
        };
        let mut slot = slot.lock().await;
        let text = match (slot.sent, probe.messages.len()) {
            (0, _) => flatten(&probe.messages),
            (sent, len) if len > sent => probe.messages.last().map(text_of).unwrap_or_default(),
            (sent, len) if len == sent => REPEAT_TEXT.to_string(),
            _ => {
                return Err(SendError::Unsupported(
                    "a loop transport only extends its session".into(),
                ));
            }
        };
        slot.sent = probe.messages.len();
        let started = Instant::now();
        let mut stream = slot
            .session
            .send(UserInput {
                text,
                images: Vec::new(),
            })
            .await
            .map_err(|e| SendError::Failed(e.to_string()))?;
        let mut reading = Reading {
            usage: Usage::default(),
            ttft_ms: None,
            total_ms: 0,
            text: String::new(),
            reasoning: None,
        };
        while let Some(event) = stream.next().await {
            match event.map_err(|e| SendError::Failed(e.to_string()))? {
                TransportEvent::Stream(StreamEvent::TextDelta { text }) => {
                    reading.ttft_ms.get_or_insert_with(|| elapsed_ms(started));
                    reading.text.push_str(&text);
                }
                TransportEvent::Stream(
                    StreamEvent::ReasoningDelta { .. } | StreamEvent::ToolCallStart { .. },
                ) => {
                    reading.ttft_ms.get_or_insert_with(|| elapsed_ms(started));
                }
                TransportEvent::TurnEnd { usage, .. } | TransportEvent::TurnUsage(usage) => {
                    reading.usage = usage
                }
                TransportEvent::Stream(_)
                | TransportEvent::ContextTokens(_)
                | TransportEvent::ContextWindow(_)
                | TransportEvent::ExternalSessionId(_)
                | TransportEvent::RateLimit(_)
                | TransportEvent::NativeToolResult { .. } => {}
            }
        }
        reading.total_ms = elapsed_ms(started);
        Ok(reading)
    }
}

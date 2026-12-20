//! Static `TranscriptItem` and tool-call -> ACP `SessionUpdate` mapping.

use std::path::Path;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, ContentChunk, ImageContent, SessionUpdate, TextContent,
    ToolCall as AcpToolCall, ToolCallContent, ToolCallId, ToolCallStatus,
    ToolCallUpdate as AcpToolCallUpdate, ToolKind,
};
use base64::Engine;
use pled_harness_types::transcript::{TranscriptItem, TranscriptKind};

use crate::tool_call::ToolRow;

use super::tool_status_to_acp;

pub(super) fn tool_call_update(item: &TranscriptItem, cwd: &Path) -> Vec<SessionUpdate> {
    let TranscriptKind::ToolCall {
        call_id,
        status,
        preview,
        name,
        title,
        ..
    } = &item.kind
    else {
        return Vec::new();
    };
    let row = ToolRow {
        name,
        title,
        preview,
    };
    let fields = row.update_fields(cwd).status(tool_status_to_acp(*status));
    vec![SessionUpdate::ToolCallUpdate(AcpToolCallUpdate::new(
        ToolCallId::new(call_id.as_str()),
        fields,
    ))]
}

pub(super) fn tool_call(item: &TranscriptItem, cwd: &Path) -> Vec<SessionUpdate> {
    let TranscriptKind::ToolCall {
        call_id,
        status,
        preview,
        name,
        title,
        ..
    } = &item.kind
    else {
        return Vec::new();
    };
    let row = ToolRow {
        name,
        title,
        preview,
    };
    vec![SessionUpdate::ToolCall(row.tool_call(
        call_id.as_str(),
        *status,
        cwd,
    ))]
}

pub(super) fn bash_command_tool_call(seq: u64, command: &str, output: &str) -> Vec<SessionUpdate> {
    let tool_call_id = ToolCallId::new(format!("cmd_{seq}"));
    let mut content = Vec::new();
    if !output.is_empty() {
        content.push(ToolCallContent::Content(Content::new(ContentBlock::Text(
            TextContent::new(output.to_owned()),
        ))));
    }
    vec![SessionUpdate::ToolCall(
        AcpToolCall::new(tool_call_id, format!("Bash: {command}"))
            .kind(ToolKind::Execute)
            .status(ToolCallStatus::Completed)
            .content(content),
    )]
}

/// Converts a static `TranscriptItem` into ACP session updates (used during
/// history replay); tool paths resolve against the session `cwd`.
pub fn transcript_item_to_session_updates(item: &TranscriptItem, cwd: &Path) -> Vec<SessionUpdate> {
    if !item.agent.is_main() {
        return Vec::new();
    }
    match &item.kind {
        TranscriptKind::User { text } => {
            vec![SessionUpdate::UserMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(text.clone())),
            ))]
        }
        TranscriptKind::Assistant { text, .. } => {
            if text.is_empty() {
                vec![]
            } else {
                vec![SessionUpdate::AgentMessageChunk(ContentChunk::new(
                    ContentBlock::Text(TextContent::new(text.clone())),
                ))]
            }
        }
        TranscriptKind::Reasoning { text, .. } => {
            if text.is_empty() {
                vec![]
            } else {
                vec![SessionUpdate::AgentThoughtChunk(ContentChunk::new(
                    ContentBlock::Text(TextContent::new(text.clone())),
                ))]
            }
        }
        TranscriptKind::ToolCall { .. } => tool_call(item, cwd),
        TranscriptKind::BashCommand {
            command, output, ..
        } => bash_command_tool_call(item.seq, command, output),
        TranscriptKind::Notice { level, text } => {
            vec![SessionUpdate::AgentMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(format!("[{level:?}] {text}\n"))),
            ))]
        }
        TranscriptKind::Images { images } => images
            .iter()
            .filter_map(|image| {
                // Bytes live in the shared image store; an evicted image is skipped.
                let bytes = pled_harness_image::store::load(&image.hash).ok()?;
                Some(SessionUpdate::UserMessageChunk(ContentChunk::new(
                    ContentBlock::Image(ImageContent::new(
                        base64::engine::general_purpose::STANDARD.encode(bytes),
                        image.mime.clone(),
                    )),
                )))
            })
            .collect(),
        // An editor has no chips: it gets the lines the model read.
        TranscriptKind::Files { files } => {
            vec![SessionUpdate::UserMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(pled_harness_types::reference_block(files))),
            ))]
        }
        TranscriptKind::Permission(_)
        | TranscriptKind::Question { .. }
        | TranscriptKind::AgentMessage { .. } => vec![],
    }
}

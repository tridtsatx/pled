//! Slash commands from an ACP prompt (`/compact`, `/clear`): the daemon runs
//! them as requests, not as a model turn, and the prompt ends once it has.

use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk, TextContent};

use super::*;

#[cfg(test)]
#[path = "session_commands_tests.rs"]
mod session_commands_tests;

impl SessionState {
    /// Runs `command` in place of a prompt turn and reports what it left: the
    /// transcript items it added (the compaction notice), the emptied plan of
    /// a clear, or a plain confirmation.
    pub(super) async fn run_command(
        &self,
        command: Command,
        acp_session_id: &AcpSessionId,
        cx: &ConnectionTo<AcpClient>,
    ) -> Result<AcpStopReason, AcpError> {
        // A command and a turn never overlap, and `is_busy` covers both.
        let _prompt_guard = self.prompt_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Ok(AcpStopReason::Cancelled);
        }
        let generation = self.cancellation_generation();
        let context = self.captured_context().await;
        if context.session.as_ref() != Some(&self.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        // Sent once, never retried: a compaction the daemon already started
        // must not run a second time after a reconnect.
        tokio::select! {
            _ = self.wait_for_cancellation(generation) => {
                return self.stop_after_interrupt(generation).await;
            }
            result = send_session_ok(&self.client, context.clone(), command.request()) => result?,
        }

        let (snapshot_context, snapshot) =
            request_prompt_snapshot_with_retry(self, context).await?;
        self.remember_context(&snapshot_context).await;
        let mut updates = Vec::new();
        {
            let mut mapping_state = self.mapping_state.lock().await;
            for item in &snapshot.transcript {
                match mapping_state.replay_transcript_item(item) {
                    Ok(item_updates) => updates.extend(item_updates),
                    Err(error) => {
                        self.set_fatal_error(error.clone());
                        let _ = self.close().await;
                        return Err(AcpError::Internal(error));
                    }
                }
            }
            if command == Command::Clear {
                updates.extend(event_to_session_updates(
                    &Event::ContextCleared,
                    &mut mapping_state,
                ));
            }
        }
        *self.initial_snapshot.lock().await = Some(InitialSnapshotState::from(&snapshot));
        let reported = updates.iter().any(|update| {
            matches!(
                update,
                SessionUpdate::AgentMessageChunk(_) | SessionUpdate::ToolCall(_)
            )
        });
        if !reported {
            updates.push(SessionUpdate::AgentMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(command.done_text())),
            )));
        }
        for update in updates {
            cx.send_notification(SessionNotification::new(acp_session_id.clone(), update))
                .map_err(AcpError::Protocol)?;
        }
        Ok(AcpStopReason::EndTurn)
    }
}

//! Message history, user message admissions and tool call inspections.

use std::sync::Arc;

use pled_harness_types::{AgentId, Message, SessionId};

use super::Store;
use crate::queries::{
    AdmissionCursor, MessageAdmission, MessageAdmissionPage, MessageAdmissionResult, MessagePage,
    MessageRow,
};
use crate::{StoreError, queries};

impl Store {
    /// `seq` is per (session, agent) and assigned by the core.
    pub async fn append_message(
        &self,
        session: &SessionId,
        agent: &AgentId,
        seq: u64,
        msg: &Message,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let msg = msg.clone();
        self.call(move |conn| queries::append_message(conn, &session, &agent, seq, &msg))
            .await
    }

    /// Same as [`Store::append_message`] but takes a shared message: no deep clone.
    pub async fn append_message_arc(
        &self,
        session: &SessionId,
        agent: &AgentId,
        seq: u64,
        msg: Arc<Message>,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::append_message(conn, &session, &agent, seq, &msg))
            .await
    }

    /// Update only `content_json` for an existing message (leaving FTS `text` untouched).
    pub async fn update_message_json(
        &self,
        session: &SessionId,
        agent: &AgentId,
        seq: u64,
        msg: Arc<Message>,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::update_message_json(conn, &session, &agent, seq, &msg))
            .await
    }

    pub async fn append_user_message(
        &self,
        session: &SessionId,
        agent: &AgentId,
        seq: u64,
        message_id: &str,
        fingerprint: u64,
        msg: &Message,
    ) -> Result<MessageAdmissionResult, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let message_id = message_id.to_string();
        let msg = msg.clone();
        self.call(move |conn| {
            queries::append_user_message(
                conn,
                &session,
                &agent,
                seq,
                &message_id,
                fingerprint,
                &msg,
            )
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn append_user_message_with_turn(
        &self,
        session: &SessionId,
        agent: &AgentId,
        seq: u64,
        message_id: &str,
        fingerprint: u64,
        turn_id: Option<&str>,
        msg: &Message,
    ) -> Result<MessageAdmissionResult, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let message_id = message_id.to_string();
        let turn_id = turn_id.map(str::to_string);
        let msg = msg.clone();
        self.call(move |conn| {
            queries::append_user_message_with_turn(
                conn,
                &session,
                &agent,
                seq,
                &message_id,
                fingerprint,
                turn_id.as_deref(),
                &msg,
            )
        })
        .await
    }

    pub async fn get_message_admission(
        &self,
        session: &SessionId,
        message_id: &str,
    ) -> Result<Option<MessageAdmission>, StoreError> {
        let session = session.clone();
        let message_id = message_id.to_string();
        self.call(move |conn| queries::get_message_admission(conn, &session, &message_id))
            .await
    }

    pub async fn load_message_admissions(&self) -> Result<Vec<MessageAdmission>, StoreError> {
        self.call(|conn| queries::load_message_admissions(conn))
            .await
    }

    pub async fn load_message_admissions_for_session(
        &self,
        session: &SessionId,
    ) -> Result<Vec<MessageAdmission>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::load_message_admissions_for_session(conn, &session))
            .await
    }

    pub async fn load_unresolved_message_admissions(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<Vec<MessageAdmission>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::load_unresolved_message_admissions(conn, &session, &agent))
            .await
    }

    pub async fn load_message_admissions_page(
        &self,
        limit: u32,
        cursor: Option<&AdmissionCursor>,
    ) -> Result<MessageAdmissionPage, StoreError> {
        let cursor = cursor.cloned();
        self.call(move |conn| queries::load_message_admissions_page(conn, limit, cursor.as_ref()))
            .await
    }

    pub async fn mark_message_admission_running(
        &self,
        session: &SessionId,
        message_id: &str,
        turn_id: &str,
    ) -> Result<bool, StoreError> {
        let session = session.clone();
        let message_id = message_id.to_string();
        let turn_id = turn_id.to_string();
        self.call(move |conn| {
            queries::mark_message_admission_running(conn, &session, &message_id, &turn_id)
        })
        .await
    }

    pub async fn mark_message_admission_terminal(
        &self,
        session: &SessionId,
        message_id: &str,
        terminal_stop: Option<&str>,
        terminal_error: Option<&str>,
    ) -> Result<bool, StoreError> {
        let session = session.clone();
        let message_id = message_id.to_string();
        let terminal_stop = terminal_stop.map(str::to_string);
        let terminal_error =
            queries::message::bound_terminal_error(terminal_error).map(str::to_string);
        self.call(move |conn| {
            queries::mark_message_admission_terminal(
                conn,
                &session,
                &message_id,
                terminal_stop.as_deref(),
                terminal_error.as_deref(),
            )
        })
        .await
    }

    pub async fn cancelled_message_seqs(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<std::collections::HashSet<u64>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::cancelled_message_seqs(conn, &session, &agent))
            .await
    }

    /// All messages of an agent in seq order.
    pub async fn load_messages(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<Vec<MessageRow>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::load_messages(conn, &session, &agent))
            .await
    }

    /// Up to `limit` messages with `seq < before` (or the last ones), ascending.
    pub async fn load_messages_before(
        &self,
        session: &SessionId,
        agent: &AgentId,
        before: Option<u64>,
        limit: u32,
    ) -> Result<Vec<MessageRow>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::load_messages_before(conn, &session, &agent, before, limit))
            .await
    }

    /// Up to `limit` live messages with `seq > after`, ascending: messages of
    /// admissions that ended interrupted, cancelled or skipped are skipped and the
    /// window is refilled past them, so a short page means the history ran out.
    pub async fn load_messages_after(
        &self,
        session: &SessionId,
        agent: &AgentId,
        after: Option<u64>,
        limit: u32,
    ) -> Result<MessagePage, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::load_messages_after(conn, &session, &agent, after, limit))
            .await
    }

    pub async fn max_message_seq(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<Option<u64>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::max_message_seq(conn, &session, &agent))
            .await
    }

    // --- tool inspections ---
    /// Persist one tool call's inspection record (insert or replace).
    pub async fn save_tool_inspection(
        &self,
        record: &crate::queries::ToolInspectionRecord,
    ) -> Result<(), StoreError> {
        let record = record.clone();
        self.call(move |conn| queries::tool_inspection::save_tool_inspection(conn, &record))
            .await
    }

    pub async fn load_tool_inspection(
        &self,
        session: &SessionId,
        agent: &AgentId,
        call_id: &pled_harness_types::CallId,
    ) -> Result<Option<crate::queries::ToolInspectionRecord>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let call_id = call_id.clone();
        self.call(move |conn| {
            queries::tool_inspection::load_tool_inspection(conn, &session, &agent, &call_id)
        })
        .await
    }
}

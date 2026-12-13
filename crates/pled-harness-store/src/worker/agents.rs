//! Agent creation, restore state and conversation handover.

use std::sync::Arc;

use pled_harness_types::{AgentId, AgentInfo, Message, SessionId};

use super::Store;
use crate::{StoreError, queries};

impl Store {
    pub async fn upsert_agent(
        &self,
        session: &SessionId,
        info: &AgentInfo,
        prompt: Option<&str>,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let info = info.clone();
        let prompt = prompt.map(str::to_string);
        self.call(move |conn| queries::upsert_agent(conn, &session, &info, prompt.as_deref()))
            .await
    }

    /// Returns false without creating the agent if its parent window is incomplete.
    pub async fn create_agent_with_history(
        &self,
        session: &SessionId,
        info: &AgentInfo,
        prompt: Option<&str>,
        tools: &[String],
        history: crate::SpawnHistory,
    ) -> Result<bool, StoreError> {
        let session = session.clone();
        let info = info.clone();
        let prompt = prompt.map(str::to_string);
        let tools = tools.to_vec();
        self.call(move |conn| {
            queries::create_agent_with_history(
                conn,
                &session,
                &info,
                prompt.as_deref(),
                &tools,
                &history,
            )
        })
        .await
    }

    pub async fn agent_restore(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<crate::AgentRestore, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::agent_restore(conn, &session, &agent))
            .await
    }

    pub async fn set_agent_stopped_by(
        &self,
        session: &SessionId,
        agent: &AgentId,
        stopped_by: Option<&str>,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let stopped_by = stopped_by.map(str::to_string);
        self.call(move |conn| {
            queries::set_agent_stopped_by(conn, &session, &agent, stopped_by.as_deref())
        })
        .await
    }

    pub async fn set_agent_external_session(
        &self,
        session: &SessionId,
        agent: &AgentId,
        external_session: Option<&crate::ExternalSessionRef>,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let external_session = external_session.cloned();
        self.call(move |conn| {
            queries::set_agent_external_session(conn, &session, &agent, external_session.as_ref())
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn detach_agent(
        &self,
        session: &SessionId,
        info: &AgentInfo,
        prompt: Option<&str>,
        rows: &[(u64, Arc<Message>)],
        retained_seqs: &[u64],
        summary_upto: Option<u64>,
        old_owner: &AgentId,
        new_owner: &AgentId,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let info = info.clone();
        let prompt = prompt.map(str::to_string);
        let rows = rows.to_vec();
        let retained_seqs = retained_seqs.to_vec();
        let old_owner = old_owner.clone();
        let new_owner = new_owner.clone();
        self.call(move |conn| {
            queries::detach_agent(
                conn,
                &session,
                &info,
                prompt.as_deref(),
                &rows,
                &retained_seqs,
                summary_upto,
                &old_owner,
                &new_owner,
            )
        })
        .await
    }

    pub async fn rollback_detach(
        &self,
        session: &SessionId,
        detached: &AgentId,
        rows: &[(u64, Arc<Message>)],
        old_owner: &AgentId,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let detached = detached.clone();
        let rows = rows.to_vec();
        let old_owner = old_owner.clone();
        self.call(move |conn| {
            queries::rollback_detach(conn, &session, &detached, &rows, &old_owner)
        })
        .await
    }

    /// One writer command and one row per agent, including its resume state.
    pub async fn agents_with_restore(
        &self,
        session: &SessionId,
    ) -> Result<Vec<(AgentInfo, crate::AgentRestore)>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::state::agents_with_restore(conn, &session))
            .await
    }

    pub async fn list_agents(&self, session: &SessionId) -> Result<Vec<AgentInfo>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::list_agents(conn, &session))
            .await
    }
}

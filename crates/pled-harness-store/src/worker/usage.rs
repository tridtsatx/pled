//! Per-turn usage accounting and context compaction records.

use pled_harness_types::{AgentId, SessionId, Usage, UsageTotals};

use super::Store;
use crate::{StoreError, queries};

impl Store {
    pub async fn add_usage(
        &self,
        session: &SessionId,
        agent: &AgentId,
        turn: u32,
        usage: &Usage,
        cost_usd: Option<f64>,
    ) -> Result<(), StoreError> {
        self.add_usage_for_turn(session, agent, turn, None, usage, cost_usd)
            .await
            .map(|_| ())
    }

    pub async fn add_usage_for_turn(
        &self,
        session: &SessionId,
        agent: &AgentId,
        turn: u32,
        turn_id: Option<&str>,
        usage: &Usage,
        cost_usd: Option<f64>,
    ) -> Result<bool, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let turn_id = turn_id.map(str::to_string);
        let usage = *usage;
        self.call(move |conn| {
            queries::add_usage_for_turn(
                conn,
                &session,
                &agent,
                turn,
                turn_id.as_deref(),
                &usage,
                cost_usd,
            )
        })
        .await
    }

    pub async fn record_usage_entry(
        &self,
        session: &SessionId,
        agent: &AgentId,
        turn: u32,
        turn_id: String,
        entry: queries::UsageEntry,
    ) -> Result<bool, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| {
            queries::state::insert_usage(conn, &session, &agent, turn, Some(&turn_id), &entry)
        })
        .await
    }

    /// The count includes only individually observed requests, not aggregate-only rows.
    pub async fn usage_with_requests(
        &self,
        session: &SessionId,
    ) -> Result<(UsageTotals, u64), StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::state::usage_with_requests(conn, &session))
            .await
    }

    /// Sums over the session; `context_*` fields stay zero (the core fills them).
    pub async fn usage_totals(&self, session: &SessionId) -> Result<UsageTotals, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::usage_totals(conn, &session))
            .await
    }

    /// Unbilled usage grouped by route for one session (used on resume to compute
    /// reference API-equivalent cost estimates without touching the SQLite schema).
    pub async fn session_unbilled_routes(
        &self,
        session: &SessionId,
    ) -> Result<Vec<queries::state::SessionUnbilledRoute>, StoreError> {
        let session = session.clone();
        self.call(move |conn| queries::state::session_unbilled_routes(conn, &session))
            .await
    }

    // --- compaction ---
    pub async fn save_compaction(
        &self,
        session: &SessionId,
        agent: &AgentId,
        summary: &str,
        upto_seq: u64,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        let summary = summary.to_string();
        self.call(move |conn| queries::save_compaction(conn, &session, &agent, &summary, upto_seq))
            .await
    }

    /// Persist a compaction run (summary and/or stats) in the `compaction` table.
    pub async fn record_compaction(
        &self,
        session: &SessionId,
        agent: &AgentId,
        record: queries::CompactionRecord,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::record_compaction(conn, &session, &agent, &record))
            .await
    }

    pub async fn load_compaction(
        &self,
        session: &SessionId,
        agent: &AgentId,
    ) -> Result<Option<(String, u64)>, StoreError> {
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| queries::load_compaction(conn, &session, &agent))
            .await
    }
}

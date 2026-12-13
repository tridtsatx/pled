//! What the context economy learns from a project's past sessions (spec
//! `2026-12-11-context-economy-design.md` §2 "Horizon N and gaps"): requests per user
//! turn, the user's think time between turns, and how long subagents of each model ran
//! and how many requests they made. Samples are read newest first,
//! capped by the caller's `limit`.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::{Store, StoreError};

#[cfg(test)]
#[path = "economy_tests.rs"]
mod economy_tests;

/// Samples of one project, newest sessions first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EconomySamples {
    /// Completed main turns by the provider/model that actually served them.
    pub requests_per_turn: HashMap<String, Vec<u32>>,
    /// Milliseconds from the end of a turn to the user's next message.
    pub think_ms: Vec<u64>,
    /// Per subagent model (`provider/model`): `(run ms, requests)` of finished runs.
    pub subagents: HashMap<String, Vec<(u64, u32)>>,
}

/// Samples of the sessions run in `cwd`: the main agents' last `limit` messages and the
/// last `limit` finished subagents.
pub fn economy_samples(
    conn: &Connection,
    cwd: &str,
    limit: u32,
) -> Result<EconomySamples, StoreError> {
    let mut out = EconomySamples::default();
    let mut turns = conn.prepare_cached(
        "SELECT u.economy_route, u.economy_requests
         FROM usage u JOIN sessions s ON s.id = u.session_id
         WHERE s.cwd = ?1 AND u.agent_id = 'main' AND u.economy_route IS NOT NULL AND u.economy_requests > 0
         ORDER BY u.id DESC LIMIT ?2;",
    )?;
    let mut samples = turns.query(params![cwd, limit])?;
    while let Some(row) = samples.next()? {
        out.requests_per_turn
            .entry(row.get(0)?)
            .or_default()
            .push(row.get(1)?);
    }
    let mut rows = conn
        .prepare_cached(
            "SELECT m.session_id, m.seq, m.role, m.hidden, m.created_at
             FROM messages m JOIN sessions s ON s.id = m.session_id
             WHERE s.cwd = ?1 AND m.agent_id = 'main'
             ORDER BY m.id DESC LIMIT ?2;",
        )?
        .query_map(params![cwd, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? != 0,
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));

    let mut session: Option<&str> = None;
    let mut last: Option<(&str, i64)> = None;
    for (sid, _, role, hidden, at) in &rows {
        if session != Some(sid.as_str()) {
            session = Some(sid.as_str());
            last = None;
        }
        if role == "user"
            && !hidden
            && let Some(("assistant", ended)) = last
        {
            out.think_ms.push(u64::try_from(*at - ended).unwrap_or(0));
        }
        last = Some((role.as_str(), *at));
    }

    let subs = conn
        .prepare_cached(
            "SELECT a.session_id, a.id, a.model, a.finished_at - a.started_at
             FROM agents a JOIN sessions s ON s.id = a.session_id
             WHERE s.cwd = ?1 AND a.kind = 'sub' AND a.status = 'finished'
               AND a.finished_at IS NOT NULL AND a.finished_at >= a.started_at
             ORDER BY a.started_at DESC LIMIT ?2;",
        )?
        .query_map(params![cwd, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut count = conn.prepare_cached(
        "SELECT COUNT(*) FROM messages WHERE session_id = ?1 AND agent_id = ?2 AND role = 'assistant';",
    )?;
    for (sid, id, model, ms) in subs {
        let requests: i64 = count.query_row(params![sid, id], |row| row.get(0))?;
        out.subagents.entry(model).or_default().push((
            u64::try_from(ms).unwrap_or(0),
            u32::try_from(requests).unwrap_or(0),
        ));
    }
    Ok(out)
}

impl Store {
    /// Annotate the existing turn, never a summary, ping or unfinished request.
    pub async fn record_economy_turn(
        &self,
        session: &pled_harness_types::SessionId,
        turn: &pled_harness_types::TurnId,
        route: String,
        requests: u32,
    ) -> Result<(), StoreError> {
        let session = session.clone();
        let turn = turn.clone();
        self.call(move |conn| {
            conn.prepare_cached(
                "UPDATE usage SET economy_route = ?3, economy_requests = ?4
                 WHERE session_id = ?1 AND turn_id = ?2 AND agent_id = 'main';",
            )?
            .execute(params![session.as_str(), turn.as_str(), route, requests])?;
            Ok(())
        })
        .await
    }

    /// See [`economy_samples`].
    pub async fn economy_samples(
        &self,
        cwd: &str,
        limit: u32,
    ) -> Result<EconomySamples, StoreError> {
        let cwd = cwd.to_string();
        self.call(move |conn| economy_samples(conn, &cwd, limit))
            .await
    }
}

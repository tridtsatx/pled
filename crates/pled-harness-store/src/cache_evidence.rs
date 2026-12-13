//! What real traffic taught about each route's prompt cache (`cache_evidence`, schema v18).
//!
//! One aggregated row per (provider, model): the counters of
//! [`pled_harness_types::cache_evidence::CacheEvidence`], never a log of requests. The daemon
//! keeps the live copy in memory (`ProviderRegistry::cache_board`) and writes a route's row
//! back every few changes; writes are ordered by the row's `observations`, so a stale write
//! that lands late loses. The table is capped at [`MAX_ROWS`]: each write drops the least
//! recently updated rows beyond it, so routes nobody uses any more age out.

use pled_harness_types::cache_evidence::CacheEvidence;
use rusqlite::{Connection, params};

use crate::txn::Txn;
use crate::{Store, StoreError};

#[cfg(test)]
#[path = "cache_evidence_tests.rs"]
mod cache_evidence_tests;

/// Rows kept in `cache_evidence`; far more routes than one user runs.
pub const MAX_ROWS: i64 = 512;

/// One route's persisted evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteEvidence {
    pub provider: String,
    pub model: String,
    pub evidence: CacheEvidence,
}

/// Stores `evidence` as the row of (`provider`, `model`), unless the stored row has seen more
/// observations (a write that arrived late).
pub fn save(
    conn: &mut Connection,
    provider: &str,
    model: &str,
    evidence: &CacheEvidence,
    now_ms: u64,
) -> Result<(), StoreError> {
    let tx = Txn::open(conn)?;
    tx.execute(
        "INSERT INTO cache_evidence (provider, model, p_hit, p_samples, ttl_lo, ttl_hi,
                cuts, cuts_exact, cuts_none, cut_lost_max, observations, updated_at, cut_share)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(provider, model) DO UPDATE SET
            p_hit = excluded.p_hit,
            p_samples = excluded.p_samples,
            cut_share = excluded.cut_share,
            ttl_lo = excluded.ttl_lo,
            ttl_hi = excluded.ttl_hi,
            cuts = excluded.cuts,
            cuts_exact = excluded.cuts_exact,
            cuts_none = excluded.cuts_none,
            cut_lost_max = excluded.cut_lost_max,
            observations = excluded.observations,
            updated_at = excluded.updated_at
         WHERE excluded.observations >= cache_evidence.observations;",
        params![
            provider,
            model,
            f64::from(evidence.p_hit),
            i64::from(evidence.p_samples),
            evidence.ttl_lo_secs.map(i64::from),
            evidence.ttl_hi_secs.map(i64::from),
            i64::from(evidence.cuts),
            i64::from(evidence.cuts_exact),
            i64::from(evidence.cuts_none),
            i64::from(evidence.cut_lost_max),
            i64::from(evidence.observations),
            i64::try_from(now_ms).unwrap_or(i64::MAX),
            f64::from(evidence.cut_share),
        ],
    )?;
    tx.execute(
        "DELETE FROM cache_evidence WHERE rowid NOT IN (
            SELECT rowid FROM cache_evidence ORDER BY updated_at DESC, rowid DESC LIMIT ?1
         );",
        params![MAX_ROWS],
    )?;
    tx.commit()?;
    Ok(())
}

fn count(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u32> {
    Ok(u32::try_from(row.get::<_, i64>(idx)?).unwrap_or(0))
}

fn secs(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<Option<u32>> {
    Ok(row
        .get::<_, Option<i64>>(idx)?
        .and_then(|v| u32::try_from(v).ok()))
}

/// Every persisted row (at most [`MAX_ROWS`]).
pub fn load_all(conn: &Connection) -> Result<Vec<RouteEvidence>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT provider, model, p_hit, p_samples, ttl_lo, ttl_hi, cuts, cuts_exact,
                cuts_none, cut_lost_max, observations, cut_share
         FROM cache_evidence ORDER BY updated_at DESC;",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RouteEvidence {
            provider: row.get(0)?,
            model: row.get(1)?,
            evidence: CacheEvidence {
                p_hit: row.get::<_, f64>(2)? as f32,
                p_samples: count(row, 3)?,
                ttl_lo_secs: secs(row, 4)?,
                ttl_hi_secs: secs(row, 5)?,
                cuts: count(row, 6)?,
                cuts_exact: count(row, 7)?,
                cuts_none: count(row, 8)?,
                cut_lost_max: count(row, 9)?,
                observations: count(row, 10)?,
                cut_share: row.get::<_, f64>(11)? as f32,
            },
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

impl Store {
    /// See [`save`].
    pub async fn save_cache_evidence(
        &self,
        provider: &str,
        model: &str,
        evidence: CacheEvidence,
    ) -> Result<(), StoreError> {
        let provider = provider.to_string();
        let model = model.to_string();
        let now = pled_harness_types::now_ms();
        self.call(move |conn| save(conn, &provider, &model, &evidence, now))
            .await
    }

    /// See [`load_all`].
    pub async fn cache_evidences(&self) -> Result<Vec<RouteEvidence>, StoreError> {
        self.call(|conn| load_all(conn)).await
    }
}

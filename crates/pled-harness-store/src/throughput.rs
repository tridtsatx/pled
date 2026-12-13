//! Measured model output speed (`model_throughput`, schema v14).
//!
//! One row per (provider, model) holding a running mean of the tokens/second
//! the daemon measured on its requests ([`pled_harness_types::throughput::blend_mean`]:
//! a mean of up to `MEAN_SAMPLE_CAP` samples, an EWMA after that). The table is
//! capped at [`MAX_ROWS`]: each write drops the least recently updated rows
//! beyond it, so models nobody uses any more age out.

use pled_harness_types::throughput::blend_mean;
use rusqlite::{Connection, OptionalExtension, params};

use crate::txn::Txn;
use crate::{Store, StoreError};

#[cfg(test)]
#[path = "throughput_tests.rs"]
mod throughput_tests;

/// Rows kept in `model_throughput`; far more models than one user runs.
pub const MAX_ROWS: i64 = 512;

/// One model's persisted speed.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelThroughput {
    pub provider: String,
    pub model: String,
    pub tps: f64,
    pub samples: u32,
}

/// Folds one `tps` sample into the row of (`provider`, `model`) and returns the
/// row as stored; `None` when the sample was rejected and no row exists.
pub fn record(
    conn: &mut Connection,
    provider: &str,
    model: &str,
    tps: f64,
    now_ms: u64,
) -> Result<Option<ModelThroughput>, StoreError> {
    let tx = Txn::open(conn)?;
    let prev: Option<(f64, i64)> = tx
        .query_row(
            "SELECT tps, samples FROM model_throughput WHERE provider = ?1 AND model = ?2;",
            params![provider, model],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let prev = prev.map(|(mean, count)| (mean, u32::try_from(count).unwrap_or(0)));
    let Some((mean, samples)) = blend_mean(prev, tps) else {
        return Ok(None);
    };
    tx.execute(
        "INSERT INTO model_throughput (provider, model, tps, samples, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(provider, model) DO UPDATE SET
            tps = excluded.tps,
            samples = excluded.samples,
            updated_at = excluded.updated_at;",
        params![
            provider,
            model,
            mean,
            i64::from(samples),
            i64::try_from(now_ms).unwrap_or(i64::MAX)
        ],
    )?;
    tx.execute(
        "DELETE FROM model_throughput WHERE rowid NOT IN (
            SELECT rowid FROM model_throughput ORDER BY updated_at DESC, rowid DESC LIMIT ?1
         );",
        params![MAX_ROWS],
    )?;
    tx.commit()?;
    Ok(Some(ModelThroughput {
        provider: provider.to_string(),
        model: model.to_string(),
        tps: mean,
        samples,
    }))
}

/// Every persisted row (at most [`MAX_ROWS`]).
pub fn load_all(conn: &Connection) -> Result<Vec<ModelThroughput>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT provider, model, tps, samples FROM model_throughput ORDER BY updated_at DESC;",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ModelThroughput {
            provider: row.get(0)?,
            model: row.get(1)?,
            tps: row.get(2)?,
            samples: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

impl Store {
    /// See [`record`].
    pub async fn record_model_throughput(
        &self,
        provider: &str,
        model: &str,
        tps: f64,
    ) -> Result<Option<ModelThroughput>, StoreError> {
        let provider = provider.to_string();
        let model = model.to_string();
        let now = pled_harness_types::now_ms();
        self.call(move |conn| record(conn, &provider, &model, tps, now))
            .await
    }

    /// See [`load_all`].
    pub async fn model_throughputs(&self) -> Result<Vec<ModelThroughput>, StoreError> {
        self.call(|conn| load_all(conn)).await
    }
}

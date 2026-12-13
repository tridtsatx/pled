//! Normalize a complete external JSON snapshot into the priors' `[quality]` section.
//! Each score names the exact deployment and the evaluated token interval, for example:
//! `[{"route":"anthropic/claude-opus-5-5","channel":"api_key","evidence":{"source":"RULER fixture v1","measured_at":"2026-12-10","min_tokens":32000,"max_tokens":64000,"accuracy":0.875}}]`.
//! Missing routes stay unknown. A score without a known channel is not transferable.

use pled_harness_provider::cache_priors::{
    CachePriors, Channel, ExternalQuality, PriorsError, quality_toml,
};
use serde::Deserialize;

#[cfg(test)]
#[path = "import_tests.rs"]
mod import_tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    route: String,
    channel: Channel,
    evidence: ExternalQuality,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("invalid quality snapshot: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Priors(#[from] PriorsError),
}

/// Replaces only external observations. Input ordering and earlier imports have no effect.
pub fn import(snapshot: &str) -> Result<String, ImportError> {
    let rows: Vec<Row> = serde_json::from_str(snapshot)?;
    let mut matrix = CachePriors::builtin().quality_matrix().clone();
    for entry in matrix.values_mut() {
        entry.external.clear();
    }
    for row in rows {
        let entry = matrix
            .get_mut(&row.route)
            .filter(|entry| !entry.pending_id && entry.channel == row.channel)
            .ok_or(PriorsError::Invalid(row.route))?;
        entry.external.push(row.evidence);
    }
    for entry in matrix.values_mut() {
        entry
            .external
            .sort_unstable_by(|a, b| a.key().cmp(&b.key()));
    }
    Ok(quality_toml(&matrix)?)
}

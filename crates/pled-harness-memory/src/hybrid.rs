//! Per-scope candidate gathering and scoring for recall, lexical or hybrid.
//!
//! Hybrid recall fuses two rankings with reciprocal rank fusion: the BM25 order of the FTS
//! candidates and the cosine order of the vectors above [`SEMANTIC_MIN_COSINE`]. The fused
//! score is then multiplied by the entry boost (recency, pin, recall count), as in the
//! lexical-only path.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::error::MemoryError;
use crate::ops;
use crate::rank::boost;
use crate::rrf;
use crate::types::{Entry, Hit, Kind, Scope};
use crate::vectors;

/// FTS candidates fetched per scope before ranking.
const FTS_CANDIDATES: usize = 100;
/// Vector candidates per scope entering the fusion.
const VECTOR_CANDIDATES: usize = 50;
/// A vector below this cosine is noise, not a match, and stays out of the fusion.
pub(crate) const SEMANTIC_MIN_COSINE: f64 = 0.25;

/// Query vector plus the id of the embedder that produced it.
pub(crate) struct QueryVec<'a> {
    pub vector: &'a [f32],
    pub embedder_id: &'a str,
}

fn get_many(
    conn: &Connection,
    scope: Scope,
    ids: &[&str],
    kind: Option<Kind>,
) -> Result<Vec<Entry>, MemoryError> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(e) = ops::get_live(conn, scope, id)?
            && kind.is_none_or(|k| k == e.kind)
        {
            out.push(e);
        }
    }
    Ok(out)
}

/// Rank one scope for a query. Lexical only when `qv` is `None`; otherwise hybrid.
pub(crate) fn rank_scope(
    conn: &Connection,
    scope: Scope,
    fts: &str,
    kind: Option<Kind>,
    qv: Option<QueryVec<'_>>,
    now_ms: i64,
) -> Result<Vec<Hit>, MemoryError> {
    let lexical = ops::search(conn, scope, fts, kind, FTS_CANDIDATES)?;
    let Some(qv) = qv else {
        return Ok(lexical
            .into_iter()
            .map(|(e, rel)| {
                let score = rel * boost(&e, now_ms);
                Hit { entry: e, score }
            })
            .collect());
    };

    let mut semantic: Vec<(String, f64)> = vectors::scan(conn, qv.embedder_id, qv.vector)?
        .into_iter()
        .filter(|(_, c)| *c >= SEMANTIC_MIN_COSINE)
        .collect();
    semantic.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    semantic.truncate(VECTOR_CANDIDATES);

    let lex_ids: Vec<&str> = lexical.iter().map(|(e, _)| e.id.as_str()).collect();
    let sem_ids: Vec<&str> = semantic.iter().map(|(id, _)| id.as_str()).collect();
    let fused = rrf::fuse(&[&lex_ids, &sem_ids]);

    let mut entries: HashMap<&str, &Entry> =
        lexical.iter().map(|(e, _)| (e.id.as_str(), e)).collect();
    // Vector-only candidates are loaded (and filtered by kind) after the fusion.
    let vector_only: Vec<&str> = sem_ids
        .iter()
        .copied()
        .filter(|id| !entries.contains_key(id))
        .collect();
    let loaded = get_many(conn, scope, &vector_only, kind)?;
    entries.extend(loaded.iter().map(|e| (e.id.as_str(), e)));

    Ok(fused
        .into_iter()
        .filter_map(|(id, rrf_score)| {
            entries.get(id).map(|e| Hit {
                entry: (*e).clone(),
                score: rrf_score * boost(e, now_ms),
            })
        })
        .collect())
}

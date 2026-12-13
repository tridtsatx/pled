//! Keeping the vector index in step with the entries: lazy backfill during recall,
//! explicit full rebuild, and status. Embedding (which may hit the network) never runs
//! while a database lock is held.

use rusqlite::TransactionBehavior;

use crate::embed::{EMBED_BATCH, Embedder, MAX_VECTORS};
use crate::error::MemoryError;
use crate::store::{MemoryStore, Model};
use crate::types::Scope;
use crate::{ops, vectors};

/// Entries embedded per recall call when they lack a vector (one embedder batch).
pub const BACKFILL_PER_RECALL: usize = EMBED_BATCH;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IndexMode {
    Recall,
    Fill,
    Rebuild,
}

/// What [`MemoryStore::reindex`] or [`MemoryStore::fill_missing`] did to one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReindexReport {
    pub scope: Scope,
    /// Vectors deleted, including current ones on a full rebuild.
    pub purged: usize,
    /// New vectors actually stored by this call.
    pub embedded: usize,
    /// Live entries left without a vector.
    pub unindexed: usize,
}

/// Index state of one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopeStatus {
    pub scope: Scope,
    pub entries: usize,
    /// Vectors made by the embedder asked about.
    pub vectors: usize,
    /// Vectors of other embedders: dropped by the next rebuild or backfill.
    pub stale_vectors: usize,
}

impl MemoryStore {
    pub(crate) fn index_generation(&self, scope: Scope) -> Result<Option<i64>, MemoryError> {
        self.with_db(scope, false, |db| vectors::generation(&db.conn))
    }

    /// Select the space only once. A later batch must not switch back after a
    /// concurrent model change, even if the scope has no vectors at that point.
    pub(crate) fn index_scope(
        &self,
        scope: Scope,
        model: &Model<'_>,
        expected: i64,
        dim: usize,
        mode: IndexMode,
    ) -> Result<(usize, usize), MemoryError> {
        let Some((generation, purged)) = self.with_db(scope, false, |db| {
            let tx = db
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            model.check(self)?;
            let state =
                vectors::activate(&tx, expected, &model.id, dim, mode == IndexMode::Rebuild)?;
            tx.commit()?;
            Ok(state)
        })?
        else {
            return Ok((0, 0));
        };
        let (batches, limit) = match mode {
            IndexMode::Recall => (1, BACKFILL_PER_RECALL),
            IndexMode::Fill | IndexMode::Rebuild => {
                (MAX_VECTORS.div_ceil(EMBED_BATCH), EMBED_BATCH)
            }
        };
        let mut embedded = 0;
        for _ in 0..batches {
            let todo = self
                .with_db(scope, false, |db| {
                    let tx = db.conn.transaction()?;
                    vectors::check_generation(&tx, generation)?;
                    let slots = vectors::remaining(&tx)?.min(limit);
                    vectors::missing(&tx, &model.id, dim, slots)
                })?
                .unwrap_or_default();
            if todo.is_empty() {
                break;
            }
            let (ids, texts): (Vec<_>, Vec<_>) = todo.into_iter().unzip();
            let vecs = model.embed(&texts)?;
            if vecs[0].len() != dim {
                return Err(MemoryError::Embedder(format!(
                    "embedder '{}' changed dimension ({dim} -> {})",
                    model.id,
                    vecs[0].len()
                )));
            }
            embedded += self
                .with_db(scope, false, |db| {
                    let tx = db
                        .conn
                        .transaction_with_behavior(TransactionBehavior::Immediate)?;
                    model.check(self)?;
                    vectors::check_generation(&tx, generation)?;
                    // Other writers may have filled some of these gaps or taken the last slot.
                    let slots = vectors::remaining(&tx)?;
                    let mut stored = 0;
                    for ((id, text), vector) in ids.iter().zip(&texts).zip(&vecs) {
                        if stored == slots {
                            break;
                        }
                        stored += vectors::insert(&tx, id, text, &model.id, vector)?;
                    }
                    tx.commit()?;
                    Ok(stored)
                })?
                .unwrap_or(0);
        }
        Ok((purged, embedded))
    }

    /// Drop and recompute all vectors, including those already made by `emb`.
    /// Both scopes, newest live notes first, up to [`MAX_VECTORS`] per scope.
    /// Blocking; stops on the first failure. [`Self::fill_missing`] can resume the work.
    pub fn reindex(&self, emb: &dyn Embedder) -> Result<Vec<ReindexReport>, MemoryError> {
        self.index_both(emb, IndexMode::Rebuild)
    }

    /// Fill gaps in both scopes without replacing current vectors. A change of model
    /// id or dimension invalidates the old space. Blocking, like [`Self::reindex`].
    pub fn fill_missing(&self, emb: &dyn Embedder) -> Result<Vec<ReindexReport>, MemoryError> {
        self.index_both(emb, IndexMode::Fill)
    }

    fn index_both(
        &self,
        emb: &dyn Embedder,
        mode: IndexMode,
    ) -> Result<Vec<ReindexReport>, MemoryError> {
        let model = Model::new(emb);
        // Snapshot both before the probe: it too may return after a newer rebuild.
        let generations = Scope::ALL.map(|s| self.index_generation(s));
        let dim = model.embed(&["pled memory".to_string()])?[0].len();
        let mut reports = Vec::new();
        for (scope, generation) in Scope::ALL.into_iter().zip(generations) {
            let (purged, embedded) = match generation? {
                Some(generation) => self.index_scope(scope, &model, generation, dim, mode)?,
                None => (0, 0),
            };
            let unindexed = self
                .scope_status(scope, Some(&model.id))?
                .map_or(0, |s| s.entries - s.vectors);
            reports.push(ReindexReport {
                scope,
                purged,
                embedded,
                unindexed,
            });
        }
        Ok(reports)
    }

    fn scope_status(
        &self,
        scope: Scope,
        id: Option<&str>,
    ) -> Result<Option<ScopeStatus>, MemoryError> {
        self.with_db(scope, false, |db| {
            let tx = db.conn.transaction()?;
            let (vectors, stale_vectors) = vectors::counts(&tx, id)?;
            Ok(ScopeStatus {
                scope,
                entries: ops::count_live(&tx)?,
                vectors,
                stale_vectors,
            })
        })
    }

    /// Entry and vector counts per existing scope. `None` counts every vector as stale.
    pub fn index_status(&self, embedder_id: Option<&str>) -> Result<Vec<ScopeStatus>, MemoryError> {
        let mut out = Vec::new();
        for scope in Scope::ALL {
            out.extend(self.scope_status(scope, embedder_id)?);
        }
        Ok(out)
    }
}

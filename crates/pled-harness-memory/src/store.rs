//! `MemoryStore`: global + project memory behind two mutex-guarded SQLite connections.
//!
//! Concurrency: one `Mutex<Option<ScopeDb>>` per scope, opened lazily on first use
//! (never on a timer, no background threads). WAL + `busy_timeout` make writers from
//! other processes (parallel sessions) safe; the mutex serialises the agents of this
//! process. Typical operations take well under 5 ms. Calls are synchronous: async callers
//! should run them on a blocking thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::TransactionBehavior;

use crate::db::{ScopeDb, legacy_path};
use crate::embed::{Embedder, MAX_EMBED_CHARS, embed_checked};
use crate::error::MemoryError;
use crate::hybrid::{self, QueryVec};
use crate::id::new_id;
use crate::index::IndexMode;
use crate::inject::{PINNED_CAP, RECENT_CAP, ScopeSnapshot, Snapshot};
use crate::text::{fts_query, truncate_chars};
use crate::types::{
    Entry, Hit, Kind, MAX_RECALL_LIMIT, NewEntry, RecallRequest, Scope, WriteOutcome,
};
use crate::{ops, rank, vectors};

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Paths of the two databases for a working directory.
pub fn project_db_path(cwd: &Path) -> PathBuf {
    cwd.join(".pled").join("memory.db")
}

pub fn global_db_path(config_dir: &Path) -> PathBuf {
    config_dir.join("memory.db")
}

pub struct MemoryStore {
    pub(crate) paths: [PathBuf; 2],
    pub(crate) dbs: [Mutex<Option<ScopeDb>>; 2],
    embedder: Mutex<Option<Arc<dyn Embedder>>>,
    clock: Clock,
}

/// Capture the model before leaving the lock. Explicit `_with` calls are independent
/// of the default, which may be replaced while its request is in flight.
pub(crate) struct Model<'a> {
    emb: &'a dyn Embedder,
    pub(crate) id: String,
    default: Option<&'a Arc<dyn Embedder>>,
}

impl<'a> Model<'a> {
    pub(crate) fn new(emb: &'a dyn Embedder) -> Self {
        Self {
            emb,
            id: emb.id().to_owned(),
            default: None,
        }
    }

    fn from_default(emb: &'a Arc<dyn Embedder>) -> Self {
        Self {
            default: Some(emb),
            ..Self::new(emb.as_ref())
        }
    }

    pub(crate) fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        embed_checked(self.emb, texts)
    }

    pub(crate) fn check(&self, store: &MemoryStore) -> Result<(), MemoryError> {
        if self.emb.id() != self.id
            || self.default.is_some_and(|expected| {
                lock(&store.embedder)
                    .as_ref()
                    .is_none_or(|current| !Arc::ptr_eq(current, expected))
            })
        {
            return Err(MemoryError::Embedder(
                "model changed during embedding".into(),
            ));
        }
        Ok(())
    }
}

impl MemoryStore {
    pub fn new(global_db: PathBuf, project_db: PathBuf) -> Self {
        Self {
            paths: [global_db, project_db],
            dbs: [Mutex::new(None), Mutex::new(None)],
            embedder: Mutex::new(None),
            clock: Box::new(system_now_ms),
        }
    }

    /// Store for `<config_dir>/memory.db` and `<cwd>/.pled/memory.db`.
    pub fn for_dirs(config_dir: &Path, cwd: &Path) -> Self {
        Self::new(global_db_path(config_dir), project_db_path(cwd))
    }

    /// Replace the clock (tests).
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    /// Default embedder of [`Self::write`] and [`Self::recall`] (callers with their own
    /// configuration use the `_with` variants instead). `None` = lexical recall only.
    pub fn set_embedder(&self, embedder: Option<Arc<dyn Embedder>>) {
        *lock(&self.embedder) = embedder;
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        lock(&self.embedder).clone()
    }

    pub(crate) fn now(&self) -> i64 {
        (self.clock)()
    }

    pub(crate) fn idx(scope: Scope) -> usize {
        match scope {
            Scope::Global => 0,
            Scope::Project => 1,
        }
    }

    /// Run `f` on the scope database, opening it if needed. With `create == false`
    /// nothing is created: `Ok(None)` when neither the database nor a legacy
    /// `memory.md` exists yet.
    pub(crate) fn with_db<T>(
        &self,
        scope: Scope,
        create: bool,
        f: impl FnOnce(&mut ScopeDb) -> Result<T, MemoryError>,
    ) -> Result<Option<T>, MemoryError> {
        let i = Self::idx(scope);
        let mut guard = lock(&self.dbs[i]);
        if guard.is_none() {
            let path = &self.paths[i];
            if !create && !path.exists() && !legacy_path(path).exists() {
                return Ok(None);
            }
            *guard = Some(ScopeDb::open(path, self.now())?);
        }
        match guard.as_mut() {
            Some(db) => f(db).map(Some),
            None => Ok(None),
        }
    }

    /// Store a memory, or update the near-duplicate already there.
    pub fn write(&self, scope: Scope, entry: NewEntry) -> Result<WriteOutcome, MemoryError> {
        self.write_inner(
            scope,
            entry,
            self.embedder().as_ref().map(Model::from_default),
        )
    }

    /// [`Self::write`] embedding with `embedder` (best effort) instead of the store's own.
    pub fn write_with(
        &self,
        scope: Scope,
        entry: NewEntry,
        embedder: Option<&Arc<dyn Embedder>>,
    ) -> Result<WriteOutcome, MemoryError> {
        self.write_inner(scope, entry, embedder.map(|e| Model::new(e.as_ref())))
    }

    fn write_inner(
        &self,
        scope: Scope,
        entry: NewEntry,
        model: Option<Model<'_>>,
    ) -> Result<WriteOutcome, MemoryError> {
        let n = entry.normalize()?;
        let now = self.now();
        let out = self.with_db(scope, true, |db| {
            let tx = db
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (id, created) = match ops::find_duplicate(&tx, scope, &n)? {
                Some(id) => {
                    ops::update(&tx, &id, &n, now)?;
                    (id, false)
                }
                None => {
                    let id = new_id(now);
                    ops::insert(&tx, &id, &n, now)?;
                    (id, true)
                }
            };
            let superseded = match &n.supersedes {
                Some(old) => ops::supersede(&tx, old, &id, now)?,
                None => false,
            };
            let generation = model
                .as_ref()
                .map(|_| vectors::generation(&tx))
                .transpose()?;
            tx.commit()?;
            Ok((
                WriteOutcome {
                    id,
                    scope,
                    created,
                    superseded,
                },
                generation,
            ))
        })?;
        let (out, generation) =
            out.ok_or_else(|| MemoryError::invalid("memory database unavailable"))?;
        if let (Some(model), Some(generation)) = (model, generation)
            && let Err(e) = self.embed_entry(&out, &n, &model, generation)
        {
            log::warn!("embedding failed: {e}");
        }
        Ok(out)
    }

    fn embed_entry(
        &self,
        out: &WriteOutcome,
        n: &NewEntry,
        model: &Model<'_>,
        generation: i64,
    ) -> Result<(), MemoryError> {
        let input = [vectors::embed_text(&n.title, &n.text)];
        let vecs = model.embed(&input)?;
        let vector = &vecs[0];
        self.with_db(out.scope, false, |db| {
            let tx = db
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            model.check(self)?;
            vectors::activate(&tx, generation, &model.id, vector.len(), false)?;
            // A stale note must not even switch the index to the responding model.
            if vectors::insert(&tx, &out.id, &input[0], &model.id, vector)? != 0 {
                vectors::evict(&tx)?;
                tx.commit()?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Ranked recall across the requested scopes. Bumps `last_recalled_ms` and
    /// `recall_count` of the returned entries. A blank query lists pinned + recent.
    pub fn recall(&self, req: &RecallRequest) -> Result<Vec<Hit>, MemoryError> {
        self.recall_inner(req, self.embedder().as_ref().map(Model::from_default))
    }

    /// [`Self::recall`] with `embedder` instead of the store's own. With one, the query is
    /// embedded, a bounded batch of entries still lacking a vector is embedded too
    /// ([`crate::index::BACKFILL_PER_RECALL`]), and the BM25 and vector rankings are fused (RRF). Any
    /// embedder failure falls back to lexical recall.
    pub fn recall_with(
        &self,
        req: &RecallRequest,
        embedder: Option<&Arc<dyn Embedder>>,
    ) -> Result<Vec<Hit>, MemoryError> {
        self.recall_inner(req, embedder.map(|e| Model::new(e.as_ref())))
    }

    fn recall_inner(
        &self,
        req: &RecallRequest,
        model: Option<Model<'_>>,
    ) -> Result<Vec<Hit>, MemoryError> {
        let limit = req.limit.clamp(1, MAX_RECALL_LIMIT);
        let now = self.now();
        let fts = fts_query(&req.query);
        let mut scopes = Vec::new();
        for &scope in &req.scopes {
            if !scopes.iter().any(|&(s, _)| s == scope) {
                let generation = if fts.is_some() && model.is_some() {
                    self.index_generation(scope)?
                } else {
                    None
                };
                scopes.push((scope, generation));
            }
        }
        let qvec: Option<Vec<f32>> = match (&fts, &model) {
            (Some(_), Some(model)) => {
                let query = [truncate_chars(&req.query, MAX_EMBED_CHARS)];
                match model.embed(&query) {
                    Ok(mut v) if model.check(self).is_ok() => Some(v.remove(0)),
                    Ok(_) => None,
                    Err(e) => {
                        log::warn!("query embedding failed, falling back to FTS: {e}");
                        None
                    }
                }
            }
            _ => None,
        };
        let mut hits: Vec<Hit> = Vec::new();
        for (scope, generation) in scopes {
            if let (Some(v), Some(model), Some(generation)) = (&qvec, &model, generation)
                && let Err(e) =
                    self.index_scope(scope, model, generation, v.len(), IndexMode::Recall)
            {
                log::warn!("memory backfill ({}) failed: {e}", scope.as_str());
            }
            let part = self.with_db(scope, false, |db| match &fts {
                Some(q) => {
                    let qv = match (&qvec, &model) {
                        (Some(v), Some(model)) if model.check(self).is_ok() => Some(QueryVec {
                            vector: v,
                            embedder_id: &model.id,
                        }),
                        _ => None,
                    };
                    hybrid::rank_scope(&db.conn, scope, q, req.kind, qv, now)
                }
                None => Ok(ops::recent(&db.conn, scope, req.kind, limit)?
                    .into_iter()
                    .map(|entry| Hit { entry, score: 0.0 })
                    .collect()),
            })?;
            hits.extend(part.unwrap_or_default());
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.entry.pinned.cmp(&a.entry.pinned))
                .then_with(|| b.entry.updated_ms.cmp(&a.entry.updated_ms))
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        hits.truncate(limit);
        for scope in Scope::ALL {
            let ids: Vec<String> = hits
                .iter()
                .filter(|h| h.entry.scope == scope)
                .map(|h| h.entry.id.clone())
                .collect();
            if !ids.is_empty() {
                self.with_db(scope, false, |db| ops::touch(&db.conn, &ids, now))?;
            }
        }
        Ok(hits)
    }

    /// Soft-delete a live entry (hard-deleted after 90 days at a later store open).
    /// Looks in both scopes; returns the forgotten entry.
    pub fn forget(&self, id: &str) -> Result<Entry, MemoryError> {
        let now = self.now();
        for scope in Scope::ALL {
            let found = self.with_db(scope, false, |db| {
                match ops::get_live(&db.conn, scope, id)? {
                    Some(e) if ops::soft_delete(&db.conn, id, now)? => Ok(Some(e)),
                    _ => Ok(None),
                }
            })?;
            if let Some(Some(e)) = found {
                return Ok(e);
            }
        }
        Err(MemoryError::NotFound(id.to_string()))
    }

    /// Entries for listing: pinned first, then most recently updated; merged across
    /// scopes and capped at `limit`.
    pub fn list(
        &self,
        scopes: &[Scope],
        kind: Option<Kind>,
        limit: usize,
    ) -> Result<Vec<Entry>, MemoryError> {
        let limit = limit.clamp(1, 200);
        let mut out: Vec<Entry> = Vec::new();
        for scope in Scope::ALL.into_iter().filter(|s| scopes.contains(s)) {
            let part =
                self.with_db(scope, false, |db| ops::recent(&db.conn, scope, kind, limit))?;
            out.extend(part.unwrap_or_default());
        }
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_ms.cmp(&a.updated_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        out.truncate(limit);
        Ok(out)
    }

    /// Prompt snapshot (see [`crate::inject`]). Scopes without a database (or whose
    /// database cannot be opened) are empty; failures are logged, never raised.
    pub fn snapshot(&self) -> Snapshot {
        let mut snap = Snapshot::default();
        for scope in Scope::ALL {
            let res = self.with_db(scope, false, |db| {
                let (pinned, recent) = ops::snapshot(&db.conn, scope, PINNED_CAP, RECENT_CAP)?;
                Ok(ScopeSnapshot { pinned, recent })
            });
            let part = match res {
                Ok(p) => p.unwrap_or_default(),
                Err(e) => {
                    log::warn!("memory snapshot ({}) failed: {e}", scope.as_str());
                    ScopeSnapshot::default()
                }
            };
            match scope {
                Scope::Global => snap.global = part,
                Scope::Project => snap.project = part,
            }
        }
        snap
    }

    /// Ranking boost of an entry at the store's current time (for diagnostics).
    pub fn boost_of(&self, e: &Entry) -> f64 {
        rank::boost(e, self.now())
    }
}

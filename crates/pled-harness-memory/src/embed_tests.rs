use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::embed::{MAX_VECTORS, cosine};
use crate::text::token_list;
use crate::*;

/// Axis 0: vehicles, axis 1: desserts, axis 2: everything else. `id` is configurable so a
/// "model change" can be simulated; `calls` counts `embed` invocations.
struct FakeEmbedder {
    id: String,
    dim: usize,
    calls: AtomicUsize,
    fail: Mutex<bool>,
}

impl FakeEmbedder {
    fn new(id: &str) -> Arc<Self> {
        Arc::new(Self {
            id: id.to_string(),
            dim: 3,
            calls: AtomicUsize::new(0),
            fail: Mutex::new(false),
        })
    }
}

impl Embedder for FakeEmbedder {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if *self.fail.lock().unwrap() {
            return Err(MemoryError::Embedder("offline".into()));
        }
        Ok(texts
            .iter()
            .map(|t| {
                let mut v = vec![0.0f32; self.dim];
                for tok in token_list(t) {
                    match tok.as_str() {
                        "car" | "automobile" | "vehicle" => v[0] += 1.0,
                        "cake" | "pie" | "dessert" => v[1] += 1.0,
                        _ => v[2] += 0.01,
                    }
                }
                v
            })
            .collect())
    }
    fn id(&self) -> &str {
        &self.id
    }
}

fn store(dir: &tempfile::TempDir) -> MemoryStore {
    MemoryStore::for_dirs(&dir.path().join("cfg"), &dir.path().join("proj"))
}

fn dyn_emb(e: &Arc<FakeEmbedder>) -> Arc<dyn Embedder> {
    e.clone()
}

fn note(s: &MemoryStore, title: &str, text: &str) {
    s.write(Scope::Global, NewEntry::new(Kind::Fact, title, text))
        .unwrap();
}

#[test]
fn float_cosine() {
    assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-9);
    assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-9);
    assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
    assert_eq!(cosine(&[0.0, 0.0], &[1.0, 2.0]), 0.0);
}

#[test]
fn semantic_layer_finds_synonyms_only_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    s.set_embedder(Some(FakeEmbedder::new("fake-3")));
    note(&s, "Vehicle note", "my car is red");
    note(&s, "Dessert", "cake and pie recipe");

    // "automobile" shares no token with any entry: only the vector ranking can find it.
    let hits = s.recall(&RecallRequest::new("automobile")).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry.title, "Vehicle note");

    // Lexical and semantic candidates fuse; the unrelated dessert stays out.
    note(&s, "Red things", "a red balloon and a red car park");
    let hits = s.recall(&RecallRequest::new("red car")).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| h.entry.title != "Dessert"));

    // Disabled: no semantic recall.
    s.set_embedder(None);
    assert!(
        s.recall(&RecallRequest::new("automobile"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rrf_puts_the_entry_both_rankings_agree_on_first() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let emb = dyn_emb(&FakeEmbedder::new("fake-3"));
    // Lexically "car" matches both; only the first is also a vehicle vector hit at the top.
    note(&s, "Car", "car car car vehicle");
    note(
        &s,
        "Car park",
        "the park near the old railway station has no car spaces",
    );
    let hits = s
        .recall_with(&RecallRequest::new("car"), Some(&emb))
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].entry.title, "Car");
    assert!(hits[0].score > hits[1].score);
}

#[test]
fn model_change_invalidates_old_vectors() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let a = FakeEmbedder::new("model-a");
    note(&s, "Vehicle note", "my car is red");
    let status = |id: &str| s.index_status(Some(id)).unwrap();

    let rep = s.reindex(a.as_ref()).unwrap();
    assert_eq!(rep[0].embedded, 1);
    assert_eq!(status("model-a")[0].vectors, 1);

    // A different model id: the old vector is stale, never compared with new ones, and the
    // rebuild replaces it.
    assert_eq!(status("model-b")[0].vectors, 0);
    assert_eq!(status("model-b")[0].stale_vectors, 1);
    let b = FakeEmbedder::new("model-b");
    let hits = s
        .recall_with(&RecallRequest::new("automobile"), Some(&dyn_emb(&b)))
        .unwrap();
    assert_eq!(
        hits.len(),
        1,
        "recall backfills the entry under the new model"
    );
    let st = &status("model-b")[0];
    assert_eq!((st.vectors, st.stale_vectors), (1, 0));
    assert_eq!(
        status("model-a")[0].vectors,
        0,
        "model-a vectors were dropped"
    );
}

#[test]
fn dimension_change_under_one_id_is_a_rebuild_too() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    note(&s, "Vehicle note", "my car is red");
    let small = FakeEmbedder::new("same");
    s.reindex(small.as_ref()).unwrap();
    let wide = Arc::new(FakeEmbedder {
        id: "same".into(),
        dim: 5,
        calls: AtomicUsize::new(0),
        fail: Mutex::new(false),
    });
    let rep = s.reindex(wide.as_ref()).unwrap();
    assert_eq!((rep[0].purged, rep[0].embedded), (1, 1));
}

#[test]
fn editing_an_entry_drops_its_stale_vector() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let e = FakeEmbedder::new("m");
    note(&s, "Build", "run cargo build now");
    s.reindex(e.as_ref()).unwrap();
    // Same title: updated in place; written without an embedder, so the vector must go.
    note(&s, "Build", "run cargo build --release now");
    assert_eq!(s.index_status(Some("m")).unwrap()[0].vectors, 0);
    assert_eq!(s.reindex(e.as_ref()).unwrap()[0].embedded, 1);
}

#[test]
fn embedder_failure_falls_back_to_lexical_recall() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    note(&s, "Build command", "run cargo build");
    let e = FakeEmbedder::new("m");
    *e.fail.lock().unwrap() = true;
    let hits = s
        .recall_with(&RecallRequest::new("cargo"), Some(&dyn_emb(&e)))
        .unwrap();
    assert_eq!(hits.len(), 1);
    // A write still succeeds without its vector.
    s.write_with(
        Scope::Global,
        NewEntry::new(Kind::Fact, "Other", "something else"),
        Some(&dyn_emb(&e)),
    )
    .unwrap();
}

#[test]
fn backfill_is_bounded_per_recall() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    for i in 0..40 {
        note(
            &s,
            &format!("Note {i}"),
            &format!("car alpha{i} beta{i} gamma{i} delta{i}"),
        );
    }
    let emb = dyn_emb(&FakeEmbedder::new("m"));
    s.recall_with(&RecallRequest::new("car"), Some(&emb))
        .unwrap();
    let st = &s.index_status(Some("m")).unwrap()[0];
    assert_eq!(st.entries, 40);
    assert_eq!(st.vectors, crate::index::BACKFILL_PER_RECALL);
    s.recall_with(&RecallRequest::new("car"), Some(&emb))
        .unwrap();
    assert_eq!(s.index_status(Some("m")).unwrap()[0].vectors, 40);
}

#[test]
fn vector_store_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let e = dyn_emb(&FakeEmbedder::new("m"));
    // Seed in one transaction; avoid running duplicate detection 5000 times.
    s.with_db(Scope::Global, true, |db| {
        let tx = db.conn.transaction()?;
        for i in 0..MAX_VECTORS + 2 {
            let entry = NewEntry::new(Kind::Fact, format!("title {i}"), format!("body {i}"));
            ops::insert(&tx, &i.to_string(), &entry, i as i64)?;
        }
        tx.commit()?;
        Ok(())
    })
    .unwrap();
    let r = s.reindex(e.as_ref()).unwrap()[0];
    assert_eq!((r.embedded, r.unindexed), (MAX_VECTORS, 2));
    let added = s
        .write_with(
            Scope::Global,
            NewEntry::new(Kind::Fact, "Travel", "car"),
            Some(&e),
        )
        .unwrap();
    assert_eq!(s.fill_missing(e.as_ref()).unwrap()[0].unindexed, 3);
    assert_eq!(s.index_status(Some("m")).unwrap()[0].vectors, MAX_VECTORS);
    s.forget(&added.id).unwrap();
    assert_eq!(
        s.index_status(None).unwrap()[0].stale_vectors,
        MAX_VECTORS - 1
    );
    note(&s, "New vehicle", "my car is red");
    let hits = s
        .recall_with(&RecallRequest::new("automobile"), Some(&e))
        .unwrap();
    assert_eq!(hits[0].entry.title, "New vehicle");
    let mut next = NewEntry::new(Kind::Fact, "Baking", "cake");
    next.supersedes = Some(hits[0].entry.id.clone());
    assert!(s.write(Scope::Global, next).unwrap().superseded);
    let r = s.fill_missing(e.as_ref()).unwrap()[0];
    assert_eq!((r.embedded, r.unindexed), (1, 3));
    assert_eq!(
        s.recall_with(&RecallRequest::new("dessert"), Some(&e))
            .unwrap()[0]
            .entry
            .title,
        "Baking"
    );
    let r = s.reindex(e.as_ref()).unwrap()[0];
    assert_eq!(
        (r.purged, r.embedded, r.unindexed),
        (MAX_VECTORS, MAX_VECTORS, 3)
    );
}

#[test]
fn rebuild_replaces_even_current_vectors_and_preserves_fts_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let e = FakeEmbedder::new("m");
    {
        let s = store(&dir);
        for scope in Scope::ALL {
            s.write(scope, NewEntry::new(Kind::Fact, "Travel", "car"))
                .unwrap();
        }
        s.reindex(e.as_ref()).unwrap();
    }
    let s = store(&dir);
    for r in s.fill_missing(e.as_ref()).unwrap() {
        assert_eq!((r.purged, r.embedded, r.unindexed), (0, 0, 0));
    }
    let reports = s.reindex(e.as_ref()).unwrap();
    for (i, scope) in Scope::ALL.into_iter().enumerate() {
        assert_eq!(
            reports[i],
            ReindexReport {
                scope,
                purged: 1,
                embedded: 1,
                unindexed: 0
            }
        );
    }
    assert_eq!(s.recall(&RecallRequest::new("travel")).unwrap().len(), 2);
    assert_eq!(
        s.recall_with(&RecallRequest::new("automobile"), Some(&dyn_emb(&e)))
            .unwrap()
            .len(),
        2
    );
}

// Interleave another operation after computation but before the requested response returns.
struct Delayed<F>(Arc<FakeEmbedder>, usize, F);

impl<F: Fn() + Send + Sync> Embedder for Delayed<F> {
    fn id(&self) -> &str {
        self.0.id()
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MemoryError> {
        let vectors = self.0.embed(texts)?;
        if self.0.calls.load(Ordering::SeqCst) == self.1 {
            (self.2)();
        }
        Ok(vectors)
    }
}

#[test]
fn delayed_write_cannot_overwrite_an_edit_at_the_same_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let s = Arc::new(store(&dir).with_clock(|| 42));
    let writer = s.clone();
    let e: Arc<dyn Embedder> = Arc::new(Delayed(FakeEmbedder::new("m"), 1, move || {
        note(&writer, "Plan", "cake");
    }));
    s.write_with(
        Scope::Global,
        NewEntry::new(Kind::Fact, "Plan", "car"),
        Some(&e),
    )
    .unwrap();
    assert_eq!(s.index_status(Some("m")).unwrap()[0].vectors, 0);
    assert!(
        s.recall_with(&RecallRequest::new("automobile"), Some(&e))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        s.recall_with(&RecallRequest::new("dessert"), Some(&e))
            .unwrap()[0]
            .entry
            .text,
        "cake"
    );
}

#[test]
fn delayed_backfill_skips_hidden_and_edited_rows_but_stores_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    let writer = store(&dir);
    let add = |title| {
        s.write(Scope::Global, NewEntry::new(Kind::Fact, title, "car"))
            .unwrap()
            .id
    };
    let forgotten = add("Forget");
    let replaced = add("Replace");
    add("Edit");
    add("Keep");
    let e: Arc<dyn Embedder> = Arc::new(Delayed(FakeEmbedder::new("m"), 2, move || {
        writer.forget(&forgotten).unwrap();
        let mut next = NewEntry::new(Kind::Fact, "Another", "pie");
        next.supersedes = Some(replaced.clone());
        assert!(writer.write(Scope::Global, next).unwrap().superseded);
        note(&writer, "Edit", "cake");
    }));
    let hits = s
        .recall_with(&RecallRequest::new("automobile"), Some(&e))
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry.title, "Keep");
    let st = s.index_status(Some("m")).unwrap()[0];
    assert_eq!((st.entries, st.vectors, st.stale_vectors), (3, 1, 0));
    assert_eq!(s.fill_missing(e.as_ref()).unwrap()[0].embedded, 2);
    assert_eq!(s.recall(&RecallRequest::new("cake")).unwrap().len(), 1);
}

#[test]
fn model_switch_fences_delayed_writes_queries_and_batches_across_connections() {
    for (id, dim) in [("new", 3), ("old", 5)] {
        for delay in 0..=2 {
            let dir = tempfile::tempdir().unwrap();
            let s = store(&dir);
            let writer = store(&dir);
            let mut new = FakeEmbedder::new(id);
            Arc::get_mut(&mut new).unwrap().dim = dim;
            let e: Arc<dyn Embedder> =
                Arc::new(Delayed(FakeEmbedder::new("old"), delay.max(1), move || {
                    writer.reindex(new.as_ref()).unwrap();
                }));
            if delay == 0 {
                s.write_with(
                    Scope::Global,
                    NewEntry::new(Kind::Fact, "Plan", "car"),
                    Some(&e),
                )
                .unwrap();
            } else {
                note(&s, "Plan", "car");
                s.recall_with(&RecallRequest::new("automobile"), Some(&e))
                    .unwrap();
            }
            let st = s.index_status(Some(id)).unwrap()[0];
            assert_eq!((st.vectors, st.stale_vectors), (1, 0));
            s.with_db(Scope::Global, false, |db| {
                assert_eq!(vectors::scan(&db.conn, id, &vec![1.0; dim])?.len(), 1);
                Ok(())
            })
            .unwrap();
            assert_eq!(s.recall(&RecallRequest::new("plan")).unwrap().len(), 1);
        }
    }
}

#[test]
fn interrupted_rebuild_does_not_switch_back_or_lose_fts() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    note(&s, "Trip", "car");
    let writer = store(&dir);
    let old = Delayed(FakeEmbedder::new("old"), 2, move || {
        writer.reindex(FakeEmbedder::new("new").as_ref()).unwrap();
    });
    assert!(matches!(s.reindex(&old), Err(MemoryError::Embedder(_))));
    let st = s.index_status(Some("new")).unwrap()[0];
    assert_eq!((st.entries, st.vectors, st.stale_vectors), (1, 1, 0));
    assert_eq!(s.recall(&RecallRequest::new("trip")).unwrap().len(), 1);
}

#[test]
fn replacing_the_default_embedder_cancels_its_pending_write() {
    let dir = tempfile::tempdir().unwrap();
    let s = Arc::new(store(&dir));
    let writer = Arc::downgrade(&s);
    s.set_embedder(Some(Arc::new(Delayed(
        FakeEmbedder::new("old"),
        1,
        move || {
            writer
                .upgrade()
                .unwrap()
                .set_embedder(Some(FakeEmbedder::new("new")));
        },
    ))));
    note(&s, "Plan", "car");
    assert_eq!(s.index_status(None).unwrap()[0].stale_vectors, 0);
    assert_eq!(
        s.recall(&RecallRequest::new("automobile")).unwrap().len(),
        1
    );
}

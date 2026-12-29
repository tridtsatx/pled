use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use tempfile::TempDir;

use crate::*;

struct Fixture {
    dir: TempDir,
    now: Arc<AtomicI64>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
            now: Arc::new(AtomicI64::new(1_700_000_000_000)),
        }
    }

    fn store(&self) -> MemoryStore {
        let now = self.now.clone();
        MemoryStore::for_dirs(&self.dir.path().join("cfg"), &self.dir.path().join("proj"))
            .with_clock(move || now.load(Ordering::SeqCst))
    }

    fn advance(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }
}

#[test]
fn set_pinned_toggles_pin_and_allows_unpinning() {
    let fx = Fixture::new();
    let s = fx.store();
    let mut entry = NewEntry::new(Kind::Preference, "Reply language", "answer concisely");
    entry.pinned = true;
    let saved = s.write(Scope::Global, entry).unwrap();

    fx.advance(500);
    let unpinned = s.set_pinned(&saved.id, false).unwrap();
    assert_eq!(unpinned.id, saved.id);
    assert!(!unpinned.pinned);
    assert_eq!(unpinned.updated_ms, 1_700_000_000_500);

    let listed = s.list(&[Scope::Global], None, 10).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].pinned);

    fx.advance(500);
    let repinned = s.set_pinned(&saved.id, true).unwrap();
    assert!(repinned.pinned);
    assert_eq!(repinned.updated_ms, 1_700_000_001_000);

    assert!(matches!(
        s.set_pinned("missing-id", true),
        Err(MemoryError::NotFound(_))
    ));
    s.forget(&saved.id).unwrap();
    assert!(matches!(
        s.set_pinned(&saved.id, false),
        Err(MemoryError::NotFound(_))
    ));
}

#[test]
fn update_entry_replaces_all_fields_including_unpinning() {
    let fx = Fixture::new();
    let s = fx.store();
    let mut original = NewEntry::new(Kind::Fact, "Old title", "old body text");
    original.tags = vec!["alpha".into()];
    original.pinned = true;
    let saved = s.write(Scope::Project, original).unwrap();

    fx.advance(1_000);
    let mut replacement = NewEntry::new(Kind::Decision, "  New   title ", "updated body text");
    replacement.tags = vec!["Beta Tag".into(), "gamma".into()];
    replacement.pinned = false;
    let updated = s.update_entry(&saved.id, replacement).unwrap();
    assert_eq!(updated.id, saved.id);
    assert_eq!(updated.scope, Scope::Project);
    assert_eq!(updated.kind, Kind::Decision);
    assert_eq!(updated.title, "New title");
    assert_eq!(updated.text, "updated body text");
    assert_eq!(updated.tags, vec!["beta-tag", "gamma"]);
    assert!(!updated.pinned);
    assert_eq!(updated.updated_ms, 1_700_000_001_000);

    // Confirm FTS index reflects the updated text and no longer matches removed tokens.
    assert!(
        s.search_readonly(&RecallRequest::new("old"))
            .unwrap()
            .is_empty()
    );
    let hits = s.search_readonly(&RecallRequest::new("updated")).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry.id, saved.id);

    assert!(matches!(
        s.update_entry("missing-id", NewEntry::new(Kind::Fact, "t", "b")),
        Err(MemoryError::NotFound(_))
    ));
    assert!(matches!(
        s.update_entry(&saved.id, NewEntry::new(Kind::Fact, "t", "   ")),
        Err(MemoryError::Invalid(_))
    ));
}

#[test]
fn search_readonly_does_not_bump_recall_count_or_last_recalled() {
    let fx = Fixture::new();
    let s = fx.store();
    let out = s
        .write(
            Scope::Global,
            NewEntry::new(Kind::Lesson, "Cargo check", "run cargo check before test"),
        )
        .unwrap();

    // Repeated lexical searches via search_readonly leave counters untouched.
    for _ in 0..3 {
        let hits = s.search_readonly(&RecallRequest::new("cargo")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entry.id, out.id);
        assert_eq!(hits[0].entry.recall_count, 0);
        assert_eq!(hits[0].entry.last_recalled_ms, 0);
    }

    // Blank query listing via search_readonly also leaves counters untouched.
    let listed = s.search_readonly(&RecallRequest::new("")).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].entry.recall_count, 0);
    assert_eq!(listed[0].entry.last_recalled_ms, 0);

    // Regular recall() still bumps both fields.
    fx.advance(5_000);
    let recalled = s.recall(&RecallRequest::new("cargo")).unwrap();
    assert_eq!(recalled.len(), 1);
    assert_eq!(recalled[0].entry.recall_count, 0);

    let after = s.search_readonly(&RecallRequest::new("cargo")).unwrap();
    assert_eq!(after[0].entry.recall_count, 1);
    assert_eq!(after[0].entry.last_recalled_ms, 1_700_000_005_000);
}

use super::super::model::{TimelineEntry, TimelineEntryKind, TimelineKey};
use super::{TimelineOp, TimelinePatch, diff_timeline};

fn user(id: u64, version: u64) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::User(id),
        version,
        TimelineEntryKind::User {
            cell_id: id,
            turn_number: id as usize,
            text: format!("u{id}-v{version}"),
            ts_ms: id,
            images: Vec::new(),
            files: Vec::new(),
        },
    )
}

fn banner(loading: bool) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::HistoryBanner,
        u64::from(loading),
        TimelineEntryKind::HistoryBanner { loading },
    )
}

fn working(label: &str, version: u64) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::Working,
        version,
        TimelineEntryKind::Working {
            label: label.to_owned(),
            started_at: None,
            awaiting_approval: false,
            tokens: 0,
            effort: None,
        },
    )
}

/// Applies `patch` to a cloned `(key, version)` representation of `old` and asserts every op
/// uses in-bounds indices, runs tail-to-head without invalidation, and yields `new`.
fn apply_patch(
    old: &[TimelineEntry],
    new: &[TimelineEntry],
    patch: &TimelinePatch,
) -> Vec<(TimelineKey, u64)> {
    let mut state: Vec<(TimelineKey, u64)> =
        old.iter().map(|e| (e.key.clone(), e.version)).collect();
    let new_snapshot: Vec<(TimelineKey, u64)> =
        new.iter().map(|e| (e.key.clone(), e.version)).collect();

    match patch {
        TimelinePatch::Noop => assert_eq!(state, new_snapshot),
        TimelinePatch::Reset(count) => {
            assert_eq!(*count, new.len());
            return new_snapshot;
        }
        TimelinePatch::Remeasure(range) => {
            assert!(range.start <= range.end && range.end <= state.len());
            for (slot, target) in state[range.clone()].iter_mut().zip(&new[range.clone()]) {
                assert_eq!(slot.0, target.key);
                slot.1 = target.version;
            }
            assert_eq!(state, new_snapshot);
        }
        TimelinePatch::Splice {
            old_range,
            new_count,
        } => {
            assert!(old_range.start <= old_range.end && old_range.end <= state.len());
            let mut replacement = Vec::with_capacity(*new_count);
            for offset in 0..*new_count {
                let target = &new[old_range.start + offset];
                replacement.push((target.key.clone(), target.version));
            }
            state.splice(old_range.clone(), replacement);
            assert_eq!(state, new_snapshot);
        }
        TimelinePatch::Batch(ops) => {
            let mut prev_start = usize::MAX;
            let mut cursor = state.len();
            // First check ops are strictly ordered from tail to head with non-overlapping ranges.
            for op in ops {
                let r = match op {
                    TimelineOp::Remeasure(r) => r,
                    TimelineOp::Splice { old_range, .. } => old_range,
                };
                assert!(r.start <= r.end && r.end <= cursor, "oob op {op:?}");
                assert!(r.end <= prev_start, "overlapping or unsorted op {op:?}");
                prev_start = r.start;
                cursor = state.len();
            }
            // Apply splices/remeasures using a matching view of `new` by key+version checks.
            let mut sim: Vec<Option<(TimelineKey, u64)>> = old
                .iter()
                .map(|e| Some((e.key.clone(), e.version)))
                .collect();
            for op in ops {
                match op {
                    TimelineOp::Remeasure(r) => {
                        for slot in &mut sim[r.clone()] {
                            let (key, _) = slot.as_ref().expect("present");
                            *slot = Some((key.clone(), u64::MAX));
                        }
                    }
                    TimelineOp::Splice {
                        old_range,
                        new_count,
                    } => {
                        sim.splice(old_range.clone(), vec![None; *new_count]);
                    }
                }
            }
            assert_eq!(sim.len(), new.len());
            for (slot, target) in sim.iter().zip(new) {
                match slot {
                    None => {}
                    Some((key, ver)) => {
                        assert_eq!(key, &target.key);
                        if *ver != u64::MAX {
                            assert_eq!(*ver, target.version);
                        }
                    }
                }
            }
            return new_snapshot;
        }
    }
    state
}

#[test]
fn banner_flip_plus_tail_stream_preserves_interior_rows() {
    let old = vec![
        banner(false),
        user(10, 0),
        user(11, 0),
        user(12, 0),
        working("Thinking", 0),
    ];
    let new = vec![
        banner(true),
        user(10, 0),
        user(11, 0),
        user(12, 0),
        working("Responding", 1),
        user(13, 0),
    ];
    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Batch(vec![
            TimelineOp::Splice {
                old_range: 5..5,
                new_count: 1,
            },
            TimelineOp::Remeasure(4..5),
            TimelineOp::Remeasure(0..1),
        ])
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn history_prepend_with_banner_flip_and_tail_update_keeps_existing_rows() {
    let old = vec![banner(false), user(10, 0), user(11, 0), working("a", 0)];
    let new = vec![
        banner(true),
        user(8, 0),
        user(9, 0),
        user(10, 0),
        user(11, 0),
        working("b", 1),
    ];
    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Batch(vec![
            TimelineOp::Remeasure(3..4),
            TimelineOp::Splice {
                old_range: 1..1,
                new_count: 2,
            },
            TimelineOp::Remeasure(0..1),
        ])
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn head_eviction_plus_tail_append_keeps_surviving_interior_intact() {
    let mut old = vec![banner(false)];
    old.extend((1..=500).map(|id| user(id, 0)));

    let mut new = vec![banner(false)];
    new.extend((11..=505).map(|id| user(id, 0)));

    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Batch(vec![
            TimelineOp::Splice {
                old_range: 501..501,
                new_count: 5,
            },
            TimelineOp::Splice {
                old_range: 1..11,
                new_count: 0,
            },
        ])
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn banner_removed_with_prepend_and_tail_append_orders_ops_tail_to_head() {
    let old = vec![banner(true), user(10, 0), user(11, 0), user(12, 0)];
    let new = vec![
        user(8, 0),
        user(9, 0),
        user(10, 0),
        user(11, 0),
        user(12, 0),
        user(13, 0),
    ];
    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Batch(vec![
            TimelineOp::Splice {
                old_range: 4..4,
                new_count: 1,
            },
            TimelineOp::Splice {
                old_range: 0..1,
                new_count: 2,
            },
        ])
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn completely_disjoint_replacement_falls_back_to_single_splice() {
    let old = vec![user(1, 0), user(2, 0)];
    let new = vec![user(3, 0), user(4, 0), user(5, 0)];
    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Splice {
            old_range: 0..2,
            new_count: 3,
        }
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn adjacent_changed_anchors_coalesce_into_single_remeasure() {
    let old = vec![user(1, 0), user(2, 0), user(3, 0), user(4, 0)];
    let new = vec![user(1, 1), user(2, 1), user(3, 0), user(4, 0), user(5, 0)];
    let patch = diff_timeline(&old, &new, false);
    assert_eq!(
        patch,
        TimelinePatch::Batch(vec![
            TimelineOp::Splice {
                old_range: 4..4,
                new_count: 1,
            },
            TimelineOp::Remeasure(0..2),
        ])
    );
    apply_patch(&old, &new, &patch);
}

#[test]
fn duplicate_keys_are_ignored_as_anchors_without_panicking() {
    let old = vec![user(1, 0), user(1, 0), user(2, 0), user(3, 0)];
    let new = vec![user(1, 0), user(2, 0), user(3, 0), user(4, 0)];
    let patch = diff_timeline(&old, &new, false);
    apply_patch(&old, &new, &patch);
}

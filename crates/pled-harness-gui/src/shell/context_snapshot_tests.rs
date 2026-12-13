use pled_harness_types::{CacheBreakpoint, ContextItem};

use super::*;

fn item(id: &str, kind: ContextKind, tokens: u32, mark: Option<&str>) -> ContextItem {
    ContextItem {
        id: id.to_owned(),
        kind,
        label: id.to_owned(),
        note: None,
        tokens,
        mark: mark.map(str::to_owned),
    }
}

fn breakdown() -> ContextBreakdown {
    ContextBreakdown {
        items: vec![
            item("system", ContextKind::System, 100, None),
            item("t:1", ContextKind::Tool, 50, Some("Stale: edited")),
            item("t:2", ContextKind::Tool, 70, None),
            item("u:3", ContextKind::User, 10, None),
        ],
        breakpoints: vec![CacheBreakpoint {
            label: "Last request".into(),
            note: None,
            at_tokens: 220,
        }],
        total_tokens: 230,
        pruned_items: 2,
        prompt_complete: true,
    }
}

#[test]
fn items_become_chunks_with_cache_and_marks() {
    let snap = apply_breakdown(ContextSnapshot::default(), &breakdown(), &HashSet::new());
    assert_eq!(snap.chunks.len(), 4);
    assert_eq!(snap.chunks[1].kind, ContextSegmentKind::ToolOutputs);
    assert!(snap.chunks[2].cached, "ends at 220, the breakpoint");
    assert!(!snap.chunks[3].cached, "past the breakpoint");
    assert!(snap.chunks[1].is_pending_prune());
    assert!(!snap.chunks[2].has_prune_mark());
    assert_eq!(snap.breakpoints.len(), 1);
    assert_eq!(snap.breakpoints[0].at_tokens, 220);
    // Dropping t:1 (starting at 100) restarts the cache from there: 220 - 100 re-written.
    assert_eq!(snap.cache_rewrite_estimate_tokens, Some(120));
    assert_eq!(
        snap.pruned_earlier_note.as_deref(),
        Some("2 results already replaced by stubs")
    );
}

#[test]
fn kept_ids_survive_a_refresh_and_memory_shares_the_files_colour() {
    let kept: HashSet<String> = ["t:1".to_owned()].into();
    let mut b = breakdown();
    b.items.push(item("memory", ContextKind::Memory, 5, None));
    let snap = apply_breakdown(ContextSnapshot::default(), &b, &kept);
    assert!(snap.chunks[1].has_prune_mark());
    assert!(!snap.chunks[1].is_pending_prune(), "kept by the user");
    assert_eq!(snap.chunks[4].kind, ContextSegmentKind::Files);
}

#[test]
fn nothing_marked_means_no_rewrite_estimate() {
    let mut b = breakdown();
    b.items[1].mark = None;
    b.pruned_items = 0;
    let snap = apply_breakdown(ContextSnapshot::default(), &b, &HashSet::new());
    assert_eq!(snap.cache_rewrite_estimate_tokens, None);
    assert_eq!(snap.pruned_earlier_note, None);
}

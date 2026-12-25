use pled_harness_types::CacheGranularity;

use super::*;

const ANTHROPIC: CacheGranularity = CacheGranularity::Breakpoints {
    lookback_blocks: 20,
    max_breakpoints: 4,
};

#[test]
fn boundaries_fill_the_free_slots_newest_first() {
    let blocks = vec![1; 40];
    assert_eq!(
        place(&blocks, &[3, 9, 15], Some(38), ANTHROPIC),
        vec![9, 15]
    );
    // The last message is the provider's own breakpoint.
    assert_eq!(place(&blocks, &[39], None, ANTHROPIC), Vec::<usize>::new());
}

#[test]
fn a_rolling_breakpoint_keeps_the_previous_request_within_lookback() {
    // 25 blocks arrived since the previous request (a wide parallel tool step).
    let blocks = vec![1; 40];
    assert_eq!(place(&blocks, &[3, 9], Some(15), ANTHROPIC), vec![9, 14]);
    // Within lookback: no rolling breakpoint needed.
    assert_eq!(place(&blocks, &[3, 9], Some(30), ANTHROPIC), vec![3, 9]);
}

#[test]
fn other_caches_need_no_breakpoints() {
    let blocks = vec![1; 40];
    assert!(place(&blocks, &[9], Some(15), CacheGranularity::ExactToken).is_empty());
    assert!(place(&[], &[], None, ANTHROPIC).is_empty());
}

#[test]
fn automatic_stride_milestones_fill_unused_slots_at_stable_request_ends() {
    // 50 messages × 2K tokens = 100K total, 1 block each, every even index ends a request.
    let blocks = vec![1; 50];
    let tokens = vec![2_000; 50];
    let request_ends: Vec<bool> = (0..50).map(|i| i % 2 == 0).collect();
    let placed = place_with_stride(&blocks, &tokens, &request_ends, &[], None, ANTHROPIC);
    // 24K reached at index 11 -> next request end is index 12 (26K).
    // 48K reached at index 23 -> next request end is index 24 (50K), tail_after = 25 > 20.
    // 72K reached at index 35 -> next request end is index 36 (74K), tail_after = 13 <= 20 (skipped).
    assert_eq!(placed, vec![12, 24]);

    // Appending a few more messages before 72K falls outside lookback keeps the exact same indices.
    let blocks_more = vec![1; 54];
    let tokens_more = vec![2_000; 54];
    let ends_more: Vec<bool> = (0..54).map(|i| i % 2 == 0).collect();
    assert_eq!(
        place_with_stride(&blocks_more, &tokens_more, &ends_more, &[], None, ANTHROPIC),
        vec![12, 24]
    );

    // An explicit boundary uses one slot; the remaining slot gets the newest eligible stride anchor.
    assert_eq!(
        place_with_stride(&blocks, &tokens, &request_ends, &[5], None, ANTHROPIC),
        vec![5, 24]
    );
}

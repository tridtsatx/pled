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

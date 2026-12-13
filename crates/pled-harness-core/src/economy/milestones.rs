//! Where extra cache breakpoints go on a provider that caches only at breakpoints the
//! client sets (spec §3 "Cache milestones"). The provider's own two stay (system
//! prompt, last block); the free slots get, in order: a rolling breakpoint at the end
//! of the previous request when the last block's lookback no longer reaches it, then
//! the newest subtask boundaries. A breakpoint at a boundary keeps the prefix before
//! it cached across a deep cut (measured: 17.4K tokens of rewrite saved by one).

use pled_harness_types::CacheGranularity;

/// Breakpoints the provider sets itself (system prompt, last block).
const OWN_BREAKPOINTS: u32 = 2;

/// Wire indices (ascending) that should carry a breakpoint, for a request of messages
/// with `blocks` content blocks each. `boundaries` are wire indices of subtask ends,
/// oldest first; `prev_end` is how many messages the previous request carried.
pub(crate) fn place(
    blocks: &[u32],
    boundaries: &[usize],
    prev_end: Option<usize>,
    granularity: CacheGranularity,
) -> Vec<usize> {
    let CacheGranularity::Breakpoints {
        lookback_blocks,
        max_breakpoints,
    } = granularity
    else {
        return Vec::new();
    };
    let Some(last) = blocks.len().checked_sub(1) else {
        return Vec::new();
    };
    let slots = max_breakpoints.saturating_sub(OWN_BREAKPOINTS) as usize;
    let mut out: Vec<usize> = Vec::with_capacity(slots);
    if let Some(end) = prev_end.filter(|end| (1..=last).contains(end)) {
        let since: u32 = blocks[end..].iter().sum();
        if since > lookback_blocks && slots > 0 {
            out.push(end - 1);
        }
    }
    for b in boundaries.iter().rev() {
        if out.len() == slots {
            break;
        }
        if *b < last && !out.contains(b) {
            out.push(*b);
        }
    }
    out.sort_unstable();
    out
}

#[cfg(test)]
#[path = "milestones_tests.rs"]
mod milestones_tests;

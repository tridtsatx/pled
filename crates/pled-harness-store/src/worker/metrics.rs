//! Queue depth, batch counters and latency snapshots for a single writer.

use std::sync::atomic::{AtomicU64, Ordering};

use pled_harness_types::LatencyHist;

use super::Store;

/// Per-worker instrumentation. Everything here is an atomic updated on the
/// request path — no poller, no background thread — so an idle daemon pays
/// nothing and a spike is recorded even if it lasts one call.
///
/// `wait` and `exec` are the pair that answers "is the store slow, or is it
/// just backed up": `exec` is the cost of the work itself (for a write, mostly
/// the fsync that `synchronous=FULL` asks for), `wait` is how long a caller
/// queued behind other callers.
#[derive(Debug, Default)]
pub(crate) struct StoreMetrics {
    pub(crate) wait: LatencyHist,
    pub(crate) exec: LatencyHist,
    /// One sample per batch: the commit that carried it.
    pub(crate) commit: LatencyHist,
    pub(crate) enqueued: AtomicU64,
    pub(crate) completed: AtomicU64,
    /// Sends that found the queue closed or full.
    pub(crate) refused: AtomicU64,
    pub(crate) faults: AtomicU64,
    /// Commits run, whatever their depth. Divided into `completed` it is the
    /// mean batch size, which is the number that says whether grouping is
    /// actually happening.
    pub(crate) batches: AtomicU64,
    pub(crate) queue_depth: AtomicU64,
    pub(crate) queue_high_water: AtomicU64,
}

impl StoreMetrics {
    pub(crate) fn enqueued(&self) {
        self.enqueued.fetch_add(1, Ordering::Relaxed);
        let depth = self.queue_depth.fetch_add(1, Ordering::Relaxed) + 1;
        self.queue_high_water.fetch_max(depth, Ordering::Relaxed);
    }

    pub(crate) fn dequeued(&self) {
        self.queue_depth.fetch_sub(1, Ordering::Relaxed);
        self.completed.fetch_add(1, Ordering::Relaxed);
    }
}

impl Store {
    /// Number of commands queued for the writer thread and not yet picked up (a gauge,
    /// 0 when idle). Commands in the batch currently executing are not counted.
    pub fn queue_depth(&self) -> usize {
        self.inner.metrics.queue_depth.load(Ordering::Relaxed) as usize
    }

    /// A reading of this worker's instrumentation. Cheap enough to call from a
    /// request handler: a fixed number of atomic loads and no locking.
    pub fn stats(&self) -> pled_harness_types::StoreStats {
        let metrics = &self.inner.metrics;
        pled_harness_types::StoreStats {
            enqueued: metrics.enqueued.load(Ordering::Relaxed),
            completed: metrics.completed.load(Ordering::Relaxed),
            refused: metrics.refused.load(Ordering::Relaxed),
            faults: metrics.faults.load(Ordering::Relaxed),
            batches: metrics.batches.load(Ordering::Relaxed),
            queue_depth: metrics.queue_depth.load(Ordering::Relaxed),
            queue_high_water: metrics.queue_high_water.load(Ordering::Relaxed),
            wait: metrics.wait.snapshot(),
            exec: metrics.exec.snapshot(),
            commit: metrics.commit.snapshot(),
        }
    }
}

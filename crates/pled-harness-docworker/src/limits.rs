//! Process-level caps for one document worker run: wall clock, memory, output size, and how
//! many workers may run at once. Content caps live with their format (`PdfLimits`,
//! [`crate::OfficeRequest`]).

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Largest request JSON the worker accepts on stdin, and the parent will send (1 MiB).
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// Largest stdout payload accepted from the worker process (32 MiB).
pub const MAX_WORKER_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// Largest stderr snippet retained from a crashed worker (8 KiB).
pub const MAX_WORKER_STDERR_BYTES: usize = 8 * 1024;

/// Default wall-clock deadline for one worker invocation.
pub const DEFAULT_WORKER_TIMEOUT_SECS: u64 = 30;

/// CPU seconds a worker may use beyond the wall-clock timeout before the kernel kills it
/// (`RLIMIT_CPU`): the backstop for a worker whose parent died.
pub const CPU_GRACE_SECS: u64 = 5;

/// Default memory cap for the worker process (1.5 GiB).
///
/// On Unix (`RLIMIT_AS`) this caps virtual address space, which includes the binary,
/// shared libraries, thread stacks (`RAYON_NUM_THREADS=1`), and allocator arenas.
/// On Windows (`JOB_OBJECT_LIMIT_JOB_MEMORY`) this caps committed memory of the job.
pub const DEFAULT_WORKER_MEMORY_BYTES: u64 = 1536 * 1024 * 1024;

/// Default resident-memory cap (1 GiB), enforced by the parent polling the worker. It is the
/// only memory cap macOS applies: `RLIMIT_AS` is not honoured for `mmap` there.
pub const DEFAULT_WORKER_RSS_BYTES: u64 = 1024 * 1024 * 1024;

/// Workers allowed to run at once in this process, across every agent and tool call.
pub const MAX_CONCURRENT_WORKERS: usize = 2;

/// Cap on Office markdown (in chars) one worker run returns (4 Mi chars).
pub const MAX_OFFICE_MARKDOWN_CHARS: usize = 4 * 1024 * 1024;

/// Per-invocation process caps passed to the worker runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerLimits {
    pub timeout_secs: u64,
    pub memory_bytes: u64,
    pub rss_bytes: u64,
    pub max_output_bytes: usize,
}

impl Default for WorkerLimits {
    fn default() -> Self {
        Self {
            timeout_secs: DEFAULT_WORKER_TIMEOUT_SECS,
            memory_bytes: DEFAULT_WORKER_MEMORY_BYTES,
            rss_bytes: DEFAULT_WORKER_RSS_BYTES,
            max_output_bytes: MAX_WORKER_OUTPUT_BYTES,
        }
    }
}

impl WorkerLimits {
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.max(1))
    }
}

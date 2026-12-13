//! `pled calibrate`: measure what a model route's prompt cache does and where its long-context
//! answers degrade, by driving the provider directly with synthetic dialogs of known size
//! (spec `2026-12-11-context-economy-design.md` §6).
//!
//! - [`target`]: what requests go to (a provider's `complete`; [`loop_target`] for a loop transport)
//! - [`history`]: the synthetic dialogs and the edits applied to them
//! - [`scenarios`], [`ttl`], [`mid_edit`]: the measurements; [`measure`] holds their raw results
//! - [`quality`]: the θ_q test (needle and multi-hop retrieval at growing fill)
//! - [`analyze`]: raw results → a `CacheProfile`; [`report`]: the priors row and the summary
//! - [`record`]: the raw JSONL of every request
//! - [`run`]: the whole run
//!
//! A run holds no prompt text or credential in its output: records carry counts and timings.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod analyze;
pub mod estimate;
pub mod history;
pub mod loop_target;
pub mod measure;
pub mod mid_edit;
pub mod options;
pub mod quality;
pub mod record;
pub mod report;
pub mod run;
pub mod scenarios;
pub mod target;
pub mod ttl;

#[cfg(test)]
mod fake;

pub use options::{Options, now_stamp};
pub use record::{JsonlSink, MemorySink, Sink};
pub use run::{Report, run};
pub use target::{ProviderTarget, Target};

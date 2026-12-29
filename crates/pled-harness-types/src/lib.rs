//! Pure data contracts for Pled Harness.
//!
//! Rules for this crate:
//! - no IO, no tokio, no terminal types; only `serde`/`serde_json` as dependencies (plus the
//!   cargo-hakari workspace-hack, which only unifies features);
//! - every type here is a wire or storage contract, so serde shape changes are breaking;
//! - helpers are small and pure (formatting, arithmetic over the DTOs).

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod admin;
pub mod at_ref;
pub mod bash_marker;
pub mod brand;
pub mod cache_evidence;
pub mod config;
pub mod context_breakdown;
pub mod cron_expr;
pub mod disk;
pub mod economy;
pub mod files;
pub mod fusion;
pub mod ids;
pub mod images;
pub mod instructions;
pub mod mcp_cli;
pub mod media;
pub mod message;
pub mod metrics;
pub mod model;
pub mod network;
pub mod output_page;
pub mod path_read;
pub mod paths;
pub mod pricing;
pub mod promo;
pub mod protocol;
pub mod question;
pub mod redact;
pub mod region;
pub mod remote;
pub mod reports;
pub mod reset_credits;
pub mod schedule;
pub mod service;
pub mod shell_worker;
pub mod state;
pub mod stream;
pub mod task_outcome;
pub mod telemetry;
pub mod text;
pub mod throughput;
pub mod time;
pub mod transcript;
pub mod update;
pub mod usage_overview;

pub use admin::*;
pub use at_ref::*;
pub use config::*;
pub use context_breakdown::*;
pub use disk::*;
pub use economy::*;
pub use files::*;
pub use fusion::*;
pub use ids::*;
pub use images::*;
pub use instructions::*;
pub use mcp_cli::*;
pub use media::*;
pub use message::*;
pub use metrics::*;
pub use model::*;
pub use network::{DnsCandidateStatus, NetworkStatus};
pub use path_read::*;
pub use paths::*;
pub use pricing::*;
pub use promo::{Promo, PromoPhase};
pub use protocol::*;
pub use question::*;
pub use redact::SecretSet;
pub use region::is_region_block;
pub use remote::*;
pub use reports::*;
pub use reset_credits::*;
pub use schedule::*;
pub use service::*;
pub use state::*;
pub use stream::*;
pub use task_outcome::TaskOutcome;
pub use telemetry::*;
pub use text::strip_ansi;
pub use time::now_ms;
pub use transcript::*;
pub use update::*;
pub use usage_overview::*;

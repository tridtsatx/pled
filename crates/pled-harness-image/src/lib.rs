//! Image preparation for model attachments and a bounded content-addressed store.
//!
//! [`prepare`] decodes, strips metadata, downscales and caps input images;
//! [`store`] shares immutable image bytes between the daemon, GUI and providers.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod prepare;
pub mod store;

pub use prepare::{MAX_IMAGES, PrepareError, Prepared, prepare};

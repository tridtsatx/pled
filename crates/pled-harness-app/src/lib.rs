//! Pled Harness client state: daemon event reducers, the transcript model,
//! permissions and questions, slash commands, caches and file completion.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod action;
pub mod app;
pub mod at_complete;
pub mod bash;
pub mod cache;
pub mod commands;
pub mod error_text;
pub mod file_index;
pub mod language;
pub mod model_catalog;
pub mod qr;
pub mod sandbox_view;
pub mod settings_catalog;
pub mod state;
mod timing;

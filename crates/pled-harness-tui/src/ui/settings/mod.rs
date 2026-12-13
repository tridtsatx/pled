//! The settings screen (`/settings`, `/config`, the hub's Settings row and
//! search results): tabs across the top, the tab's groups down the left, the
//! group's `Label  value` rows on the right, a fixed three-line description
//! and a hint row. Every placement comes from the registry layout
//! (`pled_harness_config::registry::LAYOUT`).
//!
//! [`catalog`] lists the placed registry rows and searches them; [`model`]
//! holds what the screen is looking at and answers a key with a
//! [`SettingsOutcome`] the host carries out; [`draw`] paints it; [`text`]
//! words a registry entry; [`tabs`] windows the tab row.

pub use pled_harness_app::settings_catalog as catalog;
mod draw;
mod edit;
mod model;
mod tabs;
mod text;

pub use draw::{draw, list_height};
pub use model::{SettingsOutcome, SettingsState, on_key};

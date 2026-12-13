//! The terminal client (TUI spec `docs/superpowers/specs/2026-09-09-tui-layout-design.md`
//! and mockup). Alt-screen, own scrollback, persistent rail.
//!
//! Module map:
//! - `app`: event loop — client events, terminal input, ticks; redraw scheduling
//! - `state`: all mutable UI state ([`state::AppState`]) and how events mutate it
//! - `layout`: rects per width tier (spec §8)
//! - `ui`: widgets — rail, dialog, panel, input, footer, overlays, toasts
//! - `keys`: key bindings and the interaction mode machine (spec §5–§7)
//! - `lock`: the `alt+l` notice lock — hold orchestrator-bound notices, release
//!   them paced (`offer` / `tick`), and say so in a badge
//! - `commands`: slash commands
//! - `terminal`: raw mode / alt screen / mouse capture / panic hook
//! - `backpressure`: frame scheduler — nominal cadence, measured degradation,
//!   phase-stable ticker, elapsed-time animation phase
//! - `render_metrics`: what the frame path pays, reported by `pled stats`

pub mod app;
pub use pled_harness_app::at_complete;
pub mod backpressure;
pub mod bash;
pub mod binding;
pub use pled_harness_app::cache;
pub mod clipboard;
mod clipboard_os;
pub mod clipboard_read;
pub mod commands;
pub mod double_shift;
pub mod editor;
pub use pled_harness_app::file_index;
pub mod font;
pub mod keys;
pub mod keys_history;
pub mod keys_menu;
pub mod keys_palette;
pub mod keys_picker;
pub mod keys_prompt;
pub mod keys_search;
pub mod keys_stop;
pub mod keys_submit;
pub mod layout;
pub mod lock;
pub mod mouse;
pub mod nav;
pub mod notify;
pub mod paste;
mod paste_burst;
pub mod render_metrics;
pub mod state;
pub mod terminal;
pub use pled_harness_app::timing;
pub mod tui_state;
pub mod ui;

#[cfg(test)]
mod commands_tests;
#[cfg(test)]
mod no_cyrillic_tests;

use std::path::PathBuf;

use pled_harness_client::ClientOptions;
use pled_harness_remote_client::hosts::RemoteHost;
use pled_harness_types::{Attach, Config, Request};

pub use app::run;

/// What `pled` (no subcommand) passes to the TUI.
#[derive(Clone, Debug)]
pub struct TuiOptions {
    pub client: ClientOptions,
    pub config: Config,
    pub attach: Attach,
    /// Session-bound requests sent once the first attach lands, ahead of
    /// `initial_prompt`: the `--model/--effort/--mode` flags for a resumed or
    /// latest session, which `Attach::Resume`/`Latest` cannot carry.
    pub attach_overrides: Vec<Request>,
    /// Sent as the first user message when given on the command line.
    pub initial_prompt: Option<String>,
    pub cwd: PathBuf,
    pub app_version: String,
    /// Whether `/analyze` is available. A flag rather than a setting: the page is
    /// a reading of one run, and leaving it on across sessions would keep
    /// feeding records nobody reads.
    pub analyze_mode: bool,
    /// Drive this paired host's daemon through the relay instead of the local
    /// one (`pled --remote` without a GUI). No local daemon is involved.
    pub remote: Option<RemoteHost>,
}

#[derive(Debug, thiserror::Error)]
pub enum TuiError {
    #[error("client: {0}")]
    Client(#[from] pled_harness_client::ClientError),
    #[error("terminal: {0}")]
    Io(#[from] std::io::Error),
    #[error("remote host: {0}")]
    Remote(#[from] pled_harness_remote_client::hosts::HostError),
}

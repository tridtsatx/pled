//! Pled Harness desktop GUI on GPUI (design spec of 2026-12-07).

pub mod app;
pub mod auto_copy;
pub mod cli_install;
pub mod composer;
pub mod embed;
pub mod files;
mod fonts;
pub mod format;
pub mod frame;
pub mod icons;
pub mod ladybug;
pub mod lightbox;
pub mod markdown;
pub mod notifications;
mod open_window;
pub mod overlays;
pub mod promo;
pub mod prompts;
pub mod rate_limits;
pub mod remote;
pub mod shell;
pub mod theme;
pub mod transcript;
pub mod views;
pub mod voice;
pub mod webview;
pub mod widgets;
pub mod window_title;

use std::path::PathBuf;

use pled_harness_client::ClientOptions;
use pled_harness_types::{Attach, Config, Request};

#[cfg(feature = "standalone")]
mod standalone;
#[cfg(feature = "standalone")]
pub use standalone::{GuiError, run};

#[cfg(all(test, feature = "standalone"))]
mod visual_audit;

/// What the app model starts from: what the `pled` binary passes into the desktop GUI
/// and what an embedded panel builds from its [`embed::EmbedOptions`].
#[derive(Clone, Debug)]
pub struct GuiOptions {
    pub client: ClientOptions,
    pub config: Config,
    pub attach: Attach,
    /// Session-bound requests sent once the first attach lands, ahead of
    /// `initial_prompt`: explicit `--model/--effort/--mode` flags for a resumed or
    /// latest session, which `Attach::Resume`/`Latest` cannot carry.
    pub attach_overrides: Vec<Request>,
    /// Sent as the first user message once the session attaches, when given on the CLI.
    pub initial_prompt: Option<String>,
    pub cwd: PathBuf,
    pub app_version: String,
    /// The window drives the daemon of this paired host through the relay instead of the local
    /// one (`client` keeps this computer's paths; nothing is spawned).
    pub remote: Option<remote::RemoteHost>,
    /// A pairing code to put into the connect dialog (a `pled://pair/…` link opened on this
    /// computer). Only meaningful with an unpaired `remote`; the code is never pairing's
    /// answer to a click, the dialog waits for the user to confirm it.
    pub pair_code: Option<String>,
}

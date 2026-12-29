//! Release detection and self-update.
//!
//! Releases live on the release server: `GET /downloads.json` lists the files and
//! `GET /download/<name>` serves them (`pled-harness-<version>-x86_64-linux-<variant>` with a
//! `<name>.sha256` next to it; macOS is one `pled-harness-<version>-aarch64-macos.dmg`, which only
//! the installer unpacks: a signed app bundle is never patched in place). This crate knows how to read that listing ([`listing`]),
//! remember when it was last read ([`state`]), decide whether the running binary may
//! replace itself ([`target`]) and do the replacement ([`install`]). It owns no timer
//! and no thread: callers decide when to ask.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod install;
pub mod listing;
pub mod ownership;
pub mod state;
pub mod target;
pub mod variant;

use std::time::Duration;

pub use install::{
    Installed, Progress, install, install_for_channel, install_with_progress,
    install_with_progress_for_channel, old_paths, remove_old,
};
pub use listing::{
    Release, WINDOWS_SETUP_SUFFIX, artifact_url, channel_downloads_base, fetch_listing,
    fetch_listing_for, newest, newest_for_channel, parse_for_channel,
};
pub use state::{CHECK_INTERVAL_SECS, CheckState};
pub use target::{NotReplaceable, replaceable_exe};
pub use variant::{own_variant, windows_variant};

/// The running version (`1.3.1` or `1.3.1-nightly.20261229`), the one releases are compared with.
pub const CURRENT_VERSION: &str = pled_harness_config::RELEASE_VERSION;
/// The release channel baked into this binary.
pub const CURRENT_CHANNEL: pled_harness_types::UpdateChannel = pled_harness_config::BUILD_CHANNEL;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A transfer that makes no progress for this long fails.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("cannot reach the release server: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the release server answered {0}")]
    Status(u16),
    #[error("unreadable release listing: {0}")]
    Listing(String),
    #[error("no {variant} release is published")]
    NoRelease { variant: String },
    #[error("{0}")]
    NotReplaceable(#[from] NotReplaceable),
    #[error("{0} is a disk image, not a binary: update with the installer")]
    NotABinary(String),
    #[error("the download is not what the server listed: {0}")]
    Mismatch(String),
    #[error("the downloaded binary does not run as {version}: {detail}")]
    BadBinary { version: String, detail: String },
    #[error("update timed out")]
    Timeout,
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl UpdateError {
    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// The HTTP client the daemon and the CLI use for the release server: Pled Harness's proxy
/// settings (`[provider] proxy`, else the environment) and the network policy the
/// daemon installed, with connect and stall timeouts.
pub fn http_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    let setting =
        pled_harness_net::ProxySetting::resolve(None, proxy).map_err(|err| err.to_string())?;
    pled_harness_net::client_builder(&setting)
        .map_err(|err| err.to_string())?
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .user_agent(pled_harness_types::user_agent())
        .build()
        .map_err(|err| err.to_string())
}

/// `base` without a trailing slash.
pub(crate) fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(all(test, unix))]
#[path = "install_tests.rs"]
mod install_tests;
#[cfg(test)]
#[path = "listing_tests.rs"]
mod listing_tests;
#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;
#[cfg(test)]
#[path = "swap_tests.rs"]
mod swap_tests;
#[cfg(all(test, unix))]
#[path = "target_tests.rs"]
mod target_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
#[path = "variant_tests.rs"]
mod variant_tests;

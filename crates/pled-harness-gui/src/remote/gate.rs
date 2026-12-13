//! What a window driving a remote host does not offer, and why.
//!
//! Two reasons keep a control out of a remote window: it acts on this computer while the
//! session lives on the host (opening files, listing folders, `config.toml` keys the host's
//! daemon reads from its own file), or the host's daemon refuses it from a paired device
//! (installing updates, telemetry changes, disk clean-up, stopping it, pairing other devices;
//! see `pled-daemon`'s `connection.rs` and `remote.rs`). Such controls are hidden or off
//! rather than left to fail.

use pled_harness_config::registry::{self, SettingsTab};

/// Whose settings a page holds, as a remote window sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabOwner {
    /// This computer's: written to the local `config.toml` and read by this window.
    ThisComputer,
    /// The host's, shown as the host's daemon reports it; its changes are refused.
    HostReadOnly,
    /// The host's, read by its daemon from its own `config.toml`, which this window cannot
    /// edit; or refused outright from a paired device.
    Host,
}

fn owner(tab: SettingsTab) -> TabOwner {
    match tab {
        // The window's look and its keys.
        SettingsTab::Appearance | SettingsTab::Input => TabOwner::ThisComputer,
        // The host's disk usage; clearing the cache or old logs is refused.
        SettingsTab::Disk => TabOwner::HostReadOnly,
        // Pairing and devices are the host user's; installing updates and changing telemetry
        // are refused from a paired device.
        SettingsTab::Remote | SettingsTab::Updates | SettingsTab::Privacy => TabOwner::Host,
        SettingsTab::Model
        | SettingsTab::Context
        | SettingsTab::Files
        | SettingsTab::Shell
        | SettingsTab::Sandbox
        | SettingsTab::Tools
        | SettingsTab::Providers
        | SettingsTab::Network
        | SettingsTab::Plugins => TabOwner::Host,
    }
}

/// Whether a window shows the settings page `tab` (every page when it drives the local daemon).
pub fn settings_tab_shown(tab: SettingsTab, remote: bool) -> bool {
    !remote || owner(tab) != TabOwner::Host
}

/// Whether `key` is this computer's setting: the GUI's own `gui.*` keys and the keys of the
/// appearance and input pages. Everything else is read by the daemon, so a remote window does
/// not write it to this computer's `config.toml` (it would change nothing on the host).
pub fn is_local_setting(key: &str) -> bool {
    key.starts_with("gui.")
        || registry::placement(key).is_some_and(|group| owner(group.tab) == TabOwner::ThisComputer)
}

/// Whether a window shows (and may change) the settings row `key`.
pub fn setting_shown(key: &str, remote: bool) -> bool {
    !remote || is_local_setting(key)
}

/// Whether a link clicked in a remote window can be opened here: web and mail links can; a
/// file path or a `file://` URL names a file on the host.
pub fn opens_here(url: &str) -> bool {
    let url = url.trim();
    let lower = |prefix: &str| {
        url.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    lower("http://") || lower("https://") || lower("mailto:")
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod gate_tests;

//! Pled Setup (`pled-installer.exe`): installs Pled Harness for the current Windows user, no
//! admin, and uninstalls it. The same steps as `install.ps1` (crates/pled-harness-relay), in a
//! small window: the build for this CPU (`windows-v3` with AVX2, else `windows-v2`) from the
//! release listing, downloaded and checked by `pled-harness-update`, put in
//! `%LOCALAPPDATA%\Programs\Pled\pled.exe`; then `pled.exe windows-integration install` adds
//! the user PATH, the Start-menu shortcut, the `pled://` link handler and the "Installed apps"
//! entry (whose uninstall runs `pled.exe windows-integration uninstall`, as `--uninstall`
//! here does).
//!
//! The window and the system changes are Windows only; the rest builds and is tested everywhere.

pub mod error;
pub mod job;
pub mod plan;
pub mod system;
pub mod ui;

pub use error::InstallerError;

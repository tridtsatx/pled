//! OS shims shared by the daemon, the clients and the bridges.
//!
//! - [`signal`]: shutdown signals with the same vocabulary on Unix and Windows.
//! - [`private`]: files and directories only their owner may use.
//! - [`launcher`]: which file a program name starts on Windows (`PATHEXT`, `.cmd` shims).
//! - [`console`]: child processes without a console window on Windows.
//! - `session_end` (Windows): logoff and shutdown as a hidden window sees them.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod console;
pub mod launcher;
pub mod memory;
pub mod private;
#[cfg(windows)]
mod session_end;
pub mod signal;

pub use console::{hide_console_window, hide_console_window_tokio};
pub use private::{
    create_private_dir, open_private, private_open_options, restrict_dir, restrict_file,
    write_private_atomic,
};
pub use signal::{ShutdownReason, ShutdownSignals};

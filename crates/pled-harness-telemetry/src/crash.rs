//! Panics: a panic hook records where Pled Harness panicked (never what it said) in a small
//! capped file; the next report carries them.
//!
//! The hook runs in whatever process panicked (the TUI, the GUI, the daemon, a `pled`
//! subcommand), none of which share memory, so it reads `[telemetry] enabled` from the
//! config file itself and writes to the state directory. It does nothing while telemetry
//! is off.

use std::path::PathBuf;

use pled_harness_telemetry_wire::{Crash, MAX_LIST};

use crate::files::{self, Files};
use crate::now_secs;

/// Crashes kept between two reports; the oldest go first.
pub const MAX_CRASHES: usize = 16;

/// `crates/<crate>/src/<file>.rs:<line>` for a panic in Pled Harness's own source, `external`
/// for anything else (a dependency, the standard library, a plugin). Our own files are the
/// relative `crates/pled-harness…` paths of a workspace build; a registry or vendored path is
/// absolute or starts with `..`, and an absolute path would carry the user's home.
pub fn location(file: &str, line: u32) -> String {
    let own = file.starts_with("crates/pled-harness")
        && file.ends_with(".rs")
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'));
    if own {
        format!("{file}:{line}")
    } else {
        "external".to_string()
    }
}

/// Appends one crash to the file, dropping the oldest beyond [`MAX_CRASHES`].
pub fn append(files: &Files, crash: Crash) -> std::io::Result<()> {
    let mut all = read(files);
    all.push(crash);
    let extra = all.len().saturating_sub(MAX_CRASHES.min(MAX_LIST));
    all.drain(..extra);
    files::write_json(&files.crashes, &all)
}

/// The crashes waiting for the next report.
pub fn read(files: &Files) -> Vec<Crash> {
    files::read_json(&files.crashes).unwrap_or_default()
}

/// Forgets the crashes a report carried; those recorded since stay.
pub fn forget(files: &Files, sent: &[Crash]) {
    let left: Vec<Crash> = read(files)
        .into_iter()
        .filter(|c| !sent.contains(c))
        .collect();
    if left.is_empty() {
        files::remove(&files.crashes);
    } else if let Err(err) = files::write_json(&files.crashes, &left) {
        log::warn!("cannot update the crash file: {err}");
    }
}

/// What the panic hook needs to know about the process it sits in.
#[derive(Clone, Debug)]
pub struct HookEnv {
    pub config_file: PathBuf,
    pub state_dir: PathBuf,
    /// `CARGO_PKG_VERSION`-led app version (`1.2.0` or `1.2.0+abc1234`).
    pub app_version: String,
}

/// Whether `[telemetry] enabled = true` in the config file at `path`.
pub fn enabled_in_config(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get("telemetry")?.get("enabled")?.as_bool())
        .unwrap_or(false)
}

/// Installs the panic hook, chained before the one that was set. Install it once, first
/// thing in `main`, for every subcommand.
pub fn install_panic_hook(env: HookEnv) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            record(&env, at.file(), at.line());
        }
        previous(info);
    }));
}

pub(crate) fn record(env: &HookEnv, file: &str, line: u32) {
    if !enabled_in_config(&env.config_file) {
        return;
    }
    let version = env.app_version.split('+').next().unwrap_or_default();
    let crash = Crash {
        at: now_secs(),
        location: location(file, line),
        version: crate::counters::cap_str(version),
    };
    // A failing disk must not turn a panic into a second failure.
    let _ = append(&Files::in_dir(&env.state_dir), crash);
}

//! Tiny file logger for the `log` facade. No timers, no background thread: each
//! record is formatted and appended under a mutex. Level from `PLED_LOG`
//! (`error|warn|info|debug|trace`, default `trace` in debug builds, `warn` in release).
//!
//! Log files are bounded: once a file passes [`LOG_MAX_BYTES`] it is renamed to
//! `<name>.1` (replacing the previous one) and a fresh file is started, so each log
//! costs at most two caps on disk. The check runs at open and on the write path.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Size at which a log file is rotated to `<name>.1`.
pub const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// Default logging filter level depending on the build profile.
///
/// Returns `log::LevelFilter::Trace` in debug builds (`cfg!(debug_assertions)` is true)
/// to capture detailed diagnostic information, and `log::LevelFilter::Warn` in release
/// builds to minimize logging overhead and noise.
pub fn default_level() -> log::LevelFilter {
    default_level_for(cfg!(debug_assertions))
}

/// Pure helper for `default_level` taking an explicit `debug_assertions` flag,
/// allowing both profile defaults to be unit tested directly.
pub fn default_level_for(debug_assertions: bool) -> log::LevelFilter {
    if debug_assertions {
        log::LevelFilter::Trace
    } else {
        log::LevelFilter::Warn
    }
}

/// Level applied to records from crates that are not ours. `trace` in a debug
/// build means tokio, mio, rustls and hyper each log on every event-loop turn,
/// which buries our own records and writes far more than it is worth; their
/// warnings and errors are still kept, because those are the ones worth seeing.
const DEPENDENCY_LEVEL: log::LevelFilter = log::LevelFilter::Warn;

/// Whether a record's target belongs to this workspace. Every crate here is
/// named `pled_harness…` (the binary's own crate is `pled_harness` too), and
/// `log` targets default to the module path.
fn is_own_target(target: &str) -> bool {
    target.starts_with("pled_harness")
}

/// The open log file plus what rotation needs to know about it.
struct Sink {
    file: File,
    /// Bytes in `file` as far as this process knows: its length at open plus what
    /// this process appended since. Other writers of the same path are not
    /// counted, so with N processes sharing a log the file can reach N caps
    /// before one of them rotates it.
    written: u64,
    /// `None` for a logger over a bare `File` (no rotation).
    rotation: Option<Rotation>,
}

struct Rotation {
    path: PathBuf,
    max_bytes: u64,
}

/// File logger backend implementing `log::Log`.
pub struct FileLogger {
    sink: Mutex<Sink>,
    level: log::LevelFilter,
}

impl FileLogger {
    /// Logger over an already open file; never rotates.
    pub fn new(file: File, level: log::LevelFilter) -> Self {
        Self {
            sink: Mutex::new(Sink {
                file,
                written: 0,
                rotation: None,
            }),
            level,
        }
    }

    /// Logger appending to `path`, rotating it to `<path>.1` whenever it grows
    /// past `max_bytes`. A file already over the cap is rotated before the first
    /// record is written, through the same inode-checked path as the write
    /// side, so two processes starting on one oversized log rotate it once and
    /// neither fails.
    pub fn rotating(path: &Path, level: log::LevelFilter, max_bytes: u64) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = open_append(path)?;
        let written = file.metadata()?.len();
        let mut sink = Sink {
            file,
            written,
            rotation: Some(Rotation {
                path: path.to_path_buf(),
                max_bytes,
            }),
        };
        sink.rotate_if_full();
        Ok(Self {
            sink: Mutex::new(sink),
            level,
        })
    }

    /// The level a target is held to: the configured one for our own crates,
    /// `DEPENDENCY_LEVEL` for everything else — but never above what was asked
    /// for, so `PLED_LOG=error` stays quiet across the board.
    fn level_for(&self, target: &str) -> log::LevelFilter {
        if is_own_target(target) {
            self.level
        } else {
            self.level.min(DEPENDENCY_LEVEL)
        }
    }
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.level_for(metadata.target())
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let level = record.level();
        let target = record.target();
        let args = record.args();
        let line = format!("{ts} {level:<5} {target}: {args}\n");
        let mut sink = match self.sink.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if sink.file.write_all(line.as_bytes()).is_ok() {
            sink.written = sink.written.saturating_add(line.len() as u64);
        }
        sink.rotate_if_full();
    }

    fn flush(&self) {
        let mut sink = match self.sink.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let _ = sink.file.flush();
    }
}

impl Sink {
    /// Past the cap: rename the file to `<path>.1` and continue in a fresh one.
    /// When another process already rotated (the path no longer names our
    /// file), only reopen the path. Failures keep the current file: logging
    /// must never take the process down.
    fn rotate_if_full(&mut self) {
        let Some(rotation) = &self.rotation else {
            return;
        };
        if self.written < rotation.max_bytes {
            return;
        }
        let path = &rotation.path;
        let already_rotated = match (std::fs::metadata(path), self.file.metadata()) {
            (Ok(on_disk), Ok(ours)) => !same_file(&on_disk, &ours),
            // The path is gone (deleted or renamed away): start it again.
            (Err(_), _) => true,
            (Ok(_), Err(_)) => false,
        };
        // Not atomic with the check above: a writer that rotates in between has
        // its fresh file renamed over its `.1` by us. The window is two
        // syscalls wide and costs only an early rotation of a near-empty file.
        // NotFound means the path vanished meanwhile: just reopen it.
        if !already_rotated
            && let Err(error) = std::fs::rename(path, rotated_path(path))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            // Retry only after another cap's worth, not on every record.
            self.written = 0;
            return;
        }
        let Ok(file) = open_append(path) else {
            self.written = 0;
            return;
        };
        self.written = file.metadata().map_or(0, |meta| meta.len());
        self.file = file;
    }
}

#[cfg(unix)]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// No inode identity off unix: assume nobody else rotated.
#[cfg(not(unix))]
fn same_file(_: &std::fs::Metadata, _: &std::fs::Metadata) -> bool {
    true
}

fn open_append(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// `daemon.log` → `daemon.log.1`.
pub fn rotated_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".1");
    PathBuf::from(name)
}

/// Install the global logger writing to `path`, bounded by [`LOG_MAX_BYTES`].
/// Calling twice is a no-op. Format: `2026-09-09T12:34:56.789Z INFO  target: message`.
pub fn init_file_logger(path: &Path, level: log::LevelFilter) -> std::io::Result<()> {
    let logger = FileLogger::rotating(path, level, LOG_MAX_BYTES)?;
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
    Ok(())
}

/// Parse `PLED_LOG`; `None` when unset or invalid.
pub fn level_from_env(value: Option<&str>) -> Option<log::LevelFilter> {
    let s = value?.trim();
    match s.to_ascii_lowercase().as_str() {
        "error" => Some(log::LevelFilter::Error),
        "warn" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" => Some(log::LevelFilter::Trace),
        "off" => Some(log::LevelFilter::Off),
        _ => None,
    }
}

#[cfg(test)]
#[path = "logging_tests.rs"]
mod logging_tests;

//! Optional attach timing on stderr.

use std::time::Instant;

/// Whether timing output is enabled. Read once at startup.
pub fn enabled() -> bool {
    fn is_on(name: &str) -> bool {
        std::env::var(name).is_ok_and(|v| v == "1")
    }
    is_on("PLED_TIMING") || is_on("PLED_DEBUG_TIMING")
}

/// Print `[timing] <label>: <ms>` (elapsed since `start`) to stderr when `on`.
pub fn mark(on: bool, label: &str, start: Instant) {
    if on {
        eprintln!(
            "[timing] {label}: {:.2} ms",
            start.elapsed().as_secs_f64() * 1e3
        );
    }
}

//! The environment the utilities see: the process's, or the one a shell command runs with
//! (`X=1 awk ...`, `TZ=UTC touch -t ...`), set for the utility's thread by [`with_env`].

use std::cell::RefCell;

use chrono::{FixedOffset, Offset, Utc};

use crate::UtilError;

thread_local! {
    static OVERRIDE: RefCell<Option<Vec<(String, String)>>> = const { RefCell::new(None) };
}

/// Runs `f` with `vars` as the whole environment the utilities see on this thread.
pub fn with_env<R>(vars: Vec<(String, String)>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Vec<(String, String)>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            OVERRIDE.with(|cell| *cell.borrow_mut() = previous);
        }
    }
    let previous = OVERRIDE.with(|cell| cell.borrow_mut().replace(vars));
    let _restore = Restore(previous);
    f()
}

/// Variable `name`.
pub(crate) fn var(name: &str) -> Option<String> {
    OVERRIDE.with(|cell| match &*cell.borrow() {
        Some(vars) => vars.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()),
        None => std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
    })
}

/// Every variable.
pub(crate) fn vars() -> Vec<(String, String)> {
    OVERRIDE.with(|cell| match &*cell.borrow() {
        Some(vars) => vars.clone(),
        None => std::env::vars_os()
            .map(|(n, v)| {
                (
                    n.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect(),
    })
}

/// The time zone local times are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Zone {
    /// The system's (the process's `TZ`, which chrono reads itself).
    System,
    Fixed(FixedOffset),
}

/// [`Zone`] from `TZ` when it differs from the process's: UTC (`UTC`, `GMT`, `UTC0`,
/// `Etc/UTC`, empty) or a POSIX fixed offset (`UTC-3` is three hours east). A named zone
/// (`Europe/Berlin`) needs a time zone database this crate does not carry: an error.
pub(crate) fn zone() -> Result<Zone, UtilError> {
    let tz = var("TZ");
    if tz == std::env::var_os("TZ").map(|v| v.to_string_lossy().into_owned()) {
        return Ok(Zone::System);
    }
    let Some(tz) = tz else {
        return Ok(Zone::System);
    };
    let tz = tz.strip_prefix(':').unwrap_or(&tz);
    if matches!(
        tz,
        "" | "UTC" | "GMT" | "UTC0" | "GMT0" | "Etc/UTC" | "Etc/GMT" | "Z"
    ) {
        return Ok(Zone::Fixed(Utc.fix()));
    }
    posix_offset(tz).map(Zone::Fixed).ok_or_else(|| {
        UtilError::failed(format!(
            "TZ '{tz}': only UTC and fixed offsets (UTC-3, GMT+5:30) are supported here"
        ))
    })
}

/// `NAME[+|-]hh[:mm]` with a three-or-more-letter name and no DST rule: POSIX counts west.
fn posix_offset(tz: &str) -> Option<FixedOffset> {
    let split = tz.find(|c: char| c == '+' || c == '-' || c.is_ascii_digit())?;
    let (name, offset) = tz.split_at(split);
    if name.len() < 3 || !name.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let (sign, digits) = match offset.as_bytes().first()? {
        b'-' => (1, &offset[1..]),
        b'+' => (-1, &offset[1..]),
        _ => (-1, offset),
    };
    let (hours, minutes) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None => (digits.parse::<i32>().ok()?, 0),
    };
    if hours > 24 || minutes > 59 {
        return None;
    }
    FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60))
}

#[cfg(test)]
#[path = "environ_tests.rs"]
mod environ_tests;

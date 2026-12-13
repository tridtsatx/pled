//! The counter line appended to a tool result (spec §3):
//! `[pled #c17] ctx 84K/1M · cache 96% · $1.42 · cut@c09: 31K rewrite, pays off after ~9 calls`.
//! Written once with the result and never edited (the history stays append-only); the
//! last field only while marks are pending. Model-facing, so English and capped.

use std::fmt::Write as _;

use super::handles::TAG_PREFIX;

/// Longest counter line, in characters.
pub(crate) const MAX_LINE_CHARS: usize = 160;

/// The next cut the pending marks would make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PendingCut {
    /// Handle of the earliest marked result.
    pub handle: u32,
    pub rewrite: u32,
    /// Calls after which it pays off; `None` when not in sight.
    pub pays_after: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Counter {
    pub handle: u32,
    pub context: u32,
    pub window: u32,
    pub hit_pct: Option<u8>,
    pub cost_usd: Option<f64>,
    pub pending: Option<PendingCut>,
}

/// `84K`, `1M`, `1.5M`.
pub(crate) fn short(tokens: u32) -> String {
    if tokens >= 1_000_000 {
        let m = format!("{:.1}", f64::from(tokens) / 1_000_000.0);
        format!("{}M", m.trim_end_matches(".0"))
    } else if tokens >= 1_000 {
        format!("{}K", (tokens + 500) / 1_000)
    } else {
        tokens.to_string()
    }
}

/// The handle tag alone (`[pled #c17]`), for a profile without the counter.
pub(crate) fn tag(handle: u32) -> String {
    format!("{TAG_PREFIX}{handle}]")
}

pub(crate) fn line(counter: &Counter) -> String {
    let mut out = format!(
        "{} ctx {}/{}",
        tag(counter.handle),
        short(counter.context),
        short(counter.window)
    );
    if let Some(pct) = counter.hit_pct {
        let _ = write!(out, " · cache {pct}%");
    }
    if let Some(usd) = counter.cost_usd {
        let _ = write!(out, " · ${usd:.2}");
    }
    if let Some(cut) = counter.pending {
        let _ = write!(
            out,
            " · cut@c{:02}: {} rewrite, ",
            cut.handle,
            short(cut.rewrite)
        );
        match cut.pays_after {
            Some(n) => {
                let _ = write!(out, "pays off after ~{n} calls");
            }
            None => out.push_str("does not pay off yet"),
        }
    }
    if out.chars().count() > MAX_LINE_CHARS {
        out = out.chars().take(MAX_LINE_CHARS).collect();
    }
    out
}

#[cfg(test)]
#[path = "counter_tests.rs"]
mod counter_tests;

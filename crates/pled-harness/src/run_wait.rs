//! `pled run`'s notice for a provider wait (`Event::ProviderWait`), printed to
//! stderr as it starts so a long backoff or queue is never silent.

use pled_harness_i18n::t;
use pled_harness_types::ProviderWait;

#[cfg(test)]
#[path = "run_wait_tests.rs"]
mod run_wait_tests;

/// The stderr line for a wait that has just started, `now_ms` Unix milliseconds
/// (the retry's countdown is measured from it).
pub(super) fn wait_line(wait: &ProviderWait, now_ms: u64) -> String {
    match wait {
        ProviderWait::Retrying {
            attempt,
            max,
            until_ms,
            reason,
        } => t!(
            "cli-run-wait-retrying",
            seconds = until_ms.saturating_sub(now_ms).div_ceil(1000),
            attempt = *attempt,
            max = *max,
            reason = reason.as_str()
        ),
        ProviderWait::Queued => t!("cli-run-wait-queued"),
    }
}

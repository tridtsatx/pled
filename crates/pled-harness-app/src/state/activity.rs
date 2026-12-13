//! The main agent's current activity, independent of background work.

#[cfg(test)]
#[path = "activity_tests.rs"]
mod activity_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Thinking,
    Responding,
    /// A tool call is executing; the string is the tool's title.
    Tool(String),
    /// The provider is holding the request (retry backoff or a full queue).
    Waiting(crate::state::wait::PendingWait),
}

pub fn format_activity_secs(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else {
        pled_harness_types::time::format_duration_ms(secs * 1000)
    }
}

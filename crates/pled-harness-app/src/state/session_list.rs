//! Session list messages and search snippets.

use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{
    BulkSessionFailure, BulkSessionOp, SNIPPET_MATCH_END, SNIPPET_MATCH_START,
};

#[cfg(test)]
#[path = "session_list_tests.rs"]
mod session_list_tests;

/// One notice for a finished `BulkSessions`: how many went through and, when some
/// did not, the first reason. All refused reads as an error, a mix as a warning.
pub fn bulk_summary(
    op: BulkSessionOp,
    done: usize,
    failed: &[BulkSessionFailure],
) -> (ToastLevel, String) {
    let Some(first) = failed.first() else {
        let text = match op {
            BulkSessionOp::Archive => t!("app-sessions-bulk-archive-ok", done = done),
            BulkSessionOp::Delete => t!("app-sessions-bulk-delete-ok", done = done),
        };
        return (ToastLevel::Success, text);
    };
    let n = failed.len();
    if done == 0 {
        let text = match op {
            BulkSessionOp::Archive => {
                t!(
                    "app-sessions-bulk-archive-failed",
                    failed = n,
                    reason = &first.message
                )
            }
            BulkSessionOp::Delete => {
                t!(
                    "app-sessions-bulk-delete-failed",
                    failed = n,
                    reason = &first.message
                )
            }
        };
        return (ToastLevel::Error, text);
    }
    let text = match op {
        BulkSessionOp::Archive => t!(
            "app-sessions-bulk-archive-mixed",
            done = done,
            failed = n,
            reason = &first.message
        ),
        BulkSessionOp::Delete => t!(
            "app-sessions-bulk-delete-mixed",
            done = done,
            failed = n,
            reason = &first.message
        ),
    };
    (ToastLevel::Warn, text)
}

/// An excerpt without its match markers — the text shown, filtered and
/// fuzzy-matched.
pub fn plain_snippet(snippet: &str) -> String {
    snippet
        .chars()
        .filter(|c| *c != SNIPPET_MATCH_START && *c != SNIPPET_MATCH_END)
        .collect()
}

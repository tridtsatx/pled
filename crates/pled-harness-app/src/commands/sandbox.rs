//! `/sandbox`: fetch a fresh status, review a grant, approve, deny or revoke it.

use pled_harness_i18n::t;
use pled_harness_types::{Request, ToastLevel};

use crate::action::Action;
use crate::sandbox_view::status_lines;
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

pub fn run<T: TranscriptRender, D>(state: &mut ClientState<T, D>, arg: &str) -> Vec<Action> {
    let Some(status) = state
        .sandbox_status
        .as_deref()
        .filter(|_| !matches!(arg, "" | "status"))
    else {
        state.sandbox_status = None;
        state.push_notice(t!("sandbox-refreshing"));
        return vec![Action::Send(Request::SandboxStatus)];
    };
    let (command, token) = arg.split_once(' ').unwrap_or((arg, ""));
    match (command, token) {
        ("show", "") => state.push_notice(status_lines(status).join("\n")),
        ("approve", token) => match &status.pending_consent {
            Some(pending) if !token.is_empty() && token == pending.sha256 => {
                state.sandbox_dismissed = None;
                return vec![Action::Send(Request::SandboxApprove {
                    sha256: pending.sha256.clone(),
                })];
            }
            Some(_) => state.push_notice(status_lines(status).join("\n")),
            None => state.push_notice_with_level(ToastLevel::Warn, t!("sandbox-no-pending")),
        },
        ("deny", "") => match &status.pending_consent {
            Some(pending) => {
                state.sandbox_dismissed = Some(pending.sha256.clone());
                state.push_notice(t!("sandbox-denied"));
            }
            None => state.push_notice_with_level(ToastLevel::Warn, t!("sandbox-nothing-to-deny")),
        },
        ("revoke", "") if status.consent_approved => {
            return vec![Action::Send(Request::SandboxRevoke)];
        }
        ("revoke", "") => {
            state.push_notice_with_level(ToastLevel::Warn, t!("sandbox-nothing-to-revoke"))
        }
        _ => state.push_notice_with_level(ToastLevel::Warn, t!("sandbox-usage")),
    }
    vec![]
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;

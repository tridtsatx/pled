//! `/telemetry [on|off|status]`: the opt-in anonymous usage stats, in a terminal or the
//! GUI's prompt. The daemon answers with its status, which prints itself as a notice.

use pled_harness_i18n::t;
use pled_harness_types::{Request, TELEMETRY_BLURB, TelemetryStatus, ToastLevel};

use super::CommandEffect;
use crate::action::Action;
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

pub(super) fn run<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    arg: &str,
) -> Vec<CommandEffect> {
    let request = match arg.trim() {
        "" | "status" => Request::TelemetryStatus,
        "on" => Request::TelemetrySetEnabled { enabled: true },
        "off" => Request::TelemetrySetEnabled { enabled: false },
        _ => {
            state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-telemetry-usage"));
            return vec![];
        }
    };
    state.telemetry_announce = true;
    vec![CommandEffect::Action(Action::Send(request))]
}

/// What `/telemetry` prints for the daemon's `status`; `now` is Unix seconds.
pub fn status_text(status: &TelemetryStatus, now: u64) -> String {
    if !status.enabled {
        return format!("{}\n{TELEMETRY_BLURB}", t!("app-cmd-telemetry-off"));
    }
    let mut text = t!("app-cmd-telemetry-on");
    if let Some(id) = &status.id {
        text.push('\n');
        text.push_str(&t!("app-cmd-telemetry-id", id = id));
    }
    if let Some(url) = &status.page_url {
        text.push('\n');
        text.push_str(&t!("app-cmd-telemetry-page", url = url));
    }
    text.push('\n');
    text.push_str(&match status.last_sent {
        Some(at) => t!(
            "app-cmd-telemetry-last-sent",
            hours = now.saturating_sub(at) / 3600
        ),
        None => t!("app-cmd-telemetry-never-sent"),
    });
    text
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod telemetry_tests;

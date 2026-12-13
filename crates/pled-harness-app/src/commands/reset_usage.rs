//! `/reset-usage [confirm]`: the saved usage resets of the current model's ChatGPT
//! login. Alone it lists them and when the nearest expires; `confirm` spends one
//! (the soonest-expiring) and resets the usage window. The daemon answers, and the
//! answer prints itself as a notice (`crate::app::reply`).

use pled_harness_i18n::t;
use pled_harness_types::{
    RESET_CODE_ALREADY_REDEEMED, RESET_CODE_NO_CREDIT, RESET_CODE_NOTHING_TO_RESET,
    RESET_CODE_RESET, Request, ResetCredits, ResetRedeemed, ToastLevel,
};

use super::CommandEffect;
use crate::action::Action;
use crate::state::ClientState;
use crate::state::transcript::TranscriptRender;

#[cfg(test)]
#[path = "reset_usage_tests.rs"]
mod reset_usage_tests;

/// The daemon's codes for a spend refused because one is running, or because the
/// provider has no resets; repeated here so the client needs no daemon crate.
const CODE_IN_PROGRESS: &str = "reset_in_progress";
const CODE_UNSUPPORTED: &str = "unsupported";

pub(super) fn run<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    arg: &str,
) -> Vec<CommandEffect> {
    let confirm = match arg.trim() {
        "" | "status" => false,
        "confirm" | "yes" => true,
        _ => {
            state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-reset-usage-usage"));
            return vec![];
        }
    };
    let Some(provider) = state.model().map(|route| route.provider.clone()) else {
        state.push_notice_with_level(ToastLevel::Warn, t!("app-cmd-reset-usage-no-model"));
        return vec![];
    };
    let request = if confirm {
        Request::RedeemResetCredit { provider }
    } else {
        state.reset.announce = true;
        Request::ResetCredits { provider }
    };
    vec![CommandEffect::Action(Action::Send(request))]
}

/// `4h 20m`, `2d 4h`, `under a minute`: what is left of `secs`.
pub fn duration_text(secs: i64) -> String {
    let minutes = secs.max(0) / 60;
    let (hours, mins) = (minutes / 60, minutes % 60);
    if hours >= 48 {
        t!(
            "app-duration-days-hours",
            days = hours / 24,
            hours = hours % 24
        )
    } else if hours > 0 {
        t!("app-duration-hours-minutes", hours = hours, minutes = mins)
    } else if mins > 0 {
        t!("app-duration-minutes", minutes = mins)
    } else {
        t!("app-duration-under-a-minute")
    }
}

/// `expires in 4h 20m` for the soonest-expiring credit of `list`, `None` when none
/// has an expiry. `now` is Unix seconds.
pub fn nearest_expiry_text(list: &ResetCredits, now: i64) -> Option<String> {
    let at = list.nearest_expiry()?;
    Some(if at <= now {
        t!("app-reset-expired")
    } else {
        t!("app-reset-expires-in", left = duration_text(at - now))
    })
}

/// What `/reset-usage` prints for the daemon's list; `now` is Unix seconds.
pub fn credits_text(list: &ResetCredits, now: i64) -> (ToastLevel, String) {
    if !list.supported {
        return (
            ToastLevel::Info,
            t!("app-cmd-reset-usage-unsupported", provider = &list.provider),
        );
    }
    if list.available == 0 {
        return (ToastLevel::Info, t!("app-cmd-reset-usage-none"));
    }
    let text = match nearest_expiry_text(list, now) {
        Some(expiry) => t!(
            "app-cmd-reset-usage-list",
            count = list.available,
            expiry = expiry
        ),
        None => t!("app-cmd-reset-usage-list-no-expiry", count = list.available),
    };
    (ToastLevel::Info, text)
}

/// What a spend prints; `now` is Unix seconds.
pub fn redeemed_text(done: &ResetRedeemed, now: i64) -> (ToastLevel, String) {
    let level = if done.ok {
        ToastLevel::Success
    } else {
        ToastLevel::Warn
    };
    let text = match done.code.as_str() {
        RESET_CODE_RESET => t!("app-cmd-reset-usage-reset"),
        RESET_CODE_ALREADY_REDEEMED => t!("app-cmd-reset-usage-already"),
        RESET_CODE_NO_CREDIT => t!("app-cmd-reset-usage-no-credit"),
        RESET_CODE_NOTHING_TO_RESET => t!("app-cmd-reset-usage-nothing"),
        CODE_IN_PROGRESS => t!("app-cmd-reset-usage-busy"),
        CODE_UNSUPPORTED => t!("app-cmd-reset-usage-unsupported", provider = &done.provider),
        other => t!("app-cmd-reset-usage-failed", code = other),
    };
    // After a spend the remaining credits are worth a line; after a refusal they
    // are what they were.
    let rest = done
        .credits
        .as_ref()
        .filter(|list| list.supported && done.ok)
        .map(|list| credits_text(list, now).1);
    match rest {
        Some(rest) => (level, format!("{text} {rest}")),
        None => (level, text),
    }
}

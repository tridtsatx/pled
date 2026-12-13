//! Settings › Remote: what the page says about the link, the offer and the devices.
//! Pure functions of the daemon's [`RemoteStatus`] and the clock, so they are tested
//! without a window.

use pled_harness_i18n::t;
use pled_harness_types::{PairReadiness, RemoteLinkState, RemotePairing, RemoteStatus};

/// One line for the relay link.
pub fn link_line(status: &RemoteStatus) -> String {
    match status.link {
        RemoteLinkState::Off if status.enabled => t!("settings-remote-link-starting"),
        RemoteLinkState::Off => t!("settings-remote-link-off"),
        RemoteLinkState::Connecting => t!("settings-remote-connecting"),
        RemoteLinkState::Connected => t!("settings-remote-link-connected"),
        RemoteLinkState::Retrying => match &status.detail {
            Some(detail) => t!("settings-remote-link-retrying-detail", detail = detail),
            None => t!("settings-remote-link-retrying"),
        },
    }
}

/// How the page describes a state it has not heard from the daemon yet (translated).
pub fn not_loaded() -> String {
    t!("settings-remote-not-loaded")
}

/// Whether the offer is still worth showing: the daemon has not closed it and the clock
/// has not passed its expiry.
pub fn offer_open<'a>(
    pairing: Option<&'a RemotePairing>,
    status: Option<&RemoteStatus>,
    now: i64,
) -> Option<&'a RemotePairing> {
    let offer = pairing?;
    let closed = status.is_some_and(|status| status.pairing_expires_at.is_none());
    (!closed && now < offer.expires_at).then_some(offer)
}

/// `Expires in 9 min` / `Expires in 40 s`.
pub fn expiry_line(expires_at: i64, now: i64) -> String {
    let left = (expires_at - now).max(0);
    if left >= 60 {
        t!("settings-remote-expires-minutes", count = (left + 59) / 60)
    } else {
        t!("settings-remote-expires-seconds", count = left)
    }
}

/// `just now`, `5 min ago`, `3 h ago`, `2 d ago`.
pub fn ago(then: i64, now: i64) -> String {
    let secs = (now - then).max(0);
    match secs {
        0..=59 => t!("common-ago-now"),
        60..=3599 => t!("common-ago-minutes", count = secs / 60),
        3600..=86_399 => t!("common-ago-hours", count = secs / 3600),
        _ => t!("common-ago-days", count = secs / 86_400),
    }
}

/// The detail line of a device row.
pub fn device_detail(connected: bool, paired_at: i64, last_seen: Option<i64>, now: i64) -> String {
    let paired = ago(paired_at, now);
    match (connected, last_seen) {
        (true, _) => t!("settings-remote-device-connected", paired = paired),
        (false, Some(at)) => t!(
            "settings-remote-device-seen",
            paired = paired,
            seen = ago(at, now)
        ),
        (false, None) => t!("settings-remote-device-never", paired = paired),
    }
}

/// How the "Pair a device" button looks and answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairButton {
    /// The daemon has not told its state yet: nothing to act on.
    Waiting,
    /// A pairing was asked for and waits for the relay link: the button is spent.
    Connecting,
    /// Press it: with Remote control off it turns it on first.
    Ready,
}

pub fn pair_button(status: Option<&RemoteStatus>, waiting_for_link: bool) -> PairButton {
    match (status, waiting_for_link) {
        (None, _) => PairButton::Waiting,
        (Some(_), true) => PairButton::Connecting,
        (Some(_), false) => PairButton::Ready,
    }
}

/// What a pairing that waits for the relay does with the state the daemon reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairStep {
    /// Keep waiting: the switch has not taken effect or the link is still coming up.
    Wait,
    /// The link is up: open the offer.
    Start,
    /// The relay cannot be reached: stop waiting and say so.
    Fail(String),
    /// Remote control was switched off meanwhile: forget the request.
    Abandon,
}

/// `switch_on` is the window's own setting (written the moment the button is pressed),
/// `status` the daemon's last report, which lags behind it.
pub fn pair_step(switch_on: bool, status: &RemoteStatus) -> PairStep {
    if !switch_on {
        return PairStep::Abandon;
    }
    match status.pair_readiness() {
        PairReadiness::Ready => PairStep::Start,
        PairReadiness::Off | PairReadiness::Connecting => PairStep::Wait,
        PairReadiness::Unreachable => PairStep::Fail(match &status.detail {
            Some(detail) => t!("settings-remote-pair-unreachable-detail", detail = detail),
            None => t!("settings-remote-pair-unreachable"),
        }),
    }
}

/// The line under the button: what pairing is doing or how it works.
pub fn pair_hint(enabled: bool, waiting_for_link: bool) -> String {
    match (waiting_for_link, enabled) {
        (true, _) => t!("settings-remote-connecting"),
        (false, true) => t!("settings-remote-pair-hint-enabled"),
        (false, false) => t!("settings-remote-pair-hint-disabled"),
    }
}

#[cfg(test)]
#[path = "settings_remote_logic_tests.rs"]
mod settings_remote_logic_tests;

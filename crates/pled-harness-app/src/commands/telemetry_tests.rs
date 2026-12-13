use pled_harness_types::{Config, Request, TelemetryStatus};

use super::status_text;
use crate::action::Action;
use crate::commands::{CommandEffect, execute};
use crate::state::ClientState;

fn sent(effects: Vec<CommandEffect>) -> Vec<Request> {
    effects
        .into_iter()
        .filter_map(|e| match e {
            CommandEffect::Action(Action::Send(request)) => Some(request),
            _ => None,
        })
        .collect()
}

#[test]
fn the_command_asks_the_daemon_and_announces_the_answer() {
    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    assert_eq!(
        sent(execute(&mut state, "/telemetry")),
        [Request::TelemetryStatus]
    );
    assert!(state.telemetry_announce);
    assert_eq!(
        sent(execute(&mut state, "/telemetry on")),
        [Request::TelemetrySetEnabled { enabled: true }]
    );
    assert_eq!(
        sent(execute(&mut state, "/telemetry off")),
        [Request::TelemetrySetEnabled { enabled: false }]
    );
}

#[test]
fn an_unknown_argument_prints_usage_and_sends_nothing() {
    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    assert!(sent(execute(&mut state, "/telemetry maybe")).is_empty());
    assert!(!state.telemetry_announce);
}

#[test]
fn the_status_text_says_on_or_off_and_shows_the_page() {
    let off = status_text(&TelemetryStatus::default(), 0);
    assert!(off.contains("off") && off.contains("/telemetry on"));
    let on = status_text(
        &TelemetryStatus {
            enabled: true,
            id: Some("abc".into()),
            page_url: Some("https://x/telemetry/abc".into()),
            last_sent: Some(1_000),
        },
        1_000 + 5 * 3600,
    );
    assert!(on.contains("are on") && on.contains("Your id: abc"));
    assert!(on.contains("https://x/telemetry/abc") && on.contains("5 h ago"));
}

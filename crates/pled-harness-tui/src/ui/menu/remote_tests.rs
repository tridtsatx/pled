use std::path::PathBuf;

use pled_harness_types::{Config, RemoteDeviceInfo, RemoteLinkState, RemoteStatus};

use super::*;
use crate::state::{Focus, Overlay};

fn state() -> AppState {
    let mut s = AppState::new(Config::default(), "0.1.0".into(), 120, 34);
    s.cwd = PathBuf::from("/repo");
    s
}

fn status(link: RemoteLinkState, devices: Vec<RemoteDeviceInfo>) -> RemoteStatus {
    RemoteStatus {
        enabled: true,
        link,
        relay_url: "wss://relay.example/v1/relay".into(),
        room_id: None,
        detail: None,
        devices,
        pairing_expires_at: None,
    }
}

fn device(id: &str, connected: bool) -> RemoteDeviceInfo {
    RemoteDeviceInfo {
        id: id.into(),
        name: format!("phone {id}"),
        public_key: "key".into(),
        paired_at: 0,
        last_seen: None,
        connected,
    }
}

#[test]
fn the_view_waits_for_the_daemon_then_lists_link_and_devices() {
    let mut state = state();
    let view = super::view(&state, &MenuUiState::default());
    assert!(view.status.is_some(), "nothing known yet: loading");

    state.core.remote_status = Some(Box::new(status(
        RemoteLinkState::Connected,
        vec![device("a", true)],
    )));
    let view = super::view(&state, &MenuUiState::default());
    assert!(view.status.is_none());
    let ids: Vec<&str> = view
        .rows
        .iter()
        .filter_map(|r| r.id())
        .map(RowId::as_str)
        .collect();
    assert!(ids.contains(&"pair"));
    assert!(ids.contains(&"device:a"));
}

#[test]
fn an_off_switch_is_said_in_the_status_line() {
    let mut state = state();
    state.core.remote_status = Some(Box::new(RemoteStatus {
        enabled: false,
        ..status(RemoteLinkState::Off, Vec::new())
    }));
    let view = super::view(&state, &MenuUiState::default());
    assert_eq!(
        view.status.map(|s| s.kind),
        Some(crate::ui::menu::StatusKind::Info)
    );
}

#[test]
fn pairing_goes_through_the_wait_the_remote_command_uses() {
    let mut state = state();
    let mut stack = MenuStack::root(MenuId::Remote);
    let mut ui = MenuUiState::default();
    // No status yet: the first request is for it.
    let actions = super::on_row(&mut state, &mut stack, &mut ui, &RowId::new(PAIR_ROW));
    assert_eq!(actions, vec![Action::Send(Request::RemoteStatus)]);
    assert_eq!(
        state.core.remote_pair,
        pled_harness_app::state::PairWait::Asked
    );
    // The link is up: the offer is asked for.
    state.core.remote_status = Some(Box::new(status(RemoteLinkState::Connected, Vec::new())));
    let actions = super::on_row(&mut state, &mut stack, &mut ui, &RowId::new(PAIR_ROW));
    assert_eq!(actions, vec![Action::Send(Request::RemoteStartPairing)]);
}

#[test]
fn a_device_revocation_arms_then_sends() {
    let mut state = state();
    let mut stack = MenuStack::root(MenuId::Remote);
    let mut ui = MenuUiState::default();
    let row = RowId::new("device:abc");
    assert!(super::on_row(&mut state, &mut stack, &mut ui, &row).is_empty());
    assert_eq!(ui.confirm_revoke.as_deref(), Some("abc"));
    assert_eq!(
        super::on_row(&mut state, &mut stack, &mut ui, &row),
        vec![Action::Send(Request::RemoteRevokeDevice {
            device: "abc".into()
        })]
    );
    assert!(ui.confirm_revoke.is_none());
}

#[test]
fn opening_asks_for_the_status() {
    let mut state = state();
    state.focus = Focus::Overlay(Overlay::Menu {
        stack: MenuStack::root(MenuId::Remote),
        ui: MenuUiState::default(),
    });
    assert_eq!(
        super::on_open(&mut state),
        vec![Action::Send(Request::RemoteStatus)]
    );
}

//! The `Remote` level: this daemon's remote control as the terminal shows it (§4.1) —
//! the relay link, the open pairing offer with its code, and the paired devices.
//!
//! `enter` on the `pair` row runs the same pairing as `/remote` (`RemoteStatus`, then
//! `RemoteStartPairing` once the relay is up); the offer's code then prints in the
//! transcript and sits here until a device uses it or it expires. `enter` on a device row
//! arms its revocation, a second `enter` sends it.
//!
//! Everything is the daemon's answer (`state.core.remote_status`, `remote_pairing`): the
//! level draws what the last reply said and asks again on open, never polling.

use pled_harness_i18n::t;
use pled_harness_types::{RemoteDeviceInfo, RemoteLinkState, RemoteStatus, Request};

use crate::keys::Action;
use crate::state::AppState;

use super::model::{Detail, DetailLine, Mark, MenuRow, RowId};
use super::stack::MenuStack;
use super::view::{EmptyState, MenuId, MenuUiState, MenuView, StatusLine};

#[cfg(test)]
#[path = "remote_tests.rs"]
mod remote_tests;

const PAIR_ROW: &str = "pair";

/// The view — rebuilt per frame from the daemon's last status and offer.
pub fn view(state: &AppState, ui: &MenuUiState) -> MenuView {
    let mut view = MenuView::new(MenuId::Remote);
    let status = state.core.remote_status.as_deref();
    view.status = match status {
        None => Some(StatusLine::loading()),
        Some(status) if !status.enabled => Some(StatusLine::info(t!("tui-menu-remote-enable"))),
        Some(_) => None,
    };
    let mut rows = Vec::new();
    if let Some(offer) = state.core.remote_pairing.as_deref() {
        rows.push(MenuRow::section(t!("tui-menu-remote-offer-title")));
        rows.push(MenuRow::Item {
            id: RowId::new("offer"),
            mark: Mark::Pending,
            label: offer.code.clone(),
            right: None,
            detail: Detail {
                title: t!("tui-menu-remote-offer-title"),
                lines: vec![DetailLine::Text(t!("tui-menu-remote-offer-hint"))],
                ..Detail::default()
            },
        });
        rows.push(MenuRow::Item {
            id: RowId::new("offer-wait"),
            mark: Mark::None,
            label: t!("tui-menu-remote-offer-wait"),
            right: None,
            detail: Detail::default(),
        });
    }
    if let Some(status) = status {
        rows.push(pair_row(status));
        rows.push(MenuRow::section(t!("tui-menu-remote-devices")));
        if status.devices.is_empty() {
            rows.push(MenuRow::Item {
                id: RowId::new("no-devices"),
                mark: Mark::None,
                label: t!("tui-menu-remote-devices-empty"),
                right: None,
                detail: Detail::default(),
            });
        }
        for device in &status.devices {
            rows.push(device_row(device, ui));
        }
    }
    view.rows = rows;
    view.empty = EmptyState::new(
        t!("tui-menu-remote-status-unloaded"),
        t!("tui-menu-remote-host-hint"),
    );
    view
}

fn pair_row(status: &RemoteStatus) -> MenuRow {
    let link = match status.link {
        RemoteLinkState::Off if status.enabled => t!("tui-menu-remote-link-connecting"),
        RemoteLinkState::Off => t!("tui-menu-remote-link-off"),
        RemoteLinkState::Connecting => t!("tui-menu-remote-link-connecting"),
        RemoteLinkState::Connected => t!("tui-menu-remote-link-connected"),
        RemoteLinkState::Retrying => t!("tui-menu-remote-link-retrying"),
    };
    let mark = match status.link {
        RemoteLinkState::Connected => Mark::Ok,
        RemoteLinkState::Retrying => Mark::Fail,
        RemoteLinkState::Off | RemoteLinkState::Connecting => Mark::Pending,
    };
    MenuRow::Item {
        id: RowId::new(PAIR_ROW),
        mark,
        label: t!("tui-menu-remote-action-pair"),
        right: Some(link),
        detail: Detail {
            title: t!("tui-menu-remote-action-pair"),
            lines: vec![DetailLine::Text(t!("tui-menu-remote-host-hint"))],
            ..Detail::default()
        },
    }
}

fn device_row(device: &RemoteDeviceInfo, ui: &MenuUiState) -> MenuRow {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        });
    let (mark, tail) = if device.connected {
        (Mark::Active, Some(t!("tui-menu-remote-device-connected")))
    } else if let Some(seen) = device.last_seen {
        (
            Mark::Idle,
            Some(t!("tui-menu-remote-device-seen", ago = ago(seen, now))),
        )
    } else {
        (Mark::Idle, None)
    };
    let armed = ui.confirm_revoke.as_deref() == Some(device.id.as_str());
    let id = RowId::new(format!("device:{}", device.id));
    MenuRow::Item {
        id,
        mark,
        label: device.name.clone(),
        right: tail,
        detail: Detail {
            title: device.name.clone(),
            lines: vec![if armed {
                DetailLine::Text(t!("tui-menu-remote-confirm-revoke", name = &device.name))
            } else {
                DetailLine::Text(t!("tui-menu-remote-device-revoke"))
            }],
            ..Detail::default()
        },
    }
}

/// `just now`, `5 min ago`, `3 h ago`, `2 d ago` from unix seconds.
fn ago(then: i64, now: i64) -> String {
    let secs = (now - then).max(0);
    let mins = secs / 60;
    if mins < 1 {
        t!("tui-age-just-now")
    } else if mins < 60 {
        t!("tui-age-minutes", count = mins)
    } else if mins < 60 * 24 {
        t!("tui-age-hours", count = mins / 60)
    } else {
        t!("tui-age-days", count = mins / (60 * 24))
    }
}

/// Refresh-on-open: the daemon's status (the offer comes with it).
pub fn on_open(state: &mut AppState) -> Vec<Action> {
    state.core.remote_announce = false;
    vec![Action::Send(Request::RemoteStatus)]
}

/// `enter` on a row: the pair row starts pairing like `/remote`; a device row arms its
/// revocation, a second press sends it.
pub fn on_row(
    state: &mut AppState,
    _stack: &mut MenuStack,
    ui: &mut MenuUiState,
    row: &RowId,
) -> Vec<Action> {
    let id = row.as_str();
    if id == PAIR_ROW {
        state.core.remote_pair = pled_harness_app::state::PairWait::Asked;
        return state
            .core
            .drive_remote_pairing()
            .into_iter()
            .map(Action::Send)
            .collect();
    }
    let Some(device_id) = id.strip_prefix("device:") else {
        return vec![];
    };
    if ui.confirm_revoke.as_deref() == Some(device_id) {
        ui.confirm_revoke = None;
        return vec![Action::Send(Request::RemoteRevokeDevice {
            device: device_id.to_owned(),
        })];
    }
    ui.confirm_revoke = Some(device_id.to_owned());
    vec![]
}

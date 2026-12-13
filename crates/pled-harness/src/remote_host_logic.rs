//! `pled remote pair|devices|revoke`: what the commands print and decide, as pure
//! functions of the daemon's [`RemoteStatus`], the clock and the terminal, so they are
//! tested without a daemon.

use anyhow::{anyhow, bail};
use pled_harness_app::qr::{QUIET_ZONE, QrMatrix};
use pled_harness_i18n::t;
use pled_harness_types::{RemoteDeviceInfo, RemotePairing, RemoteStatus};

/// Whether the QR code of an offer can be drawn where the command prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrFit {
    /// A terminal wide enough for the code and its quiet zone.
    Fits,
    /// A terminal, but `have` columns are fewer than the `need` the code takes.
    TooNarrow { need: usize, have: usize },
    /// Output goes to a pipe or a file (or the terminal's size is unknown): code only.
    NoTerminal,
}

/// Columns a code of `modules` per side takes: one per module, plus the quiet zone twice.
pub fn qr_columns(modules: usize) -> usize {
    modules + 2 * QUIET_ZONE
}

/// Decides how an offer of `modules` per side is shown on a terminal of `columns`
/// (`None`: stdout is not a terminal, or its size is unknown). `NO_COLOR` does not
/// matter: the half blocks are drawn without any color code.
pub fn qr_fit(modules: usize, columns: Option<usize>) -> QrFit {
    let need = qr_columns(modules);
    match columns {
        None => QrFit::NoTerminal,
        Some(have) if have >= need => QrFit::Fits,
        Some(have) => QrFit::TooNarrow { need, have },
    }
}

/// `10 min`, `45 s`: how long an offer stays valid.
pub fn expiry_text(expires_at: i64, now: i64) -> String {
    let left = (expires_at - now).max(0);
    if left >= 60 {
        t!("cli-remote-expiry-minutes", count = (left + 59) / 60)
    } else {
        t!("cli-remote-expiry-seconds", count = left)
    }
}

/// Everything `pled remote pair` prints for an open offer: the QR code when it fits
/// (else why not), the code, the expiry and what the command waits for.
pub fn offer_text(offer: &RemotePairing, columns: Option<usize>, now: i64) -> String {
    let mut text = String::new();
    if let Some(qr) = QrMatrix::encode(&offer.code) {
        match qr_fit(qr.size(), columns) {
            QrFit::Fits => {
                text.push_str(&t!("cli-remote-scan-qr"));
                text.push_str("\n\n");
                for line in qr.half_block_lines() {
                    text.push_str(&line);
                    text.push('\n');
                }
                text.push('\n');
            }
            QrFit::TooNarrow { need, have } => {
                text.push_str(&t!("cli-remote-qr-too-narrow", have = have, need = need));
                text.push_str("\n\n");
            }
            QrFit::NoTerminal => {}
        }
    }
    text.push_str(&t!("cli-remote-pairing-code"));
    text.push('\n');
    text.push_str(&offer.code);
    text.push_str("\n\n");
    text.push_str(&t!(
        "cli-remote-offer-valid",
        expiry = expiry_text(offer.expires_at, now)
    ));
    text.push('\n');
    text.push_str(&t!("cli-remote-offer-waiting"));
    text.push('\n');
    text
}

/// The device that paired after `before` was taken: one in `status` whose id is new.
pub fn new_device<'a>(before: &[String], status: &'a RemoteStatus) -> Option<&'a RemoteDeviceInfo> {
    status
        .devices
        .iter()
        .find(|device| !before.contains(&device.id))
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

/// `pled remote devices`: one line per paired device.
pub fn devices_text(devices: &[RemoteDeviceInfo], now: i64) -> String {
    if devices.is_empty() {
        let mut text = t!("cli-remote-devices-none");
        text.push('\n');
        return text;
    }
    let name_width = devices
        .iter()
        .map(|device| device.name.chars().count())
        .max()
        .unwrap_or(0)
        .max(4);
    let mut text = format!(
        "{:<16}  {:<name_width$}  {:<12}  {}\n",
        t!("cli-remote-devices-col-id"),
        t!("cli-remote-devices-col-name"),
        t!("cli-remote-devices-col-paired"),
        t!("cli-remote-devices-col-state")
    );
    for device in devices {
        let state = match (device.connected, device.last_seen) {
            (true, _) => t!("cli-remote-device-connected"),
            (false, Some(at)) => t!("cli-remote-device-last-seen", ago = ago(at, now)),
            (false, None) => t!("cli-remote-device-never-connected"),
        };
        text.push_str(&format!(
            "{:<16}  {:<name_width$}  {:<12}  {state}\n",
            device.id,
            device.name,
            ago(device.paired_at, now)
        ));
    }
    text
}

/// The device a user means by `query`: an id, a unique id prefix, or a name (ignoring case).
pub fn resolve_device<'a>(
    devices: &'a [RemoteDeviceInfo],
    query: &str,
) -> anyhow::Result<&'a RemoteDeviceInfo> {
    let query = query.trim();
    if query.is_empty() {
        bail!("{}", t!("cli-remote-name-a-device"));
    }
    if let Some(exact) = devices.iter().find(|device| device.id == query) {
        return Ok(exact);
    }
    let named: Vec<_> = devices
        .iter()
        .filter(|device| device.name.eq_ignore_ascii_case(query))
        .collect();
    let candidates = if named.is_empty() {
        devices
            .iter()
            .filter(|device| device.id.starts_with(query))
            .collect()
    } else {
        named
    };
    match candidates.as_slice() {
        [] => Err(anyhow!(
            "{}",
            t!("cli-remote-no-device-match", query = query)
        )),
        [one] => Ok(one),
        many => {
            let ids: Vec<_> = many.iter().map(|device| device.id.as_str()).collect();
            Err(anyhow!(
                "{}",
                t!(
                    "cli-remote-device-ambiguous",
                    query = query,
                    count = many.len(),
                    ids = ids.join(", ")
                )
            ))
        }
    }
}

#[cfg(test)]
#[path = "remote_host_logic_tests.rs"]
mod remote_host_logic_tests;

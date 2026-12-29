//! A daemon started by an older build (spec §1): on connect and on reconnect the
//! client replaces it with this build's daemon when it is idle, and leaves it
//! running when it is busy. Only an *older* daemon is replaced — a client of an
//! older version never kills the daemon of a newer one, so two versions in use
//! at once cannot take turns restarting each other. Builds of one version (the
//! `+8e7dc6b` in `1.1.0+8e7dc6b`) have no order: another build is replaced
//! when idle, so a dev build's client gets its own daemon.

use std::path::Path;

use pled_harness_types::PROTOCOL_VERSION;

use crate::daemon_ctl::{self, IdleStop};
use crate::{ClientError, ClientOptions};

#[cfg(test)]
#[path = "daemon_version_tests.rs"]
mod daemon_version_tests;

/// What connect did about a daemon of another build; carried on
/// `ClientEvent::Connected` (and on `ClientError::OutdatedDaemonBusy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonVersionChange {
    pub daemon_version: String,
    pub daemon_protocol: u32,
    pub client_version: String,
    pub client_protocol: u32,
    pub outcome: DaemonOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaemonOutcome {
    /// It was idle: stopped, and this build's daemon now serves the socket.
    Restarted,
    /// It had running work: left alone; this client talks to it as it is.
    KeptBusy,
}

impl DaemonVersionChange {
    /// `0.4.1 → 0.5.0 · protocol 13 → 14`.
    pub fn versions(&self) -> String {
        format!(
            "{} → {} · protocol {} → {}",
            self.daemon_version, self.client_version, self.daemon_protocol, self.client_protocol
        )
    }
}

impl std::fmt::Display for DaemonVersionChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let versions = self.versions();
        match self.outcome {
            DaemonOutcome::Restarted => {
                write!(
                    f,
                    "daemon was running an older build ({versions}); restarted it"
                )
            }
            DaemonOutcome::KeptBusy => write!(
                f,
                "daemon is running an older build ({versions}) and is busy, so it was left \
                 running; run `pled daemon stop` once it is idle"
            ),
        }
    }
}

/// What the client saw in the daemon's answer to `Hello`.
pub(crate) enum Seen {
    /// Same protocol, this app version.
    SameProtocol(String),
    /// The daemon speaks another protocol (it refused our `Hello`).
    OtherProtocol(u32),
}

/// Probes cut short by another client's replacement before a connect gives up
/// reconciling and takes whatever daemon it reaches.
const MAX_VANISHED: u32 = 2;

/// The bounds of one connect (or one reconnect cycle) around [`reconcile`]: one
/// replacement or kept-busy verdict, and at most [`MAX_VANISHED`] lost races.
#[derive(Debug, Default)]
pub(crate) struct VersionCheck {
    /// The verdict for `ClientEvent::Connected`.
    pub(crate) change: Option<DaemonVersionChange>,
    vanished: u32,
}

impl VersionCheck {
    /// For a transport that is not the local daemon (a remote link): there is no daemon
    /// to replace, so there is nothing to reconcile.
    pub(crate) fn unmanaged() -> Self {
        Self {
            change: None,
            vanished: MAX_VANISHED,
        }
    }

    /// Nothing more to reconcile: a verdict exists, or the races ran out.
    pub(crate) fn settled(&self) -> bool {
        self.change.is_some() || self.vanished >= MAX_VANISHED
    }

    pub(crate) fn keep(&mut self, change: Option<DaemonVersionChange>) {
        if change.is_some() {
            self.change = change;
        }
    }

    pub(crate) fn reconnect(&mut self, change: Option<DaemonVersionChange>) {
        match change {
            Some(change) => self.change = Some(change),
            None => self.vanished += 1,
        }
    }
}

/// What [`reconcile`] decided.
#[derive(Debug)]
pub(crate) enum Reconciled {
    /// Keep the connection that said `Hello` (same protocol only). `Some` when
    /// the daemon is older but busy ([`DaemonOutcome::KeptBusy`]).
    Keep(Option<DaemonVersionChange>),
    /// Connect again. `Some(Restarted)`: this client stopped the old daemon and
    /// spawned its own. `None`: the daemon went away while it was being asked
    /// (another client got there first), so the next handshake finds that
    /// client's daemon or spawns one; bounded by the caller.
    Reconnect(Option<DaemonVersionChange>),
}

/// Decide about the daemon behind `socket`.
///
/// `Err`: no usable daemon — another protocol that cannot be replaced
/// ([`ClientError::Protocol`], [`ClientError::OutdatedDaemonBusy`]) or a failed
/// respawn.
pub(crate) async fn reconcile(
    opts: &ClientOptions,
    socket: &Path,
    seen: Seen,
) -> Result<Reconciled, ClientError> {
    let (daemon_version, daemon_protocol) = match seen {
        Seen::SameProtocol(version) => (Some(version), PROTOCOL_VERSION),
        Seen::OtherProtocol(protocol) => (None, protocol),
    };
    let same_protocol = daemon_protocol == PROTOCOL_VERSION;
    let protocol_error = ClientError::Protocol {
        daemon: daemon_protocol,
        client: PROTOCOL_VERSION,
    };
    let mut should_replace = match &daemon_version {
        Some(version) => {
            version != &opts.app_version
                && (is_older(version, &opts.app_version)
                    || is_channel_switch(version, &opts.app_version))
        }
        None => daemon_protocol < PROTOCOL_VERSION,
    };
    // On a higher-protocol running daemon (e.g. rolling back from nightly v40 to stable v39),
    // inspect the running daemon's version string and allow replacing it when idle if it is a
    // channel switch (nightly <-> stable) or matches an explicit update-pending.json marker.
    if !should_replace
        && !same_protocol
        && opts.spawn_daemon
        && opts.replace_outdated_daemon
        && let Ok(status) = daemon_ctl::probe_status(socket, &opts.app_version).await
    {
        should_replace = is_channel_switch(&status.version, &opts.app_version)
            || pending_update_matches(opts, &opts.app_version);
    }
    if !should_replace || !opts.spawn_daemon || !opts.replace_outdated_daemon {
        if let Some(version) = &daemon_version
            && version != &opts.app_version
        {
            log::warn!(
                "daemon version {version} differs from client {}; keeping it",
                opts.app_version
            );
        }
        return if same_protocol {
            Ok(Reconciled::Keep(None))
        } else {
            Err(protocol_error)
        };
    }

    let found = match daemon_ctl::stop_if_idle(socket, &opts.app_version).await {
        Ok(found) => found,
        // It answered but could not say: treated as busy, never killed blindly.
        Err(error) => {
            log::warn!("could not ask the older daemon whether it is idle: {error}");
            return if same_protocol {
                Ok(Reconciled::Keep(Some(change(
                    opts,
                    daemon_version,
                    daemon_protocol,
                    DaemonOutcome::KeptBusy,
                ))))
            } else {
                Err(protocol_error)
            };
        }
    };
    match found {
        IdleStop::Stopped(status) => {
            log::info!(
                "stopped idle daemon pid {} of an older build ({}, protocol {}); spawning this build's",
                status.pid,
                status.version,
                status.protocol
            );
            daemon_ctl::spawn_and_wait(opts, socket).await?;
            clear_pending_update(opts);
            Ok(Reconciled::Reconnect(Some(change(
                opts,
                Some(status.version),
                status.protocol,
                DaemonOutcome::Restarted,
            ))))
        }
        IdleStop::Gone => Ok(Reconciled::Reconnect(None)),
        IdleStop::Busy(status) => {
            let kept = change(
                opts,
                Some(status.version),
                status.protocol,
                DaemonOutcome::KeptBusy,
            );
            log::warn!("{kept}");
            if same_protocol {
                Ok(Reconciled::Keep(Some(kept)))
            } else {
                Err(ClientError::OutdatedDaemonBusy(Box::new(kept)))
            }
        }
    }
}

fn change(
    opts: &ClientOptions,
    daemon_version: Option<String>,
    daemon_protocol: u32,
    outcome: DaemonOutcome,
) -> DaemonVersionChange {
    DaemonVersionChange {
        daemon_version: daemon_version.unwrap_or_else(|| "?".into()),
        daemon_protocol,
        client_version: opts.app_version.clone(),
        client_protocol: PROTOCOL_VERSION,
        outcome,
    }
}

/// Whether the daemon's build should give way to the client's: its numeric
/// `major.minor.patch…` prefix is lower, or the prefixes are equal and the
/// builds (the `+metadata`, `1.1.0+8e7dc6b`) differ — two dev builds share a
/// semver, and builds have no order, so another build counts as older. A
/// higher prefix is never older, and neither is an unknown order (either side
/// not starting with a number).
fn is_channel_switch(daemon: &str, client: &str) -> bool {
    daemon.contains("-nightly.") != client.contains("-nightly.")
}

fn pending_update_matches(opts: &ClientOptions, client_version: &str) -> bool {
    let path = opts.paths.state_dir.join("update-pending.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let Some(target) = val
        .get("target_version")
        .and_then(serde_json::Value::as_str)
    else {
        return false;
    };
    let client_base = client_version.split('+').next().unwrap_or(client_version);
    target == client_version || target == client_base
}

fn clear_pending_update(opts: &ClientOptions) {
    let path = opts.paths.state_dir.join("update-pending.json");
    let _ = std::fs::remove_file(path);
}

fn is_older(daemon: &str, client: &str) -> bool {
    if daemon.contains("-nightly.") && client.contains("-nightly.") {
        let d_base = daemon.split('+').next().unwrap_or(daemon);
        let c_base = client.split('+').next().unwrap_or(client);
        return match (
            pled_harness_types::parse_nightly_version(d_base),
            pled_harness_types::parse_nightly_version(c_base),
        ) {
            (Some(dk), Some(ck)) if dk == ck => build_of(daemon) != build_of(client),
            (Some(dk), Some(ck)) => dk < ck,
            _ => false,
        };
    }
    match (version_key(daemon), version_key(client)) {
        (Some(daemon_key), Some(client_key)) if daemon_key == client_key => {
            build_of(daemon) != build_of(client)
        }
        (Some(daemon_key), Some(client_key)) => daemon_key < client_key,
        _ => false,
    }
}

fn version_key(version: &str) -> Option<Vec<u64>> {
    let core = version.split(['-', '+']).next()?;
    core.split('.').map(|part| part.parse().ok()).collect()
}

fn build_of(version: &str) -> Option<&str> {
    version.split_once('+').map(|(_, build)| build)
}

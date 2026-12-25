//! `pled remote pair|devices|revoke`: manage remote control from a terminal, with no
//! GUI — the way to pair a phone with a Pled Harness on a server.
//!
//! All of it goes through the local daemon's ordinary requests (`RemoteStatus`,
//! `RemoteStartPairing`, ...); the daemon is started when it is not running. Turning
//! remote control on is the Settings switch's own write (`remote.enabled` in
//! `config.toml`), which the running daemon picks up by itself.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientEvent, ClientOptions, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{Event, PairReadiness, RemoteDeviceInfo, RemoteStatus, Reply, Request};
use tokio::time::Instant;

use crate::cli::RemoteAction;
use crate::cli::remote_cmd;
use crate::cli::remote_host_logic::{devices_text, new_device, offer_text, resolve_device};

/// How long `pair` waits for the daemon to join the relay.
const RELAY_WAIT: Duration = Duration::from_secs(30);
/// Slack after the offer's expiry for the daemon's own "closed" notice to arrive.
const EXPIRY_GRACE: Duration = Duration::from_secs(3);

pub fn run(action: RemoteAction, socket: Option<PathBuf>, paths: Paths) -> anyhow::Result<()> {
    if let RemoteAction::Connect {
        code,
        name,
        identity,
        listen,
    } = action
    {
        return remote_cmd::run(
            remote_cmd::ConnectArgs {
                code,
                name,
                identity,
                listen_secs: listen,
            },
            &paths,
        );
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    rt.block_on(async move {
        let mut host = Host::connect(socket, &paths).await?;
        match action {
            RemoteAction::Pair { local: true, json } => pair_local(&mut host, json).await,
            RemoteAction::Pair {
                local: false,
                json: _,
            } => pair(&mut host, &paths).await,
            RemoteAction::Devices => {
                let status = host.status().await?;
                print!("{}", devices_text(&status.devices, unix_now()));
                Ok(())
            }
            RemoteAction::Revoke { device } => revoke(&mut host, &device).await,
            RemoteAction::Connect { .. } => Ok(()),
        }
    })
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// A connection to the local daemon and its stream of status events.
struct Host {
    client: Client,
    events: EventReceiver,
}

impl Host {
    async fn connect(socket: Option<PathBuf>, paths: &Paths) -> anyhow::Result<Self> {
        let mut options = ClientOptions::new(paths.clone(), pled_harness_config::APP_VERSION);
        options.socket = socket;
        options.spawn_daemon = true;
        let (client, events) = Client::connect(options)
            .await
            .with_context(|| t!("cli-remote-connect-daemon-failed"))?;
        Ok(Self { client, events })
    }

    async fn call(&self, request: Request) -> anyhow::Result<Reply> {
        match self.client.request(request).await {
            Ok(Reply::Error { message }) => bail!("{message}"),
            Ok(reply) => Ok(reply),
            Err(failure) => Err(failure).with_context(|| t!("cli-remote-daemon-no-answer")),
        }
    }

    async fn status(&self) -> anyhow::Result<RemoteStatus> {
        match self.call(Request::RemoteStatus).await? {
            Reply::RemoteStatus(status) => Ok(*status),
            other => bail!(
                "{}",
                t!("cli-unexpected-reply", reply = format!("{other:?}"))
            ),
        }
    }

    /// The next status the daemon publishes; `None` when the connection ended.
    async fn next_status(&mut self) -> Option<RemoteStatus> {
        loop {
            match self.events.recv().await? {
                ClientEvent::Event {
                    event: Event::RemoteStatus(status),
                    ..
                } => return Some(*status),
                _ => continue,
            }
        }
    }
}

async fn pair_local(host: &mut Host, json: bool) -> anyhow::Result<()> {
    let status = host.status().await?;
    let Reply::RemotePairing(offer) = host.call(Request::RemoteStartLocalPairing).await? else {
        bail!("{}", t!("cli-remote-no-offer"));
    };
    if json {
        println!("{}", serde_json::to_string(&*offer)?);
        return Ok(());
    }
    let mut interrupt =
        pled_harness_sys::ShutdownSignals::install(&[pled_harness_sys::ShutdownReason::Interrupt])
            .context("failed to listen for Ctrl-C")?;
    let columns = super::console::columns();
    print!("{}", offer_text(&offer, columns, unix_now()));

    let known: Vec<String> = status.devices.iter().map(|d| d.id.clone()).collect();
    let remaining = u64::try_from(offer.expires_at - unix_now()).unwrap_or(0);
    let deadline = Instant::now() + Duration::from_secs(remaining) + EXPIRY_GRACE;
    let outcome = tokio::select! {
        outcome = wait_for_device(host, &known, deadline) => outcome,
        _ = interrupt.recv() => {
            let _ = host.call(Request::RemoteCancelPairing).await;
            println!("{}", t!("cli-remote-pair-cancelled"));
            return Ok(());
        }
    };
    let device = outcome?;
    println!(
        "{}",
        t!("cli-remote-paired", name = &device.name, id = &device.id)
    );
    Ok(())
}

async fn pair(host: &mut Host, paths: &Paths) -> anyhow::Result<()> {
    let mut status = host.status().await?;
    if !status.enabled {
        pled_harness_config::update_config_value(
            paths,
            "remote.enabled",
            pled_harness_config::toml::Value::Boolean(true),
        )
        .with_context(|| t!("cli-remote-enable-failed"))?;
        eprintln!("{}", t!("cli-remote-turned-on"));
    }
    status = wait_for_relay(host, status).await?;
    let Reply::RemotePairing(offer) = host.call(Request::RemoteStartPairing).await? else {
        bail!("{}", t!("cli-remote-no-offer"));
    };
    // Installed before the code is printed: whoever sees the code can already cancel it.
    let mut interrupt =
        pled_harness_sys::ShutdownSignals::install(&[pled_harness_sys::ShutdownReason::Interrupt])
            .context("failed to listen for Ctrl-C")?;
    let columns = super::console::columns();
    print!("{}", offer_text(&offer, columns, unix_now()));

    let known: Vec<String> = status.devices.iter().map(|d| d.id.clone()).collect();
    let remaining = u64::try_from(offer.expires_at - unix_now()).unwrap_or(0);
    let deadline = Instant::now() + Duration::from_secs(remaining) + EXPIRY_GRACE;
    let outcome = tokio::select! {
        outcome = wait_for_device(host, &known, deadline) => outcome,
        _ = interrupt.recv() => {
            let _ = host.call(Request::RemoteCancelPairing).await;
            println!("{}", t!("cli-remote-pair-cancelled"));
            return Ok(());
        }
    };
    let device = outcome?;
    println!(
        "{}",
        t!("cli-remote-paired", name = &device.name, id = &device.id)
    );
    Ok(())
}

/// Waits until the daemon has joined the relay, naming what it is doing on the way.
async fn wait_for_relay(host: &mut Host, mut status: RemoteStatus) -> anyhow::Result<RemoteStatus> {
    let deadline = Instant::now() + RELAY_WAIT;
    let mut told = None;
    loop {
        let readiness = status.pair_readiness();
        if readiness == PairReadiness::Ready {
            return Ok(status);
        }
        if told != Some(readiness) {
            told = Some(readiness);
            match readiness {
                PairReadiness::Off | PairReadiness::Connecting => {
                    eprintln!(
                        "{}",
                        t!("cli-remote-relay-connecting", url = &status.relay_url)
                    );
                }
                PairReadiness::Unreachable => {
                    let detail = status
                        .detail
                        .as_deref()
                        .map(str::to_owned)
                        .unwrap_or_else(|| t!("cli-remote-no-detail"));
                    eprintln!("{}", t!("cli-remote-relay-unreachable", detail = detail));
                }
                PairReadiness::Ready => {}
            }
        }
        match tokio::time::timeout_at(deadline, host.next_status()).await {
            Ok(Some(next)) => status = next,
            Ok(None) => bail!("{}", t!("cli-remote-daemon-closed")),
            Err(_) => bail!("{}", relay_failure(&status)),
        }
    }
}

/// Why `pair` gave up waiting for the relay, from the last status heard.
fn relay_failure(status: &RemoteStatus) -> String {
    let wait = RELAY_WAIT.as_secs();
    match status.pair_readiness() {
        PairReadiness::Off => t!("cli-remote-relay-off-timeout", wait = wait),
        PairReadiness::Unreachable => {
            let detail = status
                .detail
                .as_deref()
                .map(str::to_owned)
                .unwrap_or_else(|| t!("cli-remote-no-detail"));
            t!(
                "cli-remote-relay-unreachable-timeout",
                url = &status.relay_url,
                wait = wait,
                detail = detail
            )
        }
        PairReadiness::Connecting | PairReadiness::Ready => t!(
            "cli-remote-relay-timeout",
            url = &status.relay_url,
            wait = wait
        ),
    }
}

/// Waits for a device whose id is not in `known` to appear, or for the offer to close.
async fn wait_for_device(
    host: &mut Host,
    known: &[String],
    deadline: Instant,
) -> anyhow::Result<RemoteDeviceInfo> {
    // A status published before the offer opened may still be queued and shows no offer:
    // "closed" counts only after one status has shown it open.
    let mut seen_open = false;
    loop {
        match tokio::time::timeout_at(deadline, host.next_status()).await {
            Ok(Some(status)) => {
                if let Some(device) = new_device(known, &status) {
                    return Ok(device.clone());
                }
                if status.pairing_expires_at.is_some() {
                    seen_open = true;
                } else if seen_open {
                    bail!("{}", t!("cli-remote-code-closed"));
                }
            }
            Ok(None) => bail!("{}", t!("cli-remote-daemon-closed")),
            Err(_) => bail!("{}", t!("cli-remote-code-expired")),
        }
    }
}

async fn revoke(host: &mut Host, query: &str) -> anyhow::Result<()> {
    let status = host.status().await?;
    let device = resolve_device(&status.devices, query)?.clone();
    host.call(Request::RemoteRevokeDevice {
        device: device.id.clone(),
    })
    .await?;
    println!(
        "{}",
        t!("cli-remote-revoked", name = &device.name, id = &device.id)
    );
    Ok(())
}

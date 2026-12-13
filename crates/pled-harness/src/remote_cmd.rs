//! `pled remote connect [CODE]`: a developer's test client for remote control. With a
//! pairing code it pairs as a device through the relay and remembers its identity; without
//! one it reconnects with the remembered identity. Then it does what any client does —
//! `Hello`, `ListSessions` — prints the answer and the events that follow for a while.
//!
//! It is also the reference for the Android client: `pled_harness_remote::device` is the whole
//! transport, the rest is the daemon's ordinary NDJSON protocol.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_remote::device::{self, DeviceIdentity};
use pled_harness_remote::pairing::PairingCode;
use pled_harness_types::{
    ClientHello, ClientId, Envelope, PROTOCOL_VERSION, Reply, Request, ServerMessage,
};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

pub struct ConnectArgs {
    pub code: Option<String>,
    pub name: String,
    pub identity: Option<PathBuf>,
    pub listen_secs: u64,
}

pub fn run(args: ConnectArgs, paths: &Paths) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    rt.block_on(connect(args, paths))
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

async fn send<W: AsyncWrite + Unpin>(writer: &mut W, id: u64, req: Request) -> anyhow::Result<()> {
    let mut line = serde_json::to_string(&Envelope { id, req })?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn connect(args: ConnectArgs, paths: &Paths) -> anyhow::Result<()> {
    let identity_path = args
        .identity
        .unwrap_or_else(|| paths.state_dir.join("remote-device.json"));
    let link = match args.code {
        Some(text) => {
            let code =
                PairingCode::parse(&text).with_context(|| t!("cli-remote-connect-bad-code"))?;
            let (identity, link) = device::pair(&code, &args.name, unix_now())
                .await
                .with_context(|| t!("cli-remote-connect-pair-failed"))?;
            identity.save(&identity_path)?;
            println!(
                "{}",
                t!(
                    "cli-remote-connect-paired",
                    name = &identity.name,
                    path = identity_path.display().to_string()
                )
            );
            link
        }
        None => {
            let identity = DeviceIdentity::load(&identity_path)?.with_context(|| {
                t!(
                    "cli-remote-connect-no-identity",
                    path = identity_path.display().to_string()
                )
            })?;
            device::connect(&identity)
                .await
                .with_context(|| t!("cli-remote-connect-host-failed"))?
        }
    };

    let device::DeviceLink { stream, handle } = link;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();
    send(
        &mut writer,
        1,
        Request::Hello(ClientHello {
            client_id: ClientId::generate(),
            app_version: pled_harness_config::APP_VERSION.to_string(),
            protocol: PROTOCOL_VERSION,
            frontend: None,
        }),
    )
    .await?;
    send(
        &mut writer,
        2,
        Request::ListSessions {
            limit: 20,
            cwd: None,
            before: None,
        },
    )
    .await?;

    let listen = tokio::time::sleep(Duration::from_secs(args.listen_secs));
    tokio::pin!(listen);
    let mut listing = false;
    loop {
        let line = tokio::select! {
            line = lines.next_line() => line?,
            () = &mut listen, if listing => break,
        };
        let Some(line) = line else {
            bail!("{}", t!("cli-remote-connect-host-closed"));
        };
        match serde_json::from_str::<ServerMessage>(&line)? {
            ServerMessage::Reply { id: 1, reply } => match reply {
                Reply::Hello { daemon_version, .. } => {
                    println!(
                        "{}",
                        t!("cli-remote-connect-connected", version = daemon_version)
                    )
                }
                Reply::Error { message } => {
                    bail!(
                        "{}",
                        t!("cli-remote-connect-hello-refused", message = message)
                    )
                }
                other => bail!(
                    "{}",
                    t!("cli-unexpected-reply", reply = format!("{other:?}"))
                ),
            },
            ServerMessage::Reply { id: 2, reply } => {
                match reply {
                    Reply::Sessions { sessions, .. } => {
                        println!(
                            "{}",
                            t!("cli-remote-connect-sessions-count", count = sessions.len())
                        );
                        for session in sessions {
                            let title = session.name.or(session.first_prompt).unwrap_or_default();
                            println!("{}\t{}\t{}", session.id, session.cwd.display(), title);
                        }
                    }
                    Reply::Error { message } => {
                        bail!(
                            "{}",
                            t!("cli-remote-connect-list-failed", message = message)
                        )
                    }
                    other => bail!(
                        "{}",
                        t!("cli-unexpected-reply", reply = format!("{other:?}"))
                    ),
                }
                listing = true;
                if args.listen_secs == 0 {
                    break;
                }
                println!(
                    "{}",
                    t!("cli-remote-connect-listening", seconds = args.listen_secs)
                );
            }
            ServerMessage::Event { event, .. } => {
                println!("event: {}", serde_json::to_string(&event)?);
            }
            ServerMessage::Reply { .. } | ServerMessage::Resync { .. } => {}
        }
    }
    drop(writer);
    let _ = handle.close().await;
    Ok(())
}

//! `pled sessions`: list and delete sessions.

use std::path::PathBuf;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{Reply, Request, SessionId};

use crate::cli::SessionsAction;

pub fn run(
    action: Option<SessionsAction>,
    socket: Option<PathBuf>,
    paths: Paths,
) -> anyhow::Result<()> {
    match action.unwrap_or(SessionsAction::List { limit: 20 }) {
        SessionsAction::List { limit } => {
            let reply = request(
                Request::ListSessions {
                    limit,
                    cwd: None,
                    before: None,
                },
                socket,
                paths,
            )?;
            print_sessions(reply)
        }
        // Naming the id on the command line is the confirmation; the daemon
        // still refuses a session that is open or running work.
        SessionsAction::Delete { id } => {
            let session = SessionId::new(id);
            match request(Request::DeleteSession { session }, socket, paths)? {
                Reply::SessionDeleted { session } => {
                    println!("{}", t!("cli-sessions-deleted", id = session.to_string()));
                    Ok(())
                }
                Reply::Error { message } => bail!("{message}"),
                other => bail!(
                    "{}",
                    t!("cli-unexpected-reply", reply = format!("{other:?}"))
                ),
            }
        }
    }
}

/// One request on a fresh connection (the daemon starts when needed).
fn request(req: Request, socket: Option<PathBuf>, paths: Paths) -> anyhow::Result<Reply> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    rt.block_on(async move {
        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, _events_rx) = Client::connect(client_opts)
            .await
            .with_context(|| t!("cli-sessions-connect-failed"))?;
        client
            .request(req)
            .await
            .with_context(|| t!("cli-sessions-request-failed"))
    })
}

fn print_sessions(reply: Reply) -> anyhow::Result<()> {
    let sessions = match reply {
        Reply::Sessions { sessions, .. } => sessions,
        Reply::Error { message } => bail!("{}", t!("cli-sessions-daemon-error", message = message)),
        other => bail!(
            "{}",
            t!("cli-unexpected-reply", reply = format!("{other:?}"))
        ),
    };

    println!(
        "{:<20}  {:<10}  {:<28}  {}",
        "id",
        t!("cli-sessions-col-updated"),
        "cwd",
        t!("cli-sessions-col-title")
    );
    for s in sessions {
        let updated = format_relative_time(s.updated_at_ms);
        println!(
            "{:<20}  {:<10}  {:<28}  {}",
            s.id,
            updated,
            s.cwd.display(),
            s.title()
        );
    }
    Ok(())
}

fn format_relative_time(ts_ms: u64) -> String {
    let now = pled_harness_types::now_ms();
    let diff_ms = now.saturating_sub(ts_ms);
    let secs = diff_ms / 1000;
    if secs < 60 {
        t!("cli-sessions-just-now")
    } else if secs < 3600 {
        t!("cli-sessions-minutes-ago", count = secs / 60)
    } else if secs < 86400 {
        t!("cli-sessions-hours-ago", count = secs / 3600)
    } else {
        t!("cli-sessions-days-ago", count = secs / 86400)
    }
}

//! `pled daemon`: status and stop.

use std::path::PathBuf;

use anyhow::Context;
use pled_harness_i18n::t;

use crate::cli::DaemonAction;

pub fn run(action: DaemonAction, socket: PathBuf) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    rt.block_on(async move {
        match action {
            DaemonAction::Status => {
                match pled_harness_client::daemon_status(&socket, pled_harness_config::APP_VERSION)
                    .await
                {
                    Some(status) => {
                        println!(
                            "{}",
                            t!(
                                "cli-daemon-status",
                                pid = status.pid.to_string(),
                                version = &status.version
                            )
                        );
                        Ok(())
                    }
                    None => {
                        eprintln!("{}", t!("cli-daemon-not-running"));
                        std::process::exit(1);
                    }
                }
            }
            DaemonAction::Stop { force } => {
                let outcome = pled_harness_client::stop_daemon(
                    &socket,
                    pled_harness_config::APP_VERSION,
                    force,
                )
                .await
                .with_context(|| t!("cli-daemon-stop-failed"))?;
                println!("{}", stop_message(outcome));
                Ok(())
            }
        }
    })
}

/// What `pled daemon stop` tells the user: whether the daemon is gone, or
/// still finishing work (it keeps serving clients until then).
fn stop_message(outcome: pled_harness_client::StopOutcome) -> String {
    match outcome {
        pled_harness_client::StopOutcome::Stopped => t!("cli-daemon-stopped"),
        pled_harness_client::StopOutcome::Pending { work } => {
            t!("cli-daemon-stop-pending", work = work.to_string())
        }
    }
}

#[cfg(test)]
#[path = "daemon_tests.rs"]
mod daemon_tests;

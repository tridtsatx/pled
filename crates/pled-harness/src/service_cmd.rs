//! `pled service install|uninstall|status`: the daemon started for the user by the OS, so
//! it survives logouts and reboots (systemd user service, see [`super::service_systemd`])
//! or comes up at logon (Windows Task Scheduler, see [`super::service_task`]). Every call
//! to the system goes through [`Runner`] so tests never touch the real tools.

use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::Subcommand;
use pled_harness_client::{Client, ClientOptions, daemon_status};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{RemoteLinkState, RemoteStatus, Reply, Request};

#[derive(Subcommand, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    /// Linux: run the daemon as a systemd user service (starts at boot, restarts on
    /// failure). Windows: a Task Scheduler logon task starts it when you log on (no admin).
    Install,

    /// Remove the systemd user service (stopping it) or the Windows logon task.
    Uninstall,

    /// Show the service, the daemon and whether remote control is on and connected.
    Status,
}

/// The result of one external command.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub stdout: String,
    /// What a failed `schtasks` says; systemd's messages are not shown.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub stderr: String,
}

/// Runs external commands (`systemctl`, `loginctl`, `schtasks`); `Err` when the program
/// is missing.
pub trait Runner {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Outcome>;
}

/// The real thing. Stdin is closed and polkit asked not to prompt, so nothing can wait
/// for a password.
pub struct System;

impl Runner for System {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Outcome> {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).stdin(std::process::Stdio::null());
        // The logon task and the GUI run this without a console.
        pled_harness_sys::hide_console_window(&mut cmd);
        let output = cmd.output()?;
        Ok(Outcome {
            ok: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// What the running daemon (if any) tells; gathered before the commands run.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub daemon: Option<(u32, String)>,
    pub remote: Option<RemoteStatus>,
}

pub fn run(action: ServiceAction, socket: PathBuf, paths: Paths) -> anyhow::Result<()> {
    #[cfg(not(windows))]
    let host = super::service_systemd::Host::discover()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    let probe = rt.block_on(probe(&socket, &paths));
    let mut out = std::io::stdout();
    #[cfg(not(windows))]
    {
        use super::service_systemd::{install, status, uninstall};
        match action {
            ServiceAction::Install => install(&host, &System, &probe, &paths, &mut out),
            ServiceAction::Uninstall => uninstall(&host, &System, &mut out),
            ServiceAction::Status => status(&host, &System, &probe, &mut out),
        }
    }
    #[cfg(windows)]
    {
        use super::service_task::{install, status, uninstall};
        match action {
            ServiceAction::Install => {
                let user = super::service_task::current_user()?;
                let exe = std::env::current_exe().context(t!("cli-serve-exe-failed"))?;
                install(&System, &exe, &user, &paths, &mut out)
            }
            ServiceAction::Uninstall => uninstall(&System, &mut out),
            ServiceAction::Status => status(&System, &probe, &mut out),
        }
    }
}

/// Asks the daemon that is already running; never starts one.
async fn probe(socket: &Path, paths: &Paths) -> Probe {
    let Some(daemon) = daemon_status(socket, pled_harness_config::APP_VERSION).await else {
        return Probe::default();
    };
    let mut options = ClientOptions::new(paths.clone(), pled_harness_config::APP_VERSION);
    options.socket = Some(socket.to_path_buf());
    options.spawn_daemon = false;
    let remote = match Client::connect(options).await {
        Ok((client, _events)) => match client.request(Request::RemoteStatus).await {
            Ok(Reply::RemoteStatus(status)) => Some(*status),
            _ => None,
        },
        Err(_) => None,
    };
    Probe {
        daemon: Some((daemon.pid, daemon.version)),
        remote,
    }
}

pub(super) fn remote_line(probe: &Probe) -> String {
    let Some(status) = &probe.remote else {
        return t!("cli-service-remote-unknown");
    };
    if !status.enabled {
        return t!("cli-service-remote-off");
    }
    let link = match status.link {
        RemoteLinkState::Connected => t!("cli-service-remote-connected"),
        RemoteLinkState::Off | RemoteLinkState::Connecting => t!("cli-service-remote-connecting"),
        RemoteLinkState::Retrying => {
            let detail = status
                .detail
                .as_deref()
                .map(str::to_owned)
                .unwrap_or_else(|| t!("cli-remote-no-detail"));
            t!("cli-service-remote-unreachable", detail = detail)
        }
    };
    t!(
        "cli-service-remote-on",
        link = link,
        url = &status.relay_url,
        count = status.devices.len()
    )
}

//! `pled service` on Linux and macOS: the daemon as a systemd user service. The decisions
//! are in [`crate::cli::service_unit`]; this file is the doing.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use pled_harness_config::Paths;
use pled_harness_i18n::t;

use crate::cli::service_cmd::{Outcome, Probe, Runner, remote_line};
use crate::cli::service_unit::{Facts, UNIT_NAME, UnitEnv, classify, unavailable_text, unit_text};

/// What the service commands need to know about this machine and the shell they run in.
pub struct Host {
    pub unit_dir: PathBuf,
    pub exe: PathBuf,
    pub path_env: Option<String>,
    pub pled_home: Option<PathBuf>,
    pub user: Option<String>,
    /// What the machine's init system is, read from the disk (see [`Facts`]).
    pub booted: bool,
    pub openrc: bool,
    pub runit: bool,
}

impl Host {
    pub fn discover() -> anyhow::Result<Self> {
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
            .with_context(|| t!("cli-service-no-home"))?;
        Ok(Self {
            unit_dir: config_home.join("systemd/user"),
            exe: std::env::current_exe().context(t!("cli-serve-exe-failed"))?,
            path_env: std::env::var("PATH").ok(),
            pled_home: std::env::var_os("PLED_HOME")
                .filter(|home| !home.is_empty())
                .map(PathBuf::from),
            user: std::env::var("USER").ok().filter(|user| !user.is_empty()),
            booted: Path::new("/run/systemd/system").is_dir(),
            openrc: Path::new("/run/openrc").is_dir(),
            runit: Path::new("/etc/runit").is_dir() || Path::new("/run/runit").is_dir(),
        })
    }

    fn unit_file(&self) -> PathBuf {
        self.unit_dir.join(UNIT_NAME)
    }
}

fn gather_facts(host: &Host, runner: &dyn Runner) -> Facts {
    let systemctl = runner.run("systemctl", &["--version"]).is_ok();
    Facts {
        booted: host.booted,
        systemctl,
        user_manager: systemctl
            && runner
                .run("systemctl", &["--user", "show-environment"])
                .is_ok_and(|outcome| outcome.ok),
        openrc: host.openrc,
        runit: host.runit,
    }
}

fn systemctl(runner: &dyn Runner, args: &[&str]) -> anyhow::Result<Outcome> {
    let mut full = vec!["--user"];
    full.extend_from_slice(args);
    runner
        .run("systemctl", &full)
        .with_context(|| t!("cli-service-systemctl-run-failed", args = full.join(" ")))
}

fn systemctl_ok(runner: &dyn Runner, args: &[&str]) -> anyhow::Result<()> {
    if systemctl(runner, args)?.ok {
        return Ok(());
    }
    bail!(
        "{}",
        t!("cli-service-systemctl-failed", args = args.join(" "))
    )
}

/// The pid systemd supervises for the unit (`0`/none while it is not running).
fn service_pid(runner: &dyn Runner) -> Option<u32> {
    let outcome = systemctl(
        runner,
        &["show", "--property=MainPID", "--value", UNIT_NAME],
    )
    .ok()?;
    outcome.stdout.parse().ok().filter(|pid| *pid != 0)
}

pub fn install(
    host: &Host,
    runner: &dyn Runner,
    probe: &Probe,
    paths: &Paths,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    if let Err(reason) = classify(gather_facts(host, runner)) {
        write!(out, "{}", unavailable_text(reason, &host.exe))?;
        bail!("{}", t!("cli-service-cannot-install"));
    }
    let text = unit_text(
        &host.exe,
        UnitEnv {
            path: host.path_env.as_deref(),
            pled_home: host.pled_home.as_deref(),
        },
    );
    let file = host.unit_file();
    let changed = std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str());
    if changed {
        std::fs::create_dir_all(&host.unit_dir).with_context(|| {
            t!(
                "cli-service-mkdir-failed",
                path = host.unit_dir.display().to_string()
            )
        })?;
        std::fs::write(&file, &text).with_context(|| {
            t!(
                "cli-service-write-failed",
                path = file.display().to_string()
            )
        })?;
    }
    if changed {
        writeln!(
            out,
            "{}",
            t!("cli-service-wrote-unit", file = file.display().to_string())
        )?;
    } else {
        writeln!(
            out,
            "{}",
            t!(
                "cli-service-unchanged-unit",
                file = file.display().to_string()
            )
        )?;
    }
    systemctl_ok(runner, &["daemon-reload"])?;

    // A daemon that someone started by hand holds the socket: a second one would fail to
    // bind and restart in a loop, so the service is only enabled, not started.
    let foreign = probe
        .daemon
        .as_ref()
        .filter(|(pid, _)| service_pid(runner) != Some(*pid));
    if let Some((pid, _)) = foreign {
        systemctl_ok(runner, &["enable", UNIT_NAME])?;
        writeln!(
            out,
            "{}\n{}",
            t!("cli-service-foreign-daemon", pid = pid.to_string()),
            t!("cli-service-foreign-daemon-switch", unit = UNIT_NAME)
        )?;
    } else {
        let was_active = systemctl(runner, &["is-active", UNIT_NAME])?.stdout == "active";
        systemctl_ok(runner, &["enable", "--now", UNIT_NAME])?;
        if changed && was_active {
            // A new unit text (another binary path) takes effect on a restart only.
            systemctl_ok(runner, &["restart", UNIT_NAME])?;
        }
        writeln!(
            out,
            "{}",
            t!("cli-service-enabled-started", unit = UNIT_NAME)
        )?;
    }
    linger(host, runner, out)?;
    writeln!(
        out,
        "{}\n{}\n{}",
        t!(
            "cli-service-daemon-log",
            path = paths.daemon_log().display().to_string()
        ),
        t!("cli-service-check-hint"),
        t!("cli-service-idle-note")
    )?;
    Ok(())
}

/// Keeps the user's services running after logout, when that needs no password.
fn linger(host: &Host, runner: &dyn Runner, out: &mut dyn Write) -> anyhow::Result<()> {
    if linger_enabled(host, runner) == Some(true) {
        return Ok(());
    }
    let done = runner
        .run("loginctl", &["--no-ask-password", "enable-linger"])
        .is_ok_and(|outcome| outcome.ok);
    if done {
        writeln!(out, "{}", t!("cli-service-linger-enabled"))?;
    } else {
        let user = host.user.as_deref().unwrap_or("$USER");
        writeln!(
            out,
            "{}\n\n    loginctl enable-linger {user}\n\n{}",
            t!("cli-service-linger-manual-intro"),
            t!("cli-service-linger-manual-root", user = user),
        )?;
    }
    Ok(())
}

/// `Some(true)` when the user's services outlive their sessions; `None` when unknown.
fn linger_enabled(host: &Host, runner: &dyn Runner) -> Option<bool> {
    let user = host.user.as_deref()?;
    let outcome = runner
        .run(
            "loginctl",
            &["show-user", user, "--property=Linger", "--value"],
        )
        .ok()?;
    outcome.ok.then(|| outcome.stdout == "yes")
}

pub fn uninstall(host: &Host, runner: &dyn Runner, out: &mut dyn Write) -> anyhow::Result<()> {
    let file = host.unit_file();
    let present = file.exists();
    let manager = classify(gather_facts(host, runner)).is_ok();
    if manager {
        // Fails when the unit was never loaded; there is then nothing to stop.
        let _ = systemctl(runner, &["disable", "--now", UNIT_NAME]);
    }
    if present {
        std::fs::remove_file(&file).with_context(|| {
            t!(
                "cli-service-remove-failed",
                path = file.display().to_string()
            )
        })?;
        writeln!(
            out,
            "{}",
            t!(
                "cli-service-removed-unit",
                file = file.display().to_string()
            )
        )?;
    }
    if manager {
        systemctl_ok(runner, &["daemon-reload"])?;
    }
    if !present && !manager {
        writeln!(out, "{}", t!("cli-service-not-installed-uninstall"))?;
    } else {
        writeln!(out, "{}", t!("cli-service-uninstalled-note"))?;
    }
    Ok(())
}

pub fn status(
    host: &Host,
    runner: &dyn Runner,
    probe: &Probe,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let file = host.unit_file();
    let manager = classify(gather_facts(host, runner));
    match (&manager, file.exists()) {
        (Err(_), _) => writeln!(out, "{}", t!("cli-service-status-unavailable"))?,
        (Ok(()), false) => writeln!(out, "{}", t!("cli-service-status-not-installed"))?,
        (Ok(()), true) => {
            let field = |verb: &str| {
                systemctl(runner, &[verb, UNIT_NAME])
                    .map(|o| o.stdout)
                    .unwrap_or_default()
            };
            writeln!(
                out,
                "{}",
                t!(
                    "cli-service-status-unit",
                    unit = UNIT_NAME,
                    active = field("is-active"),
                    enabled = field("is-enabled"),
                    file = file.display().to_string()
                )
            )?;
        }
    }
    let managed_pid = manager.is_ok().then(|| service_pid(runner)).flatten();
    match &probe.daemon {
        Some((pid, version)) if managed_pid == Some(*pid) => {
            writeln!(
                out,
                "{}",
                t!(
                    "cli-service-status-daemon-managed",
                    pid = pid.to_string(),
                    version = version
                )
            )?;
        }
        Some((pid, version)) => {
            writeln!(
                out,
                "{}",
                t!(
                    "cli-service-status-daemon-foreign",
                    pid = pid.to_string(),
                    version = version
                )
            )?;
        }
        None => writeln!(out, "{}", t!("cli-service-status-daemon-stopped"))?,
    }
    match linger_enabled(host, runner) {
        Some(true) => writeln!(out, "{}", t!("cli-service-status-linger-on"))?,
        Some(false) => writeln!(out, "{}", t!("cli-service-status-linger-off"))?,
        None => {}
    }
    writeln!(
        out,
        "{}",
        t!("cli-service-status-remote", detail = remote_line(probe))
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "service_systemd_tests.rs"]
mod service_systemd_tests;

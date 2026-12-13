//! Can this process create a Seatbelt sandbox? Answered once by running the
//! real base policy around `true`, so the answer covers what fails in practice:
//! `sandbox-exec` missing, and pled already running inside a Seatbelt sandbox
//! (an app sandbox, another agent's runner), where `sandbox_apply` is refused.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use pled_harness_i18n::{key, t, tr};

use crate::os_status::{OsSandboxStatus, report_os_sandbox};
use crate::selftest;

/// Only the system's own `sandbox-exec`, never one found through `PATH`: a
/// planted binary of that name would run every command unconfined.
pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The probed `sandbox-exec` and its status, computed on first use. Blocking
/// (tens of milliseconds); the daemon calls it at start so no command pays for it.
pub(crate) fn probe() -> &'static (Option<PathBuf>, OsSandboxStatus) {
    static PROBE: OnceLock<(Option<PathBuf>, OsSandboxStatus)> = OnceLock::new();
    PROBE.get_or_init(|| {
        let (path, status) = run_probe();
        report_os_sandbox(status.clone());
        (path, status)
    })
}

fn run_probe() -> (Option<PathBuf>, OsSandboxStatus) {
    let path = PathBuf::from(SANDBOX_EXEC);
    if !path.is_file() {
        return (
            None,
            OsSandboxStatus::unavailable(t!("sandbox-probe-seatbelt-missing", tool = SANDBOX_EXEC)),
        );
    }
    let status = match probe_run(&path) {
        Ok(()) => OsSandboxStatus::Available,
        Err(reason) => OsSandboxStatus::unavailable(reason),
    };
    (Some(path), status)
}

fn probe_run(sandbox_exec: &PathBuf) -> Result<(), String> {
    let mut command = Command::new(sandbox_exec);
    command.args([
        "-p",
        &super::profile::probe_profile(),
        "--",
        "/usr/bin/true",
    ]);
    selftest::run(&mut command).map_err(|err| err.explain(SANDBOX_EXEC, hint, tr))
}

pub(crate) fn hint(stderr: &str) -> &'static str {
    if stderr.contains("Operation not permitted") || stderr.contains("sandbox_apply") {
        key!("sandbox-probe-nested-seatbelt")
    } else {
        key!("sandbox-probe-seatbelt-failed")
    }
}

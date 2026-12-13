//! Can this process create the sandbox? Answered once by running the same
//! namespace and mount set as a real command around `true`, so the answer
//! covers what actually fails in practice: `bwrap` missing, user namespaces
//! forbidden, and a nested sandbox refusing a fresh `/proc` (pled inside
//! bwrap, a container, a restricted CI runner).

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use pled_harness_i18n::{key, t, tr};

use crate::os_status::{OsSandboxStatus, report_os_sandbox};
use crate::selftest;

/// The probed `bwrap` and its status, computed on first use. Blocking (about
/// ten milliseconds); the daemon calls it at start so no command pays for it.
pub(crate) fn probe() -> &'static (Option<PathBuf>, OsSandboxStatus) {
    static PROBE: OnceLock<(Option<PathBuf>, OsSandboxStatus)> = OnceLock::new();
    PROBE.get_or_init(|| {
        let (path, status) = run_probe();
        report_os_sandbox(status.clone());
        (path, status)
    })
}

/// The `bwrap` binary: `PATH` first, then `/usr/bin`.
pub(crate) fn find_bwrap() -> Option<PathBuf> {
    let from_path = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("bwrap"))
            .find(|candidate| candidate.is_file())
    });
    from_path.or_else(|| {
        let fallback = PathBuf::from("/usr/bin/bwrap");
        fallback.is_file().then_some(fallback)
    })
}

fn run_probe() -> (Option<PathBuf>, OsSandboxStatus) {
    let Some(bwrap) = find_bwrap() else {
        return (
            None,
            OsSandboxStatus::unavailable(t!("sandbox-probe-bwrap-missing")),
        );
    };
    let status = match probe_run(&bwrap) {
        Ok(()) => OsSandboxStatus::Available,
        Err(reason) => OsSandboxStatus::unavailable(reason),
    };
    (Some(bwrap), status)
}

fn probe_run(bwrap: &PathBuf) -> Result<(), String> {
    let mut command = Command::new(bwrap);
    command.args([
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-net",
        "--die-with-parent",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--",
        "true",
    ]);
    selftest::run(&mut command).map_err(|err| err.explain(&bwrap.to_string_lossy(), hint, tr))
}

pub(crate) fn hint(stderr: &str) -> &'static str {
    if stderr.contains("mount proc") {
        key!("sandbox-probe-nested-proc")
    } else if stderr.contains("Operation not permitted")
        || stderr.contains("Permission denied")
        || stderr.contains("namespace")
    {
        key!("sandbox-probe-namespaces")
    } else {
        key!("sandbox-probe-bwrap-failed")
    }
}

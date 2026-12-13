//! Run a runner's self-test command once and say why it failed: shared by the
//! Linux (`bwrap ... true`) and macOS (`sandbox-exec ... true`) probes.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Bytes of the runner's complaint kept.
const STDERR_MAX: u64 = 2048;

/// Why the self-test did not pass.
pub(crate) enum SelfTestError {
    /// The runner could not be started (`reason` names it).
    Spawn(String),
    TimedOut,
    Wait(String),
    /// It ran and exited non-zero; its trimmed stderr.
    Failed(String),
}

impl SelfTestError {
    pub(crate) fn explain(
        &self,
        tool: &str,
        hint: fn(&str) -> &'static str,
        translate: impl FnOnce(&str) -> String,
    ) -> String {
        use pled_harness_i18n::t;

        match self {
            Self::Spawn(error) => t!("sandbox-probe-spawn", tool = tool, error = error),
            Self::TimedOut => t!("sandbox-probe-timeout", tool = tool),
            Self::Wait(error) => t!("sandbox-probe-wait", tool = tool, error = error),
            Self::Failed(stderr) => {
                let message = translate(hint(stderr));
                if stderr.is_empty() {
                    message
                } else {
                    format!("{message} ({stderr})")
                }
            }
        }
    }
}

/// Run `command` (stdin and stdout closed) and wait for it, at most [`TIMEOUT`].
pub(crate) fn run(command: &mut Command) -> Result<(), SelfTestError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| SelfTestError::Spawn(err.to_string()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SelfTestError::TimedOut);
            }
            Err(err) => return Err(SelfTestError::Wait(err.to_string())),
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let mut raw = Vec::new();
        let _ = pipe.by_ref().take(STDERR_MAX).read_to_end(&mut raw);
        stderr = String::from_utf8_lossy(&raw).trim().to_owned();
    }
    Err(SelfTestError::Failed(stderr))
}

#[cfg(test)]
#[path = "selftest_tests.rs"]
mod selftest_tests;

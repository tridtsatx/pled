//! `pled sandbox-bridge --socket S --port P -- CMD...`: runs inside the OS
//! sandbox as the init wrapper of a command whose network is the allowlist
//! proxy. See `pled_harness_net::sandbox_bridge`.

use std::path::Path;

/// Exit status of the whole sandboxed command (126 when the relay cannot start,
/// so a command never runs with a silently dead network path).
#[cfg(unix)]
pub fn run(socket: &Path, port: u16, command: &[String]) -> i32 {
    match pled_harness_net::sandbox_bridge::run(socket, port, command) {
        Ok(code) => code,
        Err(err) => {
            eprintln!(
                "{}",
                pled_harness_i18n::t!(
                    "cli-sandbox-bridge-error",
                    port = port,
                    error = err.to_string()
                )
            );
            126
        }
    }
}

#[cfg(not(unix))]
pub fn run(_socket: &Path, _port: u16, _command: &[String]) -> i32 {
    eprintln!("{}", pled_harness_i18n::t!("common-sandbox-no-proxy"));
    126
}

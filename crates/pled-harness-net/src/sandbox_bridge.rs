//! The relay inside a sandbox: `pled sandbox-bridge --socket S --port P -- cmd args...`.
//!
//! A sandbox with `network = allowlist` has its own network namespace, so the
//! only reachable address is its loopback. This process, the sandbox's init
//! wrapper, listens on `127.0.0.1:PORT` and relays every connection, byte for
//! byte, to the daemon's proxy on the unix socket `S` (bound into the sandbox),
//! then runs the real command as its child with the inherited stdio and exits
//! with that command's status. The command owns the lifetime of the listener
//! and all relays, even when the child fails to start.

use std::io;
use std::path::{Path, PathBuf};

use tokio::net::{TcpListener, UnixStream};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::sandbox_proxy::{DEFAULT_CONNECT_TIMEOUT, DEFAULT_IDLE_TIMEOUT, relay::relay};

/// Concurrent relayed connections; the daemon's proxy has its own cap.
const MAX_CONNECTIONS: usize = 128;

/// Run `argv` with the relay up. Returns the command's exit code (128 + signal
/// when it was killed, 127 when it could not start).
pub fn run(socket: &Path, port: u16, argv: &[String]) -> io::Result<i32> {
    let Some((program, args)) = argv.split_first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "sandbox-bridge needs a command to run",
        ));
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let listener = runtime.block_on(TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)))?;
    // This private runtime drops the listener and every relay on all return paths.
    runtime.spawn(serve(listener, socket.to_owned()));
    let status = runtime.block_on(async {
        tokio::process::Command::new(program)
            .args(args)
            .status()
            .await
    });
    let status = match status {
        Ok(status) => status,
        Err(err) => {
            eprintln!("pled sandbox: cannot run {program}: {err}");
            return Ok(127);
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Ok(128 + signal);
        }
    }
    Ok(status.code().unwrap_or(1))
}

pub(crate) async fn serve(listener: TcpListener, socket: PathBuf) {
    let mut connections = JoinSet::new();
    loop {
        let Ok((tcp, _)) = listener.accept().await else {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            continue;
        };
        // Over the cap: drop the connection, the client sees a reset.
        while connections.try_join_next().is_some() {}
        if connections.len() >= MAX_CONNECTIONS {
            continue;
        }
        let socket = socket.clone();
        connections.spawn(async move {
            if let Ok(Ok(unix)) =
                timeout(DEFAULT_CONNECT_TIMEOUT, UnixStream::connect(socket)).await
            {
                relay(tcp, unix, DEFAULT_IDLE_TIMEOUT).await;
            }
        });
    }
}

#[cfg(test)]
#[path = "sandbox_bridge_tests.rs"]
mod sandbox_bridge_tests;

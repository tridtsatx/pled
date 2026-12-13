//! Stdio-to-local-socket byte relay for `pled mcp-bridge --socket <path>`.

use std::path::Path;

use anyhow::Context;
use pled_harness_i18n::t;
use pled_harness_ipc::{self as ipc, Endpoint, ReadHalf, WriteHalf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BRIDGE_BUF_BYTES: usize = 64 * 1024;

/// Connects to the MCP local socket at `socket` and relays stdin/stdout until EOF.
pub fn run(socket: &Path) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    let result = rt.block_on(relay(socket));
    // `tokio::io::stdin()` uses a blocking pool read; detach it so socket EOF exits immediately.
    rt.shutdown_background();
    result
}

async fn relay(socket: &Path) -> anyhow::Result<()> {
    let stream = ipc::connect(&Endpoint::new(socket))
        .await
        .with_context(|| format!("failed to connect to MCP socket {}", socket.display()))?;

    let (mut sock_read, mut sock_write) = stream.into_split();
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();

    let in_fut = copy_stdin_to_socket(&mut stdin, &mut sock_write);
    let out_fut = copy_socket_to_stdout(&mut sock_read, &mut stdout);
    tokio::pin!(in_fut);
    tokio::pin!(out_fut);

    tokio::select! {
        in_res = &mut in_fut => {
            // A named pipe cannot be half-closed: the endpoint would never see our EOF,
            // so waiting for its last replies would never end. Unix drains them.
            if cfg!(windows) {
                return in_res;
            }
            let out_res = (&mut out_fut).await;
            in_res.and(out_res)
        }
        out_res = &mut out_fut => {
            out_res
        }
    }
}

async fn copy_stdin_to_socket(
    stdin: &mut tokio::io::Stdin,
    sock_write: &mut WriteHalf,
) -> anyhow::Result<()> {
    let mut buf = vec![0u8; BRIDGE_BUF_BYTES];
    loop {
        let n = stdin.read(&mut buf).await.context("failed to read stdin")?;
        if n == 0 {
            let _ = sock_write.shutdown().await;
            return Ok(());
        }
        if let Err(err) = sock_write.write_all(&buf[..n]).await {
            if is_peer_closed(&err) {
                return Ok(());
            }
            return Err(err).context("failed to write to MCP socket");
        }
        if let Err(err) = sock_write.flush().await {
            if is_peer_closed(&err) {
                return Ok(());
            }
            return Err(err).context("failed to flush MCP socket");
        }
    }
}

async fn copy_socket_to_stdout(
    sock_read: &mut ReadHalf,
    stdout: &mut tokio::io::Stdout,
) -> anyhow::Result<()> {
    let mut buf = vec![0u8; BRIDGE_BUF_BYTES];
    loop {
        let n = match sock_read.read(&mut buf).await {
            Ok(0) => {
                stdout.flush().await.context("failed to flush stdout")?;
                return Ok(());
            }
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {
                stdout.flush().await.context("failed to flush stdout")?;
                return Ok(());
            }
            Err(err) => return Err(err).context("failed to read from MCP socket"),
        };
        stdout
            .write_all(&buf[..n])
            .await
            .context("failed to write to stdout")?;
        stdout.flush().await.context("failed to flush stdout")?;
    }
}

fn is_peer_closed(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
    )
}

//! Two-way byte copy with a connection-wide idle timeout.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split};
use tokio::time::timeout;

const CHUNK: usize = 16 * 1024;

/// Milliseconds since the relay started at which bytes last moved.
struct Activity {
    base: Instant,
    last_ms: AtomicU64,
}

impl Activity {
    fn touch(&self) {
        self.last_ms
            .store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    fn idle_for(&self) -> Duration {
        let now = self.base.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.last_ms.load(Ordering::Relaxed)))
    }
}

/// Copy both ways until both directions ended (EOF propagates as a half-close)
/// or nothing moved for `idle`.
pub(crate) async fn relay<A, B>(a: A, b: B, idle: Duration)
where
    A: AsyncRead + AsyncWrite,
    B: AsyncRead + AsyncWrite,
{
    let activity = Activity {
        base: Instant::now(),
        last_ms: AtomicU64::new(0),
    };
    let (a_read, a_write) = split(a);
    let (b_read, b_write) = split(b);
    // EOF finishes one direction; a timeout or I/O error cancels both.
    let _ = tokio::try_join!(
        copy(a_read, b_write, idle, &activity),
        copy(b_read, a_write, idle, &activity)
    );
}

async fn copy<R, W>(
    mut reader: R,
    mut writer: W,
    idle: Duration,
    activity: &Activity,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = match timeout(idle, reader.read(&mut buf)).await {
            // A one-way transfer can legitimately leave the reverse read idle.
            Err(_) if activity.idle_for() < idle => continue,
            result => result??,
        };
        if n == 0 {
            return timeout(idle, writer.shutdown()).await?;
        }
        activity.touch();
        let mut pending = &buf[..n];
        while !pending.is_empty() {
            // A slow peer making progress is not a stalled peer.
            let written = timeout(idle, writer.write(pending)).await??;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            activity.touch();
            pending = &pending[written..];
        }
    }
}

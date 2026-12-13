//! The real relay on 127.0.0.1 for other crates' end-to-end tests (feature `testing`), with a
//! [`Probe`] that records every binary frame the relay forwarded, so a test can assert that no
//! plaintext ever reached it.

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::config::Config;

/// Bytes of forwarded traffic kept for inspection.
const RECORD_CAP: usize = 32 * 1024 * 1024;
/// How long a restart waits for the old server to drain, then to take its port back.
const RESTART_WAIT: Duration = Duration::from_secs(10);

/// What the relay saw: the frames' bytes (host frames with their header), how many, and how
/// many rooms exist right now.
#[derive(Debug, Default)]
pub struct Probe {
    seen: Mutex<Vec<u8>>,
    frames: AtomicUsize,
    rooms: AtomicUsize,
}

impl Probe {
    pub(crate) fn frame(&self, bytes: &[u8]) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() + bytes.len() <= RECORD_CAP {
            seen.extend_from_slice(bytes);
        }
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn set_rooms(&self, rooms: usize) {
        self.rooms.store(rooms, Ordering::Relaxed);
    }
}

pub struct TestRelay {
    addr: SocketAddr,
    cfg: Config,
    probe: Arc<Probe>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<io::Result<()>>>,
}

impl TestRelay {
    /// The default limits, bound to a free loopback port.
    pub async fn start() -> io::Result<Self> {
        Self::start_with(|_| {}).await
    }

    /// `edit` adjusts the limits first (a short idle timeout, fewer devices ...).
    pub async fn start_with(edit: impl FnOnce(&mut Config)) -> io::Result<Self> {
        let probe = Arc::new(Probe::default());
        let mut cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            probe: Some(Arc::clone(&probe)),
            ..Config::default()
        };
        edit(&mut cfg);
        let listener = TcpListener::bind(cfg.bind).await?;
        let addr = listener.local_addr()?;
        cfg.bind = addr;
        let mut relay = Self {
            addr,
            cfg,
            probe,
            stop: None,
            task: None,
        };
        relay.launch(listener);
        Ok(relay)
    }

    fn launch(&mut self, listener: TcpListener) {
        let (stop, stopped) = oneshot::channel::<()>();
        self.stop = Some(stop);
        self.task = Some(tokio::spawn(crate::serve(
            listener,
            self.cfg.clone(),
            async {
                let _ = stopped.await;
            },
        )));
    }

    /// `ws://127.0.0.1:<port>/v1/relay`: valid as `remote.relay_url`.
    pub fn url(&self) -> String {
        format!("ws://{}/v1/relay", self.addr)
    }

    /// Every binary frame forwarded so far, both directions, concatenated.
    pub fn seen_bytes(&self) -> Vec<u8> {
        self.probe
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// How many binary frames the relay received.
    pub fn frames(&self) -> usize {
        self.probe.frames.load(Ordering::Relaxed)
    }

    /// Whether a room (so a host) exists right now.
    pub fn has_host(&self) -> bool {
        self.probe.rooms.load(Ordering::Relaxed) > 0
    }

    /// Stops the server, closing every connection and forgetting the rooms, and starts it
    /// again on the same port: what a relay restart looks like to its clients.
    pub async fn restart(&mut self) -> io::Result<()> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(RESTART_WAIT, task).await;
        }
        let listener = TcpListener::bind(self.addr).await?;
        self.launch(listener);
        Ok(())
    }
}

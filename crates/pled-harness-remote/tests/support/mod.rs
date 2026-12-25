//! Shared rig of the integration tests: the real relay, a host whose sessions are
//! echoed back, and waiting helpers.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_relay::testing::TestRelay;
use pled_harness_remote::slot::{Acceptor, PeerInfo};
use pled_harness_remote::{HostHandle, HostOptions, RemoteHost};
use pled_harness_types::{RemoteLinkState, RemoteStatus};
use tokio::io::DuplexStream;
use tokio::sync::watch;

pub struct Rig {
    pub relay: TestRelay,
    pub host: Option<RemoteHost>,
    pub handle: HostHandle,
    pub dir: tempfile::TempDir,
    /// Everyone the acceptor served.
    pub served: Arc<Mutex<Vec<PeerInfo>>>,
}

/// An acceptor that echoes every byte back.
pub fn echo_acceptor(served: Arc<Mutex<Vec<PeerInfo>>>) -> Acceptor {
    Arc::new(move |stream: DuplexStream, peer: PeerInfo| {
        served.lock().unwrap().push(peer);
        Box::pin(async move {
            let (mut reader, mut writer) = tokio::io::split(stream);
            let _ = tokio::io::copy(&mut reader, &mut writer).await;
        })
    })
}

impl Rig {
    pub async fn new(enabled: bool) -> Self {
        Self::on(TestRelay::start().await.unwrap(), enabled).await
    }

    /// A rig on a relay the test configured (limits, timers).
    pub async fn on(relay: TestRelay, enabled: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let served = Arc::new(Mutex::new(Vec::new()));
        let host = RemoteHost::spawn(
            HostOptions {
                dir: dir.path().join("remote"),
                enabled,
                relay_url: relay.url(),
                local_listen: None,
            },
            echo_acceptor(Arc::clone(&served)),
        )
        .unwrap();
        let handle = host.handle();
        Self {
            relay,
            host: Some(host),
            handle,
            dir,
            served,
        }
    }

    pub async fn connected() -> Self {
        let rig = Self::new(true).await;
        rig.wait_link(RemoteLinkState::Connected).await;
        rig
    }

    pub async fn wait_link(&self, state: RemoteLinkState) -> RemoteStatus {
        wait_for(&mut self.handle.subscribe(), |status| status.link == state).await
    }

    pub async fn finish(mut self) {
        if let Some(host) = self.host.take() {
            host.shutdown().await;
        }
    }
}

/// Waits (up to 15 s) until the status satisfies `done`.
pub async fn wait_for(
    rx: &mut watch::Receiver<RemoteStatus>,
    done: impl Fn(&RemoteStatus) -> bool,
) -> RemoteStatus {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            {
                let current = rx.borrow_and_update();
                if done(&current) {
                    return current.clone();
                }
            }
            rx.changed()
                .await
                .expect("the host dropped its status channel");
        }
    })
    .await
    .expect("timed out waiting for the host status")
}

pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

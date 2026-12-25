//! A client over a remote link (`Client::connect_stream`): what it does when re-dialling fails.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use pled_harness_client::{Client, ClientEvent, ClientOptions, Connector, EventReceiver};
use pled_harness_config::Paths;
use pled_harness_types::{Envelope, PROTOCOL_VERSION, Reply, Request, ServerMessage};
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

const WAIT: Duration = Duration::from_secs(10);

/// A daemon that answers the first `Hello` and then drops the link.
async fn hello_then_drop(stream: DuplexStream) {
    let (read, mut write) = tokio::io::split(stream);
    let mut line = String::new();
    BufReader::new(read)
        .read_line(&mut line)
        .await
        .expect("read the hello");
    let envelope: Envelope = serde_json::from_str(line.trim()).expect("a hello envelope");
    assert!(matches!(envelope.req, Request::Hello(_)));
    let reply = ServerMessage::Reply {
        id: envelope.id,
        reply: Reply::Hello {
            daemon_version: "t".into(),
            protocol: PROTOCOL_VERSION,
            pid: 1,
            host_name: None,
        },
    };
    let mut out = serde_json::to_string(&reply).expect("serialize");
    out.push('\n');
    write.write_all(out.as_bytes()).await.expect("write");
    write.flush().await.expect("flush");
}

/// A client whose link drops right after `Hello` and whose every re-dial fails with `kind`.
async fn lost_link(kind: io::ErrorKind) -> (Client, EventReceiver, Arc<AtomicUsize>) {
    let dials = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&dials);
    let connector = Connector::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        async move { Err::<DuplexStream, _>(io::Error::new(kind, "the host said no")) }
    });
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(hello_then_drop(theirs));
    let dir = tempdir().expect("tempdir");
    let mut opts = ClientOptions::new(Paths::under(dir.path()), "t");
    opts.spawn_daemon = false;
    opts.replace_outdated_daemon = false;
    let (client, events) = Client::connect_stream(ours, connector, opts)
        .await
        .expect("connect");
    (client, events, dials)
}

async fn next(events: &mut EventReceiver) -> Option<ClientEvent> {
    tokio::time::timeout(WAIT, events.recv())
        .await
        .expect("an event in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_redial_ends_the_client_with_the_reason() {
    let (client, mut events, dials) = lost_link(io::ErrorKind::PermissionDenied).await;
    let mut reasons = Vec::new();
    while let Some(event) = next(&mut events).await {
        if let ClientEvent::Disconnected { reason, .. } = event {
            reasons.push(reason);
        }
    }
    // The lost link first, then the refusal that ends it for good.
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(reasons[1].contains("the host said no"), "{reasons:?}");
    assert_eq!(dials.load(Ordering::SeqCst), 1);
    client.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn any_other_redial_failure_keeps_retrying() {
    let (client, mut events, dials) = lost_link(io::ErrorKind::Other).await;
    let mut attempts = 0;
    while attempts < 2 {
        match next(&mut events).await {
            Some(ClientEvent::Reconnecting { attempt, .. }) => attempts = attempt,
            Some(_) => {}
            None => panic!("the client gave up on a link that is only down"),
        }
    }
    assert!(dials.load(Ordering::SeqCst) >= 1);
    client.close().await;
}

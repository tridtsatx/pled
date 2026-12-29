//! Pending request cancellation and attach rollback.

use std::path::PathBuf;

use super::*;

#[test]
fn dropping_pending_request_removes_waiter_and_rolls_back_attach() {
    let lifecycle = Arc::new(LifecycleState::new(1));
    let attempt = lifecycle.begin_attach(
        Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        2,
        "key".into(),
    );
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let pending_attaches = Arc::new(Mutex::new(HashMap::new()));
    let (tx, _rx) = oneshot::channel();
    lock(&pending).insert(attempt.request_id, tx);
    lock(&pending_attaches).insert(attempt.request_id, attempt.clone());
    let guard = PendingRequestGuard::new(
        attempt.request_id,
        pending.clone(),
        pending_attaches.clone(),
        lifecycle.clone(),
        Some(attempt.clone()),
    );

    drop(guard);

    assert!(lock(&pending).is_empty());
    assert!(lock(&pending_attaches).is_empty());
    assert_eq!(lifecycle.desired_attach().unwrap().target, attempt.target);
    assert!(lifecycle.session().is_none());
}

#[tokio::test]
async fn oversized_request_is_rejected_without_disconnecting_client() {
    use pled_harness_config::Paths;
    use pled_harness_types::{PROTOCOL_VERSION, ServerMessage, message::ImageSource};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let (client_stream, server_stream) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(async move {
        let (r, mut w) = tokio::io::split(server_stream);
        let mut lines = BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let env: Envelope = serde_json::from_str(&line).expect("valid envelope");
            let reply = match env.req {
                Request::Hello(_) => Reply::Hello {
                    daemon_version: "test".into(),
                    protocol: PROTOCOL_VERSION,
                    pid: 1,
                    host_name: None,
                },
                Request::Ping => Reply::Pong,
                other => panic!("unexpected request reached server: {other:?}"),
            };
            let mut out =
                serde_json::to_string(&ServerMessage::Reply { id: env.id, reply }).unwrap();
            out.push('\n');
            w.write_all(out.as_bytes()).await.unwrap();
            w.flush().await.unwrap();
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let opts = crate::ClientOptions::new(Paths::under(dir.path()), "test");
    let connector = crate::Connector::new(|| async {
        Err::<tokio::io::DuplexStream, _>(std::io::Error::other("no reconnect"))
    });
    let (client, _events) = Client::connect_stream(client_stream, connector, opts)
        .await
        .expect("connected");

    // 2.5 MiB raw bytes serialize as a JSON array of decimal numbers well over 8 MiB.
    let huge = Request::UserMessage {
        text: "photos".into(),
        images: vec![ImageSource::Bytes {
            mime: "image/png".into(),
            data: vec![200u8; 2_500_000],
        }],
        message_id: None,
        attachments: Vec::new(),
        files: Vec::new(),
    };
    let err = client
        .request_inner(huge, RequestScope::Unscoped)
        .await
        .expect_err("oversized request must be refused");
    assert!(
        matches!(&err, ClientError::Daemon(msg) if msg.contains("wire limit")),
        "expected wire limit error, got {err:?}"
    );
    assert!(lock(&client.pending).is_empty());
    assert!(client.is_connected());
    assert!(matches!(
        client.request(Request::Ping).await,
        Ok(Reply::Pong)
    ));

    drop(client);
    let _ = server.await;
}

//! Input size limits.

use super::*;
use tokio::io::BufReader;

#[tokio::test]
async fn bounded_input_rejects_oversized_line() {
    let payload = vec![b'x'; MAX_NDJSON_LINE + 1];
    let mut reader = BufReader::new(payload.as_slice());
    let mut line = Vec::new();

    assert!(matches!(
        read_input_line(&mut reader, &mut line).await,
        Err(InputLineError::Overflow)
    ));
}

#[tokio::test]
async fn decode_request_enforces_envelope_validation() {
    use super::super::wire::{stop_wire_writer, wire_tests::test_wire};
    use pled_harness_types::{AttachEnvelope, Envelope, ServerMessage};

    let (wire, mut wire_rx, writer) = test_wire(4);
    let env = AttachEnvelope {
        envelope: Envelope {
            id: 42,
            req: Request::Ping,
        },
        idempotency_key: Some("k".repeat(pled_harness_types::IDEMPOTENCY_KEY_MAX_CHARS + 1)),
        history_limit: None,
        after_item_seq: None,
    };
    let line = serde_json::to_vec(&env).unwrap();
    let decoded = decode_request(Ok(()), &line, &wire).await.unwrap();
    assert!(decoded.is_none());
    let msg: ServerMessage = serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
    assert!(matches!(
        msg,
        ServerMessage::Reply {
            id: 42,
            reply: Reply::Error { .. }
        }
    ));
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn handshake_rejects_oversized_hello_fields() {
    use super::super::wire::{stop_wire_writer, wire_tests::test_wire};
    use pled_harness_types::{AttachEnvelope, Envelope, ServerMessage, ids::ClientId};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let paths = pled_harness_config::Paths::under(tmp.path());
    let store = pled_harness_store::Store::open_in_memory().unwrap();
    let control = ServerControl {
        shutdown: CancellationToken::new(),
        graceful_shutdown: CancellationToken::new(),
        connections: Arc::default(),
        app_version: "test".into(),
        pid: 1,
        host_name: Some("test-host".into()),
        paths,
        disconnected: Arc::default(),
        attach_store: store,
        remote: Default::default(),
        config_stamp: Default::default(),
    };
    let (wire, mut wire_rx, writer) = test_wire(4);
    let env = AttachEnvelope {
        envelope: Envelope {
            id: 1,
            req: Request::Hello(ClientHello {
                client_id: ClientId::new("c".repeat(200)),
                app_version: "1.0".into(),
                protocol: PROTOCOL_VERSION,
                frontend: None,
            }),
        },
        idempotency_key: None,
        history_limit: None,
        after_item_seq: None,
    };
    let mut line = serde_json::to_vec(&env).unwrap();
    line.push(b'\n');
    let mut reader = BufReader::new(line.as_slice());
    let mut buf = Vec::new();
    let writer_finished = CancellationToken::new();
    let res = handshake(
        &mut reader,
        &mut buf,
        &control,
        &writer_finished,
        &wire,
        false,
    )
    .await;
    assert!(res.is_none());
    let msg: ServerMessage = serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
    assert!(matches!(
        msg,
        ServerMessage::Reply {
            id: 1,
            reply: Reply::Error { .. }
        }
    ));
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn handshake_allows_v39_for_remote_only_and_rejects_v38() {
    use super::super::wire::{stop_wire_writer, wire_tests::test_wire};
    use pled_harness_types::{AttachEnvelope, Envelope, ServerMessage, ids::ClientId};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let control = ServerControl {
        shutdown: CancellationToken::new(),
        graceful_shutdown: CancellationToken::new(),
        connections: Arc::default(),
        app_version: "test".into(),
        pid: 1,
        host_name: Some("test-host".into()),
        paths: pled_harness_config::Paths::under(tmp.path()),
        disconnected: Arc::default(),
        attach_store: pled_harness_store::Store::open_in_memory().unwrap(),
        remote: Default::default(),
        config_stamp: Default::default(),
    };

    for (protocol, is_remote, expect_ok) in [
        (39, false, false),
        (39, true, true),
        (38, true, false),
        (PROTOCOL_VERSION, false, true),
    ] {
        let (wire, mut wire_rx, writer) = test_wire(4);
        let env = AttachEnvelope {
            envelope: Envelope {
                id: 7,
                req: Request::Hello(ClientHello {
                    client_id: ClientId::new("client-1"),
                    app_version: "1.3.1".into(),
                    protocol,
                    frontend: None,
                }),
            },
            idempotency_key: None,
            history_limit: None,
            after_item_seq: None,
        };
        let mut line = serde_json::to_vec(&env).unwrap();
        line.push(b'\n');
        let mut reader = BufReader::new(line.as_slice());
        let mut buf = Vec::new();
        let writer_finished = CancellationToken::new();
        let res = handshake(
            &mut reader,
            &mut buf,
            &control,
            &writer_finished,
            &wire,
            is_remote,
        )
        .await;
        assert_eq!(
            res.is_some(),
            expect_ok,
            "protocol={protocol} remote={is_remote}"
        );
        let msg: ServerMessage =
            serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
        if expect_ok {
            assert!(matches!(
                msg,
                ServerMessage::Reply {
                    id: 7,
                    reply: Reply::Hello {
                        protocol: got,
                        ..
                    }
                } if got == protocol
            ));
        } else {
            assert!(matches!(
                msg,
                ServerMessage::Reply {
                    id: 7,
                    reply: Reply::Error { .. }
                }
            ));
        }
        stop_wire_writer(wire, writer).await;
    }
}

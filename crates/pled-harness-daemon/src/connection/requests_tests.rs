//! Attachment generation fences for queued and running requests.

use super::super::wire::{stop_wire_writer, wire_tests::test_wire};
use super::*;
use pled_harness_types::ServerMessage;

#[test]
fn attachment_lease_is_released_on_every_transition() {
    let generation = Arc::new(AtomicU64::new(0));
    let mut lease = CancellationToken::new();
    let alive = CancellationToken::new();

    assert!(attachment_lease_held(&generation, &lease, &alive, true, 0));

    advance_attachment(&generation, &mut lease);
    assert!(!attachment_lease_held(&generation, &lease, &alive, true, 0));
    assert!(attachment_lease_held(&generation, &lease, &alive, true, 1));
    assert!(attachment_lease_held(&generation, &lease, &alive, false, 0));

    let cancelled_shutdown = CancellationToken::new();
    cancelled_shutdown.cancel();
    assert!(!attachment_lease_held(
        &generation,
        &lease,
        &cancelled_shutdown,
        true,
        1
    ));

    lease.cancel();
    assert!(!attachment_lease_held(&generation, &lease, &alive, true, 1));
}

#[tokio::test]
async fn stale_inflight_result_is_fenced_by_generation() {
    let (wire, mut wire_rx, writer) = test_wire(4);
    let result = Some(Ok(RequestResult {
        id: 7,
        generation: 3,
        session_bound: true,
        reply: Some(Reply::Pong),
    }));

    assert!(send_request_result(&wire, result, 4).await);
    let message: ServerMessage =
        serde_json::from_str(wire_rx.recv().await.unwrap().trim()).unwrap();
    assert!(matches!(
        message,
        ServerMessage::Reply {
            id: 7,
            reply: Reply::Error { message }
        } if message.contains("cancelled")
    ));
    stop_wire_writer(wire, writer).await;
}

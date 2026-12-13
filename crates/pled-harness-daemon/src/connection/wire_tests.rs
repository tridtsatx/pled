//! Wire budgets, resync priority, batching and writer shutdown.

use super::*;
use pled_harness_types::state::ToastLevel;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

fn wire_channel(
    capacity: usize,
    budget: usize,
) -> (WireSender, mpsc::Receiver<OutboundLine>, mpsc::Receiver<()>) {
    let (tx, data_rx) = mpsc::channel(capacity);
    let (resync, resync_rx) = ResyncControl::new();
    let wire = WireSender {
        remote: false,
        tx,
        resync,
        budget: Arc::new(Semaphore::new(budget)),
        shutdown: CancellationToken::new(),
        lifecycle: CancellationToken::new(),
    };
    (wire, data_rx, resync_rx)
}

pub(in crate::connection) fn test_wire(
    capacity: usize,
) -> (WireSender, mpsc::Receiver<String>, JoinHandle<()>) {
    let (wire, data_rx, resync_rx) = wire_channel(capacity, WIRE_PERMIT_BUDGET);
    let writer_resync = wire.resync.clone();
    let lifecycle = wire.lifecycle.clone();
    let (wire_writer, wire_reader) = tokio::io::duplex(64 * 1024);
    let (line_tx, wire_rx) = mpsc::channel(capacity);
    let line_reader = tokio::spawn(async move {
        let mut lines = BufReader::new(wire_reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if line_tx.send(line).await.is_err() {
                break;
            }
        }
    });
    let writer = spawn_wire_writer(
        wire_writer,
        data_rx,
        writer_resync,
        resync_rx,
        lifecycle,
        CancellationToken::new(),
    );
    let tasks = tokio::spawn(async move {
        let _ = writer.await;
        line_reader.abort();
        let _ = line_reader.await;
    });
    (wire, wire_rx, tasks)
}

/// A shutdown reply is produced *after* the shutdown it answers was
/// requested, so it must not be gated on the shutdown token. Deterministic
/// version of the race the daemon integration test only hits under load.
#[tokio::test]
async fn the_final_line_is_sent_even_when_shutdown_is_already_cancelled() {
    let (wire, mut lines, tasks) = test_wire(4);
    wire.shutdown.cancel();

    assert!(
        wire.send_line_final("last line\n".to_string()).await,
        "the final line must be delivered, not refused by the shutdown token"
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), lines.recv())
            .await
            .expect("final line never reached the wire"),
        Some("last line".to_string())
    );
    stop_wire_writer(wire, tasks).await;
}

/// The writer task must not tear itself down on the server-wide shutdown
/// token: it owns the last line of the connection, and that line is
/// enqueued after the shutdown was requested. Only `lifecycle` stops it.
#[tokio::test]
async fn the_writer_task_ignores_the_server_shutdown_token() {
    let (data_tx, data_rx) = mpsc::channel::<OutboundLine>(4);
    let (resync, resync_rx) = ResyncControl::new();
    let shutdown = CancellationToken::new();
    let lifecycle = CancellationToken::new();
    let budget = Arc::new(Semaphore::new(WIRE_PERMIT_BUDGET));
    let (wire_writer, wire_reader) = tokio::io::duplex(64 * 1024);
    let writer = spawn_wire_writer(
        wire_writer,
        data_rx,
        resync,
        resync_rx,
        lifecycle.clone(),
        CancellationToken::new(),
    );

    async fn enqueue_line(
        budget: Arc<Semaphore>,
        data_tx: mpsc::Sender<OutboundLine>,
        text: &'static str,
    ) -> oneshot::Receiver<bool> {
        let (written_tx, written_rx) = oneshot::channel();
        let permit = budget
            .acquire_many_owned(wire_permits(text.len()))
            .await
            .unwrap();
        data_tx
            .send(OutboundLine {
                text: text.to_string(),
                written: Some(written_tx),
                permit,
            })
            .await
            .unwrap();
        written_rx
    }

    // Cancel first, then enqueue: the writer is already parked in its
    // select with the shutdown token cancelled and must still take the line.
    shutdown.cancel();
    let mut reader = BufReader::new(wire_reader);
    let mut received = String::new();
    for text in ["first\n", "last\n"] {
        let written_rx = enqueue_line(Arc::clone(&budget), data_tx.clone(), text).await;
        assert!(
            tokio::time::timeout(Duration::from_secs(2), written_rx)
                .await
                .unwrap_or_else(|_| panic!("{text:?} was dropped after shutdown"))
                .unwrap(),
            "{text:?} must be written after the shutdown token was cancelled"
        );
        reader.read_line(&mut received).await.unwrap();
        assert_eq!(received, text);
        received.clear();
    }

    // Only the connection-scoped token stops the writer.
    lifecycle.cancel();
    tokio::time::timeout(Duration::from_secs(2), writer)
        .await
        .expect("the writer ignored its lifecycle token")
        .unwrap();
}

/// Counts `poll_write` calls; everything written lands in one buffer.
#[derive(Clone, Default)]
struct CountingWriter(Arc<Mutex<(Vec<u8>, usize)>>);

impl AsyncWrite for CountingWriter {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let mut inner = self.0.lock().unwrap();
        inner.0.extend_from_slice(buf);
        inner.1 += 1;
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn queued_lines_share_one_write_and_each_is_acknowledged() {
    let (wire, data_rx, resync_rx) = wire_channel(16, WIRE_PERMIT_BUDGET);
    let mut acks = Vec::new();
    let mut expected = String::new();
    for n in 0..5 {
        let text = format!("line-{n}\n");
        expected.push_str(&text);
        let (written_tx, written_rx) = oneshot::channel();
        let permit = wire.try_reserve_outbound(text.len()).unwrap();
        wire.tx
            .try_send(OutboundLine {
                text,
                written: Some(written_tx),
                permit,
            })
            .unwrap_or_else(|_| panic!("queue full"));
        acks.push(written_rx);
    }
    let sink = CountingWriter::default();
    let writer = spawn_wire_writer(
        sink.clone(),
        data_rx,
        wire.resync.clone(),
        resync_rx,
        wire.lifecycle.clone(),
        CancellationToken::new(),
    );
    for ack in acks {
        let written = tokio::time::timeout(Duration::from_secs(1), ack)
            .await
            .expect("a batched line was never acknowledged")
            .unwrap();
        assert!(written);
    }
    {
        let inner = sink.0.lock().unwrap();
        assert_eq!(String::from_utf8(inner.0.clone()).unwrap(), expected);
        assert_eq!(inner.1, 1, "the queued lines were written one by one");
    }
    // Every permit went back to the budget after the flush.
    assert_eq!(wire.budget.available_permits(), WIRE_PERMIT_BUDGET);
    stop_wire_writer(wire, writer).await;
}

#[test]
fn resync_signal_coalesces_to_latest_sequence() {
    let (control, mut wake) = ResyncControl::new();
    control.signal(Some(4));
    control.signal(Some(9));

    assert_eq!(control.take(), Some(Some(9)));
    assert!(wake.try_recv().is_ok());
    assert!(wake.try_recv().is_err());
}

#[tokio::test]
async fn resync_priority_does_not_starve_wire_data() {
    let (wire, mut wire_rx, writer) = test_wire(64);
    let producer_wire = wire.clone();
    let producer = tokio::spawn(async move {
        for seq in 1..=(MAX_CONTROL_BURST * 128) as u64 {
            producer_wire.request_resync(Some(seq));
            tokio::task::yield_now().await;
        }
    });
    let event_wire = wire.clone();
    let dropped_events = Arc::new(AtomicUsize::new(0));
    let send = tokio::spawn(async move {
        event_wire
            .send_event(
                10_000,
                Event::Toast {
                    level: ToastLevel::Info,
                    title: "data".into(),
                    detail: None,
                },
                &dropped_events,
            )
            .await
    });

    let mut saw_event = false;
    while !saw_event {
        let line = tokio::time::timeout(Duration::from_secs(2), wire_rx.recv())
            .await
            .expect("wire data was starved by resync control")
            .unwrap();
        let message: ServerMessage = serde_json::from_str(line.trim()).unwrap();
        saw_event = matches!(
            message,
            ServerMessage::Event {
                seq: 10_000,
                event: Event::Toast { .. }
            }
        );
    }
    producer.await.unwrap();
    assert!(send.await.unwrap());
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn lossy_wire_overflow_requests_resync() {
    let (tx, _rx) = mpsc::channel(1);
    let (resync, _resync_rx) = ResyncControl::new();
    let wire = WireSender {
        remote: false,
        tx,
        resync,
        budget: Arc::new(Semaphore::new(WIRE_PERMIT_BUDGET)),
        shutdown: CancellationToken::new(),
        lifecycle: CancellationToken::new(),
    };
    let dropped_events = AtomicUsize::new(0);

    for seq in 1..=2 {
        assert!(
            wire.send_event(
                seq,
                Event::TextDelta {
                    agent: pled_harness_types::AgentId::main(),
                    item_seq: 1,
                    text: "delta".into(),
                },
                &dropped_events,
            )
            .await
        );
    }

    assert_eq!(dropped_events.load(Ordering::Relaxed), 1);
    assert_eq!(wire.resync.take(), Some(Some(2)));
}

#[tokio::test]
async fn writer_failure_signals_connection_lifecycle() {
    let (wire, data_rx, resync_rx) = wire_channel(4, WIRE_PERMIT_BUDGET);
    let finished = CancellationToken::new();
    let (writer_end, peer) = tokio::io::duplex(64);
    drop(peer);
    let writer = spawn_wire_writer(
        writer_end,
        data_rx,
        wire.resync.clone(),
        resync_rx,
        wire.lifecycle.clone(),
        finished.clone(),
    );

    assert!(!wire.send_reply(1, Reply::Ok).await);
    tokio::time::timeout(Duration::from_secs(1), finished.cancelled())
        .await
        .expect("writer termination was not propagated");
    tokio::time::timeout(Duration::from_secs(1), writer)
        .await
        .expect("writer task did not finish")
        .expect("writer task panicked");
}

#[tokio::test(start_paused = true)]
async fn blocked_reader_backpressures_replies_and_resyncs_on_byte_overflow() {
    let (writer, peer) = tokio::io::duplex(64 * 1024);
    let (wire, task) = start_wire_writer(
        writer,
        false,
        CancellationToken::new(),
        CancellationToken::new(),
    );
    let mut reader = BufReader::new(peer);
    let dropped = AtomicUsize::new(0);
    let delta = |len| Event::TextDelta {
        agent: pled_harness_types::AgentId::main(),
        item_seq: 1,
        text: "x".repeat(len),
    };
    let overhead = serde_json::to_string(&ServerMessage::Event {
        seq: 1,
        event: delta(0),
    })
    .unwrap()
    .len();

    // Leave 512 bytes free. The next JSON fits exactly, but its newline does not.
    let first_len = 8 * 1024 * 1024 - 512;
    assert!(
        wire.send_event(1, delta(first_len - overhead - 1), &dropped)
            .await
    );
    tokio::time::timeout(Duration::from_secs(1), reader.fill_buf())
        .await
        .expect("writer never started the first line")
        .unwrap();
    let free_slots = wire.tx.capacity();
    assert!(free_slots > 0);
    assert!(wire.send_event(2, delta(512 - overhead), &dropped).await);
    assert_eq!(dropped.load(Ordering::Relaxed), 1);

    let mut reply = tokio::spawn({
        let wire = wire.clone();
        async move {
            wire.send_reply(
                3,
                Reply::Error {
                    message: "x".repeat(1024),
                },
            )
            .await
        }
    });
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut reply)
            .await
            .is_err()
    );
    // Waiting only for the write acknowledgement would already cost a queue slot.
    assert_eq!(wire.tx.capacity(), free_slots);

    tokio::time::timeout(Duration::from_secs(1), async {
        assert_eq!(
            reader.read_until(b'\n', &mut Vec::new()).await.unwrap(),
            first_len
        );
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert!(matches!(
            serde_json::from_str::<ServerMessage>(&line).unwrap(),
            ServerMessage::Resync {
                current_seq: Some(2)
            }
        ));
        assert!(reply.await.unwrap());
    })
    .await
    .expect("draining the first line did not unblock resync and reply");
    stop_wire_writer(wire, task).await;
}

#[tokio::test(start_paused = true)]
async fn maximum_legal_reply_with_newline_uses_the_entire_wire_budget() {
    let (writer, peer) = tokio::io::duplex(64 * 1024);
    let (wire, task) = start_wire_writer(
        writer,
        false,
        CancellationToken::new(),
        CancellationToken::new(),
    );
    let mut reader = BufReader::new(peer);
    let reply = |len| Reply::Error {
        message: "x".repeat(len),
    };
    let overhead = wire.reply_line(1, reply(0)).unwrap().len();
    let send = wire.send_reply_final(1, reply(MAX_NDJSON_LINE - overhead));
    let receive = async {
        reader.fill_buf().await.unwrap();
        let dropped = AtomicUsize::new(0);
        let delta = Event::TextDelta {
            agent: pled_harness_types::AgentId::main(),
            item_seq: 1,
            text: "delta".into(),
        };
        assert!(wire.send_event(2, delta, &dropped).await);
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
        assert_eq!(
            reader.read_until(b'\n', &mut Vec::new()).await.unwrap(),
            MAX_NDJSON_LINE + 1
        );
    };
    let (written, ()) = tokio::time::timeout(Duration::from_secs(1), async {
        tokio::join!(send, receive)
    })
    .await
    .expect("the largest legal reply waited forever for its newline permit");
    assert!(written);
    stop_wire_writer(wire, task).await;
}

#[tokio::test(start_paused = true)]
async fn second_reply_waits_for_the_first_one_to_leave_the_budget() {
    let (wire, mut data_rx, _resync_rx) = wire_channel(8, 1);
    let first = tokio::spawn({
        let wire = wire.clone();
        async move { wire.send_reply(1, Reply::Ok).await }
    });
    let queued_first = tokio::time::timeout(Duration::from_secs(1), data_rx.recv())
        .await
        .expect("first reply was never queued")
        .expect("first reply was dropped");
    let second = tokio::spawn({
        let wire = wire.clone();
        async move { wire.send_reply(2, Reply::Pong).await }
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(50), data_rx.recv())
            .await
            .is_err(),
        "second reply was queued past the wire budget"
    );

    drop(queued_first);
    let queued_second = tokio::time::timeout(Duration::from_secs(1), data_rx.recv())
        .await
        .expect("second reply was never queued after the budget was released")
        .expect("second reply was dropped");
    assert!(queued_second.text.contains("\"id\":2"));

    assert!(!first.await.expect("first reply task panicked"));
    assert!(!second.is_finished());
    second.abort();
}

#[tokio::test]
async fn lossy_delta_is_dropped_when_the_wire_budget_is_gone() {
    let first_delta = Event::TextDelta {
        agent: pled_harness_types::AgentId::main(),
        item_seq: 1,
        text: "x".repeat(WIRE_PERMIT_GRANULARITY),
    };
    let budget = wire_permits(
        serde_json::to_string(&ServerMessage::Event {
            seq: 1,
            event: first_delta.clone(),
        })
        .unwrap()
        .len()
            + 1,
    );
    let (wire, mut data_rx, _resync_rx) = wire_channel(8, usize::try_from(budget).unwrap());
    let dropped_events = AtomicUsize::new(0);

    assert!(wire.send_event(1, first_delta, &dropped_events).await);
    let queued = data_rx.try_recv().expect("first delta was not queued");
    assert!(
        wire.send_event(
            2,
            Event::TextDelta {
                agent: pled_harness_types::AgentId::main(),
                item_seq: 2,
                text: "x".repeat(WIRE_PERMIT_GRANULARITY),
            },
            &dropped_events,
        )
        .await
    );

    assert_eq!(dropped_events.load(Ordering::Relaxed), 1);
    assert_eq!(wire.resync.take(), Some(Some(2)));
    drop(queued);
}

#[tokio::test]
async fn oversized_reply_becomes_a_bounded_error() {
    let (wire, mut wire_rx, writer) = test_wire(4);

    assert!(
        wire.send_reply(
            9,
            Reply::Error {
                message: "x".repeat(MAX_OUTBOUND_LINE + 1)
            }
        )
        .await
    );

    let line = tokio::time::timeout(Duration::from_secs(1), wire_rx.recv())
        .await
        .expect("bounded error reply was not written")
        .expect("bounded error reply was dropped");
    assert!(line.len() <= MAX_OUTBOUND_LINE);
    let message: ServerMessage = serde_json::from_str(line.trim()).unwrap();
    assert!(
        matches!(message, ServerMessage::Reply { id: 9, reply: Reply::Error { message } } if message.contains("wire limit"))
    );
    stop_wire_writer(wire, writer).await;
}

#[tokio::test]
async fn oversized_events_are_dropped_and_request_resync() {
    let (wire, mut data_rx, _resync_rx) = wire_channel(4, WIRE_PERMIT_BUDGET);
    let dropped_events = AtomicUsize::new(0);
    let payload = "x".repeat(MAX_OUTBOUND_LINE + 1);

    assert!(
        wire.send_event(
            3,
            Event::TextDelta {
                agent: pled_harness_types::AgentId::main(),
                item_seq: 1,
                text: payload.clone(),
            },
            &dropped_events,
        )
        .await
    );
    assert!(
        wire.send_event(
            4,
            Event::Toast {
                level: ToastLevel::Info,
                title: "oversized".into(),
                detail: Some(payload),
            },
            &dropped_events,
        )
        .await
    );

    assert_eq!(dropped_events.load(Ordering::Relaxed), 2);
    assert_eq!(wire.resync.take(), Some(Some(4)));
    assert!(data_rx.try_recv().is_err());
}

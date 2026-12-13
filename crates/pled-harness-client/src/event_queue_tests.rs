//! Queue capacity and retention of non-replaceable events.

use super::*;
use pled_harness_types::Event;

#[test]
fn event_queue_enforces_byte_limit_without_unbounded_allocation() {
    let cancel = CancellationToken::new();
    let (sink, mut receiver) = EventSink::channel(cancel);
    let context = ClientEventContext::unscoped();
    let payload = "x".repeat(EVENT_QUEUE_BYTE_LIMIT - 4096);
    assert!(sink.emit(ClientEvent::Event {
        context: context.clone(),
        seq: 1,
        event: Event::Toast {
            level: pled_harness_types::state::ToastLevel::Info,
            title: "large".into(),
            detail: Some(payload),
        },
    }));
    assert!(!sink.emit(ClientEvent::Event {
        context,
        seq: 2,
        event: Event::Toast {
            level: pled_harness_types::state::ToastLevel::Info,
            title: "overflow".into(),
            detail: Some("x".repeat(EVENT_QUEUE_BYTE_LIMIT / 4)),
        },
    }));
    let mut saw_control = false;
    let reason = loop {
        match receiver.try_recv() {
            Some(ClientEvent::Disconnected { reason, .. }) => break reason,
            Some(ClientEvent::Event {
                event: Event::Toast { .. },
                ..
            }) => saw_control = true,
            Some(_) => {}
            None => panic!("event queue closed without overflow notification"),
        }
    };
    assert!(saw_control);
    assert_eq!(reason, "client event queue overflow");
    assert!(receiver.try_recv().is_none());
}

#[test]
fn login_url_stage_survives_later_progress() {
    use pled_harness_types::LoginStage;
    let (sink, mut receiver) = EventSink::channel(CancellationToken::new());
    let progress = |seq, stage| ClientEvent::Event {
        context: ClientEventContext::unscoped(),
        seq,
        event: Event::LoginProgress {
            provider: "devin".into(),
            stage,
        },
    };
    let url = LoginStage::OpenUrl {
        url: "https://app.devin.ai/auth/cli/continue".into(),
        opened: false,
    };
    assert!(sink.emit(progress(1, url.clone())));
    assert!(sink.emit(progress(2, LoginStage::Waiting)));
    assert!(sink.emit(progress(3, LoginStage::Exchanging)));

    let mut stages = Vec::new();
    while let Some(ClientEvent::Event {
        event: Event::LoginProgress { stage, .. },
        ..
    }) = receiver.try_recv()
    {
        stages.push(stage);
    }
    // The URL is kept; Waiting is still coalesced into Exchanging.
    assert_eq!(stages, vec![url, LoginStage::Exchanging]);
}

//! Forward global and session events, recovering after lag and fencing snapshots.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use pled_harness_core::Core;
use pled_harness_types::{Event, Reply, SessionId, SessionSnapshot};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};

use super::MAX_CONTROL_BURST;
use super::wire::{ResyncControl, WireSender};

/// At most one project per connection. Switch in wire order, not request completion order.
pub(super) fn watch_memory(
    watch: &mut Option<(PathBuf, AbortHandle)>,
    cwd: &Path,
    core: &Arc<Core>,
    wire: &WireSender,
    dropped_events: &Arc<AtomicUsize>,
    tasks: &mut JoinSet<()>,
) {
    if watch.as_ref().is_some_and(|(project, _)| project == cwd) {
        return;
    }
    if let Some((_, previous)) = watch.take() {
        previous.abort();
    }
    let mut updates = core.watch_memory(cwd.to_owned());
    let core = core.clone();
    let wire = wire.clone();
    let dropped = dropped_events.clone();
    let task = tasks.spawn(async move {
        while let Some(status) = updates.changed(&core).await {
            let seq = status.revision;
            if !wire
                .send_event(seq, Event::MemoryStatus(Box::new(status)), &dropped)
                .await
            {
                break;
            }
        }
    });
    *watch = Some((cwd.to_owned(), task));
}

pub(super) fn spawn_global_forwarder(
    core: &Arc<Core>,
    wire: &WireSender,
    dropped_events: &Arc<AtomicUsize>,
) -> JoinHandle<()> {
    let mut global_rx = core.subscribe_global();
    let event_wire = wire.clone();
    let dropped_events = dropped_events.clone();
    let global_core = Arc::clone(core);
    tokio::spawn(async move {
        let mut last_seq = 0;
        loop {
            match global_rx.recv().await {
                Ok((seq, event)) => {
                    last_seq = seq;
                    if !event_wire.send_event(seq, event, &dropped_events).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    log::warn!("global event receiver lagged by {count} events");
                    if !recover_global(
                        &mut global_rx,
                        &event_wire,
                        &dropped_events,
                        &mut last_seq,
                        || authoritative_global_events(&global_core),
                    )
                    .await
                    {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

fn authoritative_global_events(core: &Core) -> Vec<Event> {
    let mut events = Vec::new();
    if let Reply::AuthStatus { providers } = core.handle_list_auth_sync() {
        events.extend(providers.into_iter().map(Event::AuthUpdated));
    }
    events.extend(core.session_ids().into_iter().filter_map(|session_id| {
        let session = core.session(&session_id)?;
        let needs_input =
            !session.permissions.pending().is_empty() || !session.questions.pending().is_empty();
        let running = session
            .agents
            .read()
            .map(|agents| agents.values().any(|agent| agent.is_running()))
            .unwrap_or_else(|poisoned| {
                poisoned
                    .into_inner()
                    .values()
                    .any(|agent| agent.is_running())
            });
        let status = if needs_input {
            pled_harness_types::SessionStatusKind::NeedsInput
        } else if running {
            pled_harness_types::SessionStatusKind::Working
        } else if session.meta().first_prompt.is_some() {
            pled_harness_types::SessionStatusKind::Done
        } else {
            pled_harness_types::SessionStatusKind::Idle
        };
        Some(Event::SessionStatus {
            session: session_id,
            status,
        })
    }));
    events
}

async fn recover_global<F>(
    receiver: &mut broadcast::Receiver<(u64, Event)>,
    wire: &WireSender,
    dropped_events: &AtomicUsize,
    last_seq: &mut u64,
    mut recovery_events: F,
) -> bool
where
    F: FnMut() -> Vec<Event>,
{
    loop {
        match receiver.try_recv() {
            Ok((seq, event)) => {
                *last_seq = seq;
                if !wire.send_event(seq, event, dropped_events).await {
                    return false;
                }
            }
            Err(broadcast::error::TryRecvError::Lagged(count)) => {
                log::warn!("global event receiver remained behind by {count} events");
            }
            Err(broadcast::error::TryRecvError::Empty) => break,
            Err(broadcast::error::TryRecvError::Closed) => return false,
        }
    }
    for event in recovery_events() {
        *last_seq = last_seq.saturating_add(1);
        if !wire.send_event(*last_seq, event, dropped_events).await {
            return false;
        }
    }
    wire.request_resync(None);
    true
}

const SESSION_FORWARD_EVENT_CAP: usize = 1024;

enum QueueEventResult {
    Queued,
    Full,
    Closed,
}

fn queue_event(
    event_tx: &mpsc::Sender<(u64, Event)>,
    control: &ResyncControl,
    seq: u64,
    event: Event,
) -> QueueEventResult {
    match event_tx.try_send((seq, event)) {
        Ok(()) => QueueEventResult::Queued,
        Err(mpsc::error::TrySendError::Full(_)) => {
            control.signal(Some(seq));
            QueueEventResult::Full
        }
        Err(mpsc::error::TrySendError::Closed(_)) => QueueEventResult::Closed,
    }
}

pub(super) struct SessionForwarder {
    receiver: tokio::task::JoinHandle<()>,
    sender: tokio::task::JoinHandle<()>,
}

impl SessionForwarder {
    pub(super) async fn stop(self) {
        self.sender.abort();
        self.receiver.abort();
        let _ = self.sender.await;
        let _ = self.receiver.await;
    }
}

enum ForwarderWake {
    Control(Option<()>),
    Event(Option<Box<(u64, Event)>>),
}

/// Minimum spacing between flushes of coalesced `AgentUpdated` events of agents
/// the connection did not subscribe to (2 Hz).
const COALESCE_INTERVAL: Duration = Duration::from_millis(500);

/// When the coalesced `AgentUpdated` events go out (see [`crate::interest::Router`]).
#[derive(Clone, Copy)]
enum FlushPlan {
    /// Nothing held.
    Idle,
    /// Held updates go out at this instant.
    At(tokio::time::Instant),
    /// The timer fired with no filtered seq to carry them: the next one flushes. No
    /// timer runs meanwhile, so an idle session stays idle.
    NextHole,
}

async fn flush_deadline(plan: FlushPlan) {
    match plan {
        FlushPlan::At(at) => tokio::time::sleep_until(at).await,
        FlushPlan::Idle | FlushPlan::NextHole => std::future::pending().await,
    }
}

/// Queue the coalesced updates that fit. Returns false once the sender task is gone.
fn queue_flushed(
    event_tx: &mpsc::Sender<(u64, Event)>,
    control: &ResyncControl,
    router: &mut crate::interest::Router,
) -> bool {
    for (seq, event) in router.flush() {
        if matches!(
            queue_event(event_tx, control, seq, event),
            QueueEventResult::Closed
        ) {
            return false;
        }
    }
    true
}

fn spawn_session_forwarder(
    mut receiver: broadcast::Receiver<(u64, Event)>,
    snapshot_seq: watch::Receiver<Option<u64>>,
    barrier: watch::Receiver<bool>,
    wire: WireSender,
    dropped_events: Arc<AtomicUsize>,
    interest: crate::interest::SharedInterest,
) -> SessionForwarder {
    let (control, mut control_rx) = ResyncControl::new();
    let sender_control = control.clone();
    let (event_tx, mut event_rx) = mpsc::channel(SESSION_FORWARD_EVENT_CAP);
    let receiver_task = tokio::spawn(async move {
        let mut deferred_event: Option<(u64, Event)> = None;
        // `Subscribe` filtering and 2 Hz coalescing of other agents' `AgentUpdated`;
        // the flush timer exists only while an update is held.
        let mut router = crate::interest::Router::new(interest);
        let mut flush = FlushPlan::Idle;
        'events: loop {
            let next = match deferred_event.take() {
                Some(event) => Ok(event),
                None => tokio::select! {
                    () = flush_deadline(flush) => {
                        if !queue_flushed(&event_tx, &control, &mut router) {
                            break 'events;
                        }
                        flush = if router.has_held() {
                            FlushPlan::NextHole
                        } else {
                            FlushPlan::Idle
                        };
                        continue 'events;
                    }
                    received = receiver.recv() => received,
                },
            };
            match next {
                Ok((seq, event)) => {
                    let Some((seq, event)) = router.route(seq, event) else {
                        if matches!(flush, FlushPlan::NextHole) {
                            if !queue_flushed(&event_tx, &control, &mut router) {
                                break;
                            }
                            flush = FlushPlan::Idle;
                        }
                        if router.has_held() && matches!(flush, FlushPlan::Idle) {
                            flush = FlushPlan::At(tokio::time::Instant::now() + COALESCE_INTERVAL);
                        }
                        continue;
                    };
                    if matches!(
                        queue_event(&event_tx, &control, seq, event),
                        QueueEventResult::Closed
                    ) {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    log::warn!("session event receiver lagged by {count} events");
                    router.reset();
                    flush = FlushPlan::Idle;
                    loop {
                        match receiver.try_recv() {
                            Ok((seq, event)) => {
                                control.signal(Some(seq));
                                deferred_event = Some((seq, event));
                                break;
                            }
                            Err(broadcast::error::TryRecvError::Lagged(count)) => {
                                log::warn!(
                                    "session event receiver remained behind by {count} events"
                                );
                            }
                            Err(broadcast::error::TryRecvError::Empty) => {
                                control.signal(None);
                                break;
                            }
                            Err(broadcast::error::TryRecvError::Closed) => break 'events,
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    let sender_task = tokio::spawn(async move {
        let mut snapshot_seq = snapshot_seq;
        let snapshot_seq = loop {
            if let Some(snapshot_seq) = *snapshot_seq.borrow() {
                break snapshot_seq;
            }
            if snapshot_seq.changed().await.is_err() {
                return;
            }
        };
        let mut barrier = barrier;
        if !*barrier.borrow() && barrier.changed().await.is_err() {
            return;
        }
        while control_rx.try_recv().is_ok() {
            let Some(current_seq) = sender_control.take() else {
                continue;
            };
            wire.request_resync(current_seq);
        }
        let mut control_open = true;
        let mut event_open = true;
        let mut control_streak = 0;
        while control_open || event_open {
            let wake = if control_streak < MAX_CONTROL_BURST {
                tokio::select! {
                    biased;
                    control = control_rx.recv(), if control_open => ForwarderWake::Control(control),
                    next = event_rx.recv(), if event_open => ForwarderWake::Event(next.map(Box::new)),
                }
            } else {
                tokio::select! {
                    biased;
                    next = event_rx.recv(), if event_open => ForwarderWake::Event(next.map(Box::new)),
                    control = control_rx.recv(), if control_open => ForwarderWake::Control(control),
                }
            };
            match wake {
                ForwarderWake::Control(Some(())) => {
                    let Some(current_seq) = sender_control.take() else {
                        continue;
                    };
                    wire.request_resync(current_seq);
                    control_streak += 1;
                }
                ForwarderWake::Control(None) => control_open = false,
                ForwarderWake::Event(Some(next)) => {
                    let (seq, event) = *next;
                    if seq <= snapshot_seq {
                        continue;
                    }
                    if !wire.send_event(seq, event, &dropped_events).await {
                        break;
                    }
                    control_streak = 0;
                }
                ForwarderWake::Event(None) => event_open = false,
            }
        }
    });
    SessionForwarder {
        receiver: receiver_task,
        sender: sender_task,
    }
}

/// Subscribe before taking the snapshot; hold deltas until the attach reply is sent.
pub(super) async fn subscribe_session(
    core: &Core,
    session_id: &SessionId,
    wire: &WireSender,
    dropped_events: &Arc<AtomicUsize>,
    interest: &crate::interest::SharedInterest,
) -> Result<(SessionForwarder, watch::Sender<bool>, SessionSnapshot), &'static str> {
    let events_rx = core
        .subscribe(session_id)
        .ok_or("failed to subscribe to attached session")?;
    let (snapshot_tx, snapshot_rx) = watch::channel(None);
    let (barrier_tx, barrier_rx) = watch::channel(false);
    let forwarder = spawn_session_forwarder(
        events_rx,
        snapshot_rx,
        barrier_rx,
        wire.clone(),
        dropped_events.clone(),
        Arc::clone(interest),
    );
    tokio::task::yield_now().await;
    let Some(snapshot) = core.snapshot(session_id) else {
        forwarder.stop().await;
        return Err("failed to retrieve snapshot for attached session");
    };
    if snapshot_tx.send(Some(snapshot.seq)).is_err() {
        forwarder.stop().await;
        return Err("session event forwarder stopped");
    }
    Ok((forwarder, barrier_tx, snapshot))
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod events_tests;

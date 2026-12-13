//! Forward daemon events to subscribers and gate the prompt stream during recovery.

use super::*;

pub(super) struct EventPumpState {
    session_id: HarnessSessionId,
    connection_epoch: AtomicU64,
    session_epoch: AtomicU64,
    pub(super) attach_failed: AtomicBool,
    pub(super) closed: AtomicBool,
    pub(super) prompt_active: AtomicBool,
    pub(super) overflowed: AtomicBool,
    recovering: AtomicBool,
    pub(super) notify: Notify,
    recovery_notify: Notify,
}

impl EventPumpState {
    pub(super) fn finish_recovery(&self) {
        self.recovering.store(false, Ordering::Release);
        self.recovery_notify.notify_one();
    }
}

pub(super) fn spawn_event_pump(
    mut events: EventReceiver,
    sender: broadcast::Sender<ClientEvent>,
    prompt_sender: mpsc::Sender<ClientEvent>,
    session_id: HarnessSessionId,
    context: ClientEventContext,
) -> (JoinHandle<()>, Arc<EventPumpState>) {
    let state = Arc::new(EventPumpState {
        session_id,
        connection_epoch: AtomicU64::new(context.connection_epoch),
        session_epoch: AtomicU64::new(context.session_epoch),
        attach_failed: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        prompt_active: AtomicBool::new(false),
        overflowed: AtomicBool::new(false),
        recovering: AtomicBool::new(false),
        notify: Notify::new(),
        recovery_notify: Notify::new(),
    });
    let pump_state = Arc::clone(&state);
    let task = tokio::spawn(async move {
        loop {
            loop {
                if !pump_state.prompt_active.load(Ordering::Acquire)
                    && pump_state.recovering.load(Ordering::Acquire)
                {
                    pump_state.finish_recovery();
                }
                let notified = pump_state.recovery_notify.notified();
                if !pump_state.recovering.load(Ordering::Acquire) {
                    break;
                }
                notified.await;
            }
            let Some(event) = events.recv().await else {
                break;
            };
            if let ClientEvent::Connected {
                version_change: Some(change),
                ..
            } = &event
            {
                log::warn!("{change}");
            }
            match &event {
                ClientEvent::Connected { context, .. }
                    if context.session.as_ref() == Some(&pump_state.session_id) =>
                {
                    let current_connection = pump_state.connection_epoch.load(Ordering::Acquire);
                    let current_session = pump_state.session_epoch.load(Ordering::Acquire);
                    let newer = context.connection_epoch > current_connection
                        || (context.connection_epoch == current_connection
                            && context.session_epoch >= current_session);
                    let strictly_newer = context.connection_epoch > current_connection
                        || (context.connection_epoch == current_connection
                            && context.session_epoch > current_session);
                    if newer
                        && (!pump_state.attach_failed.load(Ordering::Acquire) || strictly_newer)
                    {
                        pump_state.attach_failed.store(false, Ordering::Release);
                        pump_state
                            .connection_epoch
                            .store(context.connection_epoch, Ordering::Release);
                        if context.session_epoch != 0 {
                            pump_state
                                .session_epoch
                                .store(context.session_epoch, Ordering::Release);
                        }
                    }
                }
                ClientEvent::Snapshot { context, snapshot }
                    if snapshot.meta.id == pump_state.session_id
                        && context.session.as_ref() == Some(&pump_state.session_id) =>
                {
                    let current_connection = pump_state.connection_epoch.load(Ordering::Acquire);
                    let current_session = pump_state.session_epoch.load(Ordering::Acquire);
                    let newer = context.connection_epoch > current_connection
                        || (context.connection_epoch == current_connection
                            && context.session_epoch >= current_session);
                    let strictly_newer = context.connection_epoch > current_connection
                        || (context.connection_epoch == current_connection
                            && context.session_epoch > current_session);
                    if newer
                        && (!pump_state.attach_failed.load(Ordering::Acquire) || strictly_newer)
                    {
                        pump_state.attach_failed.store(false, Ordering::Release);
                        pump_state
                            .connection_epoch
                            .store(context.connection_epoch, Ordering::Release);
                        if context.session_epoch != 0 {
                            pump_state
                                .session_epoch
                                .store(context.session_epoch, Ordering::Release);
                        }
                    }
                }
                ClientEvent::AttachFailed {
                    context, attach, ..
                } if context
                    .session
                    .as_ref()
                    .is_none_or(|session| session == &pump_state.session_id)
                    && matches!(&attach, Attach::Resume { session, .. } if session == &pump_state.session_id) =>
                {
                    let current_connection = pump_state.connection_epoch.load(Ordering::Acquire);
                    let current_session = pump_state.session_epoch.load(Ordering::Acquire);
                    if context.connection_epoch > current_connection
                        || (context.connection_epoch == current_connection
                            && context.session_epoch >= current_session)
                    {
                        pump_state
                            .connection_epoch
                            .store(context.connection_epoch, Ordering::Release);
                        if context.session_epoch != 0 {
                            pump_state
                                .session_epoch
                                .store(context.session_epoch, Ordering::Release);
                        }
                        pump_state.attach_failed.store(true, Ordering::Release);
                    }
                }
                _ => {}
            }
            if sender.receiver_count() > 0
                && matches!(
                    &event,
                    ClientEvent::Connected { .. }
                        | ClientEvent::Disconnected { .. }
                        | ClientEvent::Reconnecting { .. }
                        | ClientEvent::AttachFailed { .. }
                        | ClientEvent::ResyncNeeded { .. }
                )
            {
                let _ = sender.send(event.clone());
            }
            if !pump_state.prompt_active.load(Ordering::Acquire) {
                continue;
            }
            if matches!(&event, ClientEvent::ResyncNeeded { .. }) {
                pump_state.recovering.store(true, Ordering::Release);
            }
            if prompt_sender.try_send(event).is_err() {
                pump_state.recovering.store(true, Ordering::Release);
                if !pump_state.overflowed.swap(true, Ordering::AcqRel) {
                    pump_state.notify.notify_one();
                }
            }
        }
        pump_state.closed.store(true, Ordering::Release);
        pump_state.notify.notify_one();
    });
    (task, state)
}

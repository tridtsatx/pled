//! Coordinate cancellation generations, interrupt acknowledgements and session shutdown.

use super::*;

impl SessionState {
    pub(super) fn cancellation_error(&self) -> AcpError {
        if self.closed.load(Ordering::Acquire) {
            AcpError::Internal("session is closed".into())
        } else {
            AcpError::Internal("session cancellation requested".into())
        }
    }

    pub(super) fn signal_cancellation(&self) -> u64 {
        let generation = self.cancellation_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.cancellation_active.store(true, Ordering::Release);
        self.cancellation_tx.send_replace(CancellationStatus {
            generation,
            outcome: CancellationOutcome::Pending,
        });
        generation
    }

    pub(super) fn finish_cancellation(&self, generation: u64, error: Option<&AcpError>) {
        self.cancellation_tx.send_replace(CancellationStatus {
            generation,
            outcome: match error {
                Some(error) => CancellationOutcome::Failed(error.to_string()),
                None => CancellationOutcome::Acknowledged,
            },
        });
        self.cancellation_active.store(false, Ordering::Release);
    }

    pub(super) async fn wait_for_cancellation(&self, generation: u64) {
        let mut receiver = self.cancellation_tx.subscribe();
        let mut armed = false;
        loop {
            let status = receiver.borrow().clone();
            if status.generation > generation {
                return;
            }
            if status.generation == generation
                && status.outcome == CancellationOutcome::Pending
                && self.cancellation_active.load(Ordering::Acquire)
            {
                armed = true;
            }
            if armed && status.outcome != CancellationOutcome::Pending {
                return;
            }
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }

    pub(super) async fn wait_for_interrupt_result(&self, generation: u64) -> Result<(), AcpError> {
        let mut receiver = self.cancellation_tx.subscribe();
        let mut target = generation.max(receiver.borrow().generation);
        loop {
            let status = receiver.borrow().clone();
            target = target.max(status.generation);
            if status.generation == target {
                match status.outcome {
                    CancellationOutcome::Pending => {}
                    CancellationOutcome::Acknowledged => return Ok(()),
                    CancellationOutcome::Failed(message) => {
                        return Err(AcpError::Internal(format!(
                            "failed to deliver session cancellation: {message}"
                        )));
                    }
                }
            }
            if receiver.changed().await.is_err() {
                return Err(AcpError::Client(ClientError::Disconnected));
            }
        }
    }

    pub(super) async fn stop_after_interrupt(
        &self,
        generation: u64,
    ) -> Result<AcpStopReason, AcpError> {
        self.wait_for_interrupt_result(generation).await?;
        Ok(AcpStopReason::Cancelled)
    }

    async fn deliver_interrupt_all(&self) -> Result<(), AcpError> {
        let context = self.captured_context().await;
        if context.session.as_ref() != Some(&self.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        expect_session_ok(
            Request::InterruptAll.name(),
            self.request_with_retry(context, Request::InterruptAll)
                .await?,
        )
    }

    async fn wait_for_connection(
        &self,
        events: &mut broadcast::Receiver<ClientEvent>,
    ) -> Result<(), ClientError> {
        let deadline = tokio::time::Instant::now() + RECONNECT_CONTEXT_TIMEOUT;
        loop {
            if self.client.is_connected() {
                return Ok(());
            }
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Ok(ClientEvent::Connected { .. })) => return Ok(()),
                Ok(Ok(_)) => continue,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) | Err(_) => return Err(ClientError::Disconnected),
            }
        }
    }

    /// Sends an interrupt request to the daemon.
    pub async fn interrupt(&self) -> Result<(), AcpError> {
        let _guard = self.submission_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(AcpError::Internal("session is closed".into()));
        }
        let generation = self.signal_cancellation();
        match self.deliver_interrupt_all().await {
            Ok(()) => {
                self.finish_cancellation(generation, None);
                Ok(())
            }
            Err(error) => {
                self.finish_cancellation(generation, Some(&error));
                Err(error)
            }
        }
    }

    pub(super) async fn close(&self) -> Result<(), AcpError> {
        let _guard = self.submission_lock.lock().await;
        let generation = if self.closed.swap(true, Ordering::AcqRel) {
            self.cancellation_generation()
        } else {
            self.signal_cancellation()
        };
        let mut events = self.events.subscribe();
        let mut last_error = None;
        for attempt in 0..SESSION_REQUEST_MAX_ATTEMPTS {
            match self.client.close_session().await {
                Ok(reply) => match expect_session_ok(Request::CloseSession.name(), reply) {
                    Ok(()) => {
                        self.finish_cancellation(generation, None);
                        self.handled_permissions.lock().await.clear();
                        self.handled_questions.lock().await.clear();
                        return Ok(());
                    }
                    Err(error) => {
                        self.finish_cancellation(generation, Some(&error));
                        return Err(error);
                    }
                },
                Err(error)
                    if matches!(
                        error,
                        ClientError::Disconnected
                            | ClientError::StaleSession
                            | ClientError::Timeout(_)
                    ) && attempt + 1 < SESSION_REQUEST_MAX_ATTEMPTS =>
                {
                    last_error = Some(error);
                    if let Err(error) = self.wait_for_connection(&mut events).await {
                        let error = AcpError::Client(error);
                        self.finish_cancellation(generation, Some(&error));
                        return Err(error);
                    }
                }
                Err(error) => {
                    let error = AcpError::Client(error);
                    self.finish_cancellation(generation, Some(&error));
                    return Err(error);
                }
            }
        }
        let error = last_error
            .map(AcpError::Client)
            .unwrap_or_else(|| AcpError::Client(ClientError::Disconnected));
        self.finish_cancellation(generation, Some(&error));
        Err(error)
    }
}

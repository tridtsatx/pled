//! Run one ACP prompt from preflight and submission through completion.

use super::*;

struct PromptActivationGuard {
    state: Arc<EventPumpState>,
}

impl Drop for PromptActivationGuard {
    fn drop(&mut self) {
        self.state.prompt_active.store(false, Ordering::Release);
        self.state.finish_recovery();
    }
}

impl SessionState {
    /// Runs a prompt turn, streaming updates to the client and handling permissions.
    pub async fn run_prompt(
        &self,
        prompt: &PromptRequest,
        cx: &ConnectionTo<AcpClient>,
    ) -> Result<AcpStopReason, AcpError> {
        let (text, images) = prompt_content_to_parts(&prompt.prompt);
        let acp_session_id = prompt.session_id.clone();
        let message_id = format!("acp-{}", ClientId::generate());
        let admission = Request::UserMessage {
            text,
            images,
            message_id: Some(message_id.clone()),
            attachments: Vec::new(),
            files: Vec::new(),
        };
        let expected_turn = TurnId::new(format!("trn_{message_id}"));

        let _prompt_guard = self.prompt_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Ok(AcpStopReason::Cancelled);
        }
        let generation = self.cancellation_generation();
        let event_pump = Arc::clone(&self.event_pump);
        let mut events = self.prompt_events.lock().await;
        while events.try_recv().is_ok() {}
        event_pump.overflowed.store(false, Ordering::Release);
        event_pump.finish_recovery();
        event_pump.prompt_active.store(true, Ordering::Release);
        let _activation = PromptActivationGuard {
            state: Arc::clone(&event_pump),
        };
        let context = self.client.event_context();
        self.remember_context(&context).await;
        let initial = self
            .initial_snapshot
            .lock()
            .await
            .clone()
            .unwrap_or_default();
        let mut event_state = PromptEventState::new_correlated(
            self.id.clone(),
            context.clone(),
            initial.snapshot_seq,
            initial.turn_active,
            expected_turn,
            Some(admission.clone()),
        );

        let mut mapping_state = self.mapping_state.lock().await;
        let mut reply_permission = |context: ClientEventContext,
                                    permission: PermissionId,
                                    decision: PermissionDecision,
                                    generation: u64| {
            self.reply_permission_at_generation(context, permission, decision, generation)
        };

        if !initial.pending_permissions.is_empty() {
            log::debug!(
                "preflight will reconcile {} initial pending permissions",
                initial.pending_permissions.len()
            );
        }
        let mut preflight = None;
        for _ in 0..SESSION_REQUEST_MAX_ATTEMPTS {
            let (snapshot_context, snapshot) =
                match request_prompt_snapshot_with_retry(self, context.clone()).await {
                    Ok(pair) => pair,
                    Err(_error) if self.cancellation_generation() != generation => {
                        return self.stop_after_interrupt(generation).await;
                    }
                    Err(error) => return Err(error),
                };
            match handle_prompt_snapshot(
                self,
                PromptSnapshot {
                    context: snapshot_context,
                    snapshot: &snapshot,
                    acp_session_id: &acp_session_id,
                    generation,
                },
                cx,
                &mut event_state,
                &mut mapping_state,
                &mut reply_permission,
            )
            .await
            {
                Ok(true) => {
                    preflight = Some(snapshot);
                    break;
                }
                Ok(false) => {}
                Err(error) => {
                    if let Some(fatal) = self.fatal_error() {
                        return Err(AcpError::Internal(fatal));
                    }
                    if self.cancellation_generation() != generation {
                        return self.stop_after_interrupt(generation).await;
                    }
                    return Err(error);
                }
            }
        }
        let Some(preflight_snapshot) = preflight else {
            return Err(AcpError::Client(ClientError::StaleSession));
        };
        *self.initial_snapshot.lock().await = Some(InitialSnapshotState::from(&preflight_snapshot));
        event_state.set_prompt_floor(
            preflight_snapshot.seq,
            preflight_snapshot
                .transcript
                .iter()
                .filter(|item| item.agent.is_main())
                .map(|item| item.seq)
                .max()
                .unwrap_or(0),
        );
        event_state.prepare_prompt_submission(preflight_snapshot.turn_active);
        let submission = {
            let _submission_guard = self.submission_lock.lock().await;
            if self.closed.load(Ordering::Acquire) {
                return Ok(AcpStopReason::Cancelled);
            }
            if self.cancellation_generation() != generation {
                None
            } else {
                Some(send_session_ok_with_retry(self, self.client.event_context(), admission).await)
            }
        };
        match submission {
            Some(Ok(())) => {}
            Some(Err(error)) => return Err(error),
            None => return self.stop_after_interrupt(generation).await,
        }
        event_state.mark_prompt_submitted();

        loop {
            if event_pump.closed.load(Ordering::Acquire) {
                if self.cancellation_generation() != generation {
                    return self.stop_after_interrupt(generation).await;
                }
                return Err(AcpError::Client(ClientError::Disconnected));
            }
            let client_event = if event_pump.overflowed.swap(false, Ordering::AcqRel) {
                while events.try_recv().is_ok() {}
                let current = self.client.event_context();
                let context = if current.session.as_ref() == Some(&self.id) {
                    current
                } else {
                    event_state.current_context()
                };
                ClientEvent::ResyncNeeded { context }
            } else {
                tokio::select! {
                    result = events.recv() => match result {
                        Some(event) => event,
                        None => {
                            if self.cancellation_generation() != generation {
                                return self.stop_after_interrupt(generation).await;
                            }
                            return Err(AcpError::Client(ClientError::Disconnected));
                        }
                    },
                    _ = self.wait_for_cancellation(generation) => {
                        return self.stop_after_interrupt(generation).await;
                    }
                    _ = event_pump.notify.notified() => {
                        if event_pump.closed.load(Ordering::Acquire) {
                            if self.cancellation_generation() != generation {
                                return self.stop_after_interrupt(generation).await;
                            }
                            return Err(AcpError::Client(ClientError::Disconnected));
                        }
                        continue;
                    }
                }
            };
            let processed = self
                .process_prompt_event(
                    client_event,
                    PromptEventInput {
                        cx,
                        acp_session_id: &acp_session_id,
                        event_state: &mut event_state,
                        mapping_state: &mut mapping_state,
                        reply: &mut reply_permission,
                        generation,
                        allow_completion: true,
                    },
                )
                .await;
            let stop_reason = match processed {
                Ok(stop_reason) => stop_reason,
                Err(_) if self.fatal_error().is_some() => {
                    return Err(AcpError::Internal(self.fatal_error().unwrap_or_default()));
                }
                Err(_) if self.cancellation_generation() != generation => {
                    return self.stop_after_interrupt(generation).await;
                }
                Err(error) => return Err(error),
            };
            if let Some(stop_reason) = stop_reason {
                return Ok(stop_reason);
            }
        }
    }
}

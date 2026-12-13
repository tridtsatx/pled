//! Apply prompt events and recovery snapshots to the ACP client.

use super::*;

pub(super) async fn handle_prompt_snapshot<Reply, ReplyFuture>(
    session: &SessionState,
    input: PromptSnapshot<'_>,
    cx: &ConnectionTo<AcpClient>,
    event_state: &mut PromptEventState,
    mapping_state: &mut MappingState,
    reply: &mut Reply,
) -> Result<bool, AcpError>
where
    Reply: FnMut(ClientEventContext, PermissionId, PermissionDecision, u64) -> ReplyFuture + Send,
    ReplyFuture: Future<Output = Result<(), AcpError>> + Send,
{
    let PromptSnapshot {
        context,
        snapshot,
        acp_session_id,
        generation,
    } = input;
    if !event_state.accept_snapshot(&context, snapshot) {
        return Ok(false);
    }
    session.remember_context(&context).await;
    for item in &snapshot.transcript {
        let updates = match mapping_state.replay_transcript_item(item) {
            Ok(updates) => updates,
            Err(error) => {
                session.set_fatal_error(error.clone());
                let _ = session.close().await;
                return Err(AcpError::Internal(error));
            }
        };
        for update in updates {
            cx.send_notification(SessionNotification::new(acp_session_id.clone(), update))
                .map_err(AcpError::Protocol)?;
        }
    }
    if !snapshot.plan.is_empty() {
        cx.send_notification(SessionNotification::new(
            acp_session_id.clone(),
            SessionUpdate::Plan(plan_to_acp(&snapshot.plan)),
        ))
        .map_err(AcpError::Protocol)?;
    }
    handle_permissions_at_generation(
        session,
        snapshot.pending_permissions.iter(),
        acp_session_id,
        context.clone(),
        generation,
        cx,
        reply,
    )
    .await?;
    handle_questions_at_generation(
        session,
        snapshot.pending_questions.iter(),
        acp_session_id,
        context,
        generation,
        cx,
    )
    .await?;
    let update = {
        let mut config = session.config.lock().await;
        config.meta = snapshot.meta.clone();
        config_options_update(&config, session.config_caps)
    };
    if let Some(update) = update {
        cx.send_notification(SessionNotification::new(acp_session_id.clone(), update))
            .map_err(AcpError::Protocol)?;
    }
    Ok(true)
}

impl SessionState {
    async fn reissue_admission_fence(
        &self,
        request: Request,
        generation: u64,
    ) -> Result<(), AcpError> {
        let _guard = self.submission_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(AcpError::Internal("session is closed".into()));
        }
        if self.cancellation_generation() != generation {
            return Err(self.cancellation_error());
        }
        let context = self.captured_context().await;
        if context.session.as_ref() != Some(&self.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        send_session_ok_with_retry(self, context, request).await
    }

    pub(super) async fn process_prompt_event<Reply, ReplyFuture>(
        &self,
        client_event: ClientEvent,
        input: PromptEventInput<'_, Reply>,
    ) -> Result<Option<AcpStopReason>, AcpError>
    where
        Reply:
            FnMut(ClientEventContext, PermissionId, PermissionDecision, u64) -> ReplyFuture + Send,
        ReplyFuture: Future<Output = Result<(), AcpError>> + Send,
    {
        let PromptEventInput {
            cx,
            acp_session_id,
            event_state,
            mapping_state,
            reply,
            generation,
            allow_completion,
        } = input;
        if self.cancellation_generation() != generation {
            return Err(self.cancellation_error());
        }
        match client_event {
            ClientEvent::Event {
                context,
                seq,
                event,
            } => {
                if !event_state.accept_event(&context, seq, &event) {
                    return Ok(None);
                }
                if let Event::PermissionRequested(permission) = &event {
                    handle_permissions_at_generation(
                        self,
                        std::iter::once(permission),
                        acp_session_id,
                        context,
                        generation,
                        cx,
                        reply,
                    )
                    .await?;
                    return Ok(None);
                }
                if let Event::QuestionAsked(question) = &event {
                    handle_questions_at_generation(
                        self,
                        std::iter::once(question),
                        acp_session_id,
                        context,
                        generation,
                        cx,
                    )
                    .await?;
                    return Ok(None);
                }
                if let Event::TurnEnded {
                    agent, turn, stop, ..
                } = &event
                {
                    if allow_completion && agent.is_main() && event_state.awaiting_new_turn() {
                        let mut recovery_context = context.clone();
                        for _ in 0..SESSION_REQUEST_MAX_ATTEMPTS {
                            let (snapshot_context, snapshot) =
                                request_prompt_snapshot_with_retry(self, recovery_context.clone())
                                    .await?;
                            let applied = handle_prompt_snapshot(
                                self,
                                PromptSnapshot {
                                    context: snapshot_context.clone(),
                                    snapshot: &snapshot,
                                    acp_session_id,
                                    generation,
                                },
                                cx,
                                event_state,
                                mapping_state,
                                reply,
                            )
                            .await?;
                            if !applied {
                                recovery_context = snapshot_context;
                                continue;
                            }
                            event_state.record_snapshot_boundary(snapshot.turn_active);
                            if event_state.needs_admission_fence()
                                && let Some(request) = event_state.take_admission_fence()
                            {
                                self.reissue_admission_fence(request, generation).await?;
                                return Ok(None);
                            }
                            if let Some(error) = event_state.snapshot_terminal_error(&snapshot) {
                                mapping_state.finish_turn();
                                return Err(error);
                            }
                            if let Some(stop_reason) = event_state.idle_snapshot_stop(&snapshot) {
                                mapping_state.finish_turn();
                                return Ok(Some(stop_reason));
                            }
                            return Ok(None);
                        }
                        return Err(AcpError::Client(ClientError::Daemon(
                            "prompt snapshot did not advance the turn boundary".into(),
                        )));
                    }
                    if event_state.complete_turn(agent, turn) {
                        mapping_state.finish_turn();
                        if allow_completion {
                            return turn_stop_to_stop_reason(stop)
                                .map(Some)
                                .map_err(|message| AcpError::Client(ClientError::Daemon(message)));
                        }
                    }
                }
                let config_update = self.config_update(&event).await;
                let updates = match &event {
                    Event::TurnEnded { .. } => Vec::new(),
                    _ => event_to_session_updates(&event, mapping_state),
                };
                for update in updates.into_iter().chain(config_update) {
                    cx.send_notification(SessionNotification::new(acp_session_id.clone(), update))
                        .map_err(AcpError::Protocol)?;
                }
            }
            ClientEvent::Snapshot { context, snapshot } => {
                let applied = handle_prompt_snapshot(
                    self,
                    PromptSnapshot {
                        context,
                        snapshot: &snapshot,
                        acp_session_id,
                        generation,
                    },
                    cx,
                    event_state,
                    mapping_state,
                    reply,
                )
                .await?;
                if applied && allow_completion {
                    if event_state.needs_admission_fence()
                        && let Some(request) = event_state.take_admission_fence()
                    {
                        self.reissue_admission_fence(request, generation).await?;
                        return Ok(None);
                    }
                    if let Some(error) = event_state.snapshot_terminal_error(&snapshot) {
                        mapping_state.finish_turn();
                        return Err(error);
                    }
                    if let Some(stop_reason) = event_state.idle_snapshot_stop(&snapshot) {
                        mapping_state.finish_turn();
                        return Ok(Some(stop_reason));
                    }
                }
            }
            ClientEvent::ResyncNeeded { context } => {
                if !event_state.accept_resync(&context) || !self.client.is_connected() {
                    self.event_pump.finish_recovery();
                    return Ok(None);
                }
                let (snapshot_context, snapshot) =
                    match request_prompt_snapshot_with_retry(self, context.clone()).await {
                        Ok(pair) => pair,
                        Err(AcpError::Client(ClientError::Disconnected)) => {
                            self.event_pump.finish_recovery();
                            return Ok(None);
                        }
                        Err(error) => return Err(error),
                    };
                let applied = handle_prompt_snapshot(
                    self,
                    PromptSnapshot {
                        context: snapshot_context,
                        snapshot: &snapshot,
                        acp_session_id,
                        generation,
                    },
                    cx,
                    event_state,
                    mapping_state,
                    reply,
                )
                .await?;
                if !applied {
                    self.event_pump.finish_recovery();
                    return Ok(None);
                }
                if allow_completion {
                    if event_state.needs_admission_fence()
                        && let Some(request) = event_state.take_admission_fence()
                    {
                        let result = self.reissue_admission_fence(request, generation).await;
                        self.event_pump.finish_recovery();
                        result?;
                        return Ok(None);
                    }
                    if let Some(error) = event_state.snapshot_terminal_error(&snapshot) {
                        mapping_state.finish_turn();
                        self.event_pump.finish_recovery();
                        return Err(error);
                    }
                    if let Some(stop_reason) = event_state.idle_snapshot_stop(&snapshot) {
                        mapping_state.finish_turn();
                        self.event_pump.finish_recovery();
                        return Ok(Some(stop_reason));
                    }
                }
                self.event_pump.finish_recovery();
            }
            ClientEvent::Connected { context, .. } => {
                if event_state.accept_connected(&context) {
                    self.remember_context(&context).await;
                }
            }
            ClientEvent::AttachFailed {
                context,
                attach,
                reason,
            } => {
                if !event_state.accept_attach_failed(&context, &attach) {
                    return Ok(None);
                }
                log::error!("session attach failed: {attach:?}: {reason}");
                return Err(AcpError::Client(ClientError::Daemon(reason)));
            }
            ClientEvent::Disconnected { reason, .. } => {
                event_state.session_snapshot_ready = false;
                event_state.snapshot_applied = false;
                log::warn!("daemon disconnected: {reason}");
            }
            ClientEvent::Reconnecting { attempt, .. } => {
                event_state.session_snapshot_ready = false;
                event_state.snapshot_applied = false;
                log::info!("reconnecting to daemon, attempt {attempt}");
            }
        }
        Ok(None)
    }

    /// Folds `event` into the config-option cache; when the client advertised
    /// config-option support, returns the rebuilt list to notify about.
    async fn config_update(&self, event: &Event) -> Option<SessionUpdate> {
        let mut config = self.config.lock().await;
        if !config_options::apply_event(&mut config, event) {
            return None;
        }
        config_options_update(&config, self.config_caps)
    }
}

/// Rebuilds the config-option list as a `ConfigOptionUpdate` when the client
/// advertised support; `None` otherwise.
fn config_options_update(
    config: &SessionConfigState,
    caps: ConfigOptionCaps,
) -> Option<SessionUpdate> {
    caps.select.then(|| {
        SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(session_config_options(
            &config.meta,
            &config.models,
            caps,
        )))
    })
}

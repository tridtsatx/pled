//! Handle ACP session requests and notifications against the session registry.

use super::*;

impl SessionManager {
    /// Handles `session/load`.
    pub async fn load_session(
        &self,
        req: LoadSessionRequest,
        cx: &ConnectionTo<AcpClient>,
    ) -> Result<LoadSessionResponse, AcpError> {
        let harness_id = session_id_from_acp(&req.session_id);
        let ResumeResult {
            session,
            snapshot,
            config_options,
        } = self.get_or_resume_with_snapshot(&harness_id).await?;
        let snapshot = if let Some(snapshot) = snapshot {
            snapshot
        } else {
            let context = session.captured_context().await;
            request_prompt_snapshot_with_retry(&session, context)
                .await?
                .1
        };
        *session.initial_snapshot.lock().await = Some(InitialSnapshotState::from(&snapshot));
        if req.cwd != snapshot.meta.cwd {
            return Err(AcpError::Internal(
                "session cwd does not match request".into(),
            ));
        }
        let config_options = {
            let config = session.config.lock().await;
            config_options.or_else(|| {
                session.config_caps.select.then(|| {
                    session_config_options(&config.meta, &config.models, session.config_caps)
                })
            })
        };

        replay_history_pages(session.client.as_ref(), &snapshot, &req.session_id, cx).await?;

        if !snapshot.plan.is_empty() {
            cx.send_notification(SessionNotification::new(
                req.session_id.clone(),
                SessionUpdate::Plan(plan_to_acp(&snapshot.plan)),
            ))
            .map_err(AcpError::Protocol)?;
        }

        let context = session.captured_context().await;
        if context.session.as_ref() != Some(&session.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        let generation = session.cancellation_generation();
        let mut reply_permission = |context: ClientEventContext,
                                    permission: PermissionId,
                                    decision: PermissionDecision,
                                    generation: u64| {
            session.reply_permission_at_generation(context, permission, decision, generation)
        };
        handle_permissions_at_generation(
            &session,
            snapshot.pending_permissions.iter(),
            &req.session_id,
            context.clone(),
            generation,
            cx,
            &mut reply_permission,
        )
        .await?;
        handle_questions_at_generation(
            &session,
            snapshot.pending_questions.iter(),
            &req.session_id,
            context,
            generation,
            cx,
        )
        .await?;

        Ok(LoadSessionResponse::new()
            .modes(modes_state(snapshot.meta.mode))
            .config_options(config_options))
    }

    /// Handles `session/resume`.
    pub async fn resume_session(
        &self,
        req: ResumeSessionRequest,
        cx: &ConnectionTo<AcpClient>,
    ) -> Result<ResumeSessionResponse, AcpError> {
        let harness_id = session_id_from_acp(&req.session_id);
        let ResumeResult {
            session,
            snapshot: mut fresh_snapshot,
            config_options: fresh_options,
        } = self.get_or_resume_with_snapshot(&harness_id).await?;
        if fresh_snapshot.is_none() {
            let context = session.captured_context().await;
            let (_, snapshot) = request_prompt_snapshot_with_retry(&session, context).await?;
            *session.initial_snapshot.lock().await = Some(InitialSnapshotState::from(&snapshot));
            fresh_snapshot = Some(snapshot);
        }
        let (meta, plan, pending_permissions, pending_questions, config_options) =
            if let Some(snapshot) = fresh_snapshot {
                let config = session.config.lock().await;
                let options = fresh_options.or_else(|| {
                    session.config_caps.select.then(|| {
                        session_config_options(&config.meta, &config.models, session.config_caps)
                    })
                });
                (
                    snapshot.meta.clone(),
                    snapshot.plan.clone(),
                    snapshot.pending_permissions.clone(),
                    snapshot.pending_questions.clone(),
                    options,
                )
            } else {
                let initial = session
                    .initial_snapshot
                    .lock()
                    .await
                    .clone()
                    .unwrap_or_default();
                let config = session.config.lock().await;
                let options = session.config_caps.select.then(|| {
                    session_config_options(&config.meta, &config.models, session.config_caps)
                });
                (
                    config.meta.clone(),
                    initial.plan,
                    initial.pending_permissions,
                    initial.pending_questions,
                    options,
                )
            };
        if req.cwd != meta.cwd {
            return Err(AcpError::Internal(
                "session cwd does not match request".into(),
            ));
        }

        if !plan.is_empty() {
            cx.send_notification(SessionNotification::new(
                req.session_id.clone(),
                SessionUpdate::Plan(plan_to_acp(&plan)),
            ))
            .map_err(AcpError::Protocol)?;
        }

        let context = session.captured_context().await;
        if context.session.as_ref() != Some(&session.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        let generation = session.cancellation_generation();
        let mut reply_permission = |context: ClientEventContext,
                                    permission: PermissionId,
                                    decision: PermissionDecision,
                                    generation: u64| {
            session.reply_permission_at_generation(context, permission, decision, generation)
        };
        handle_permissions_at_generation(
            &session,
            pending_permissions.iter(),
            &req.session_id,
            context.clone(),
            generation,
            cx,
            &mut reply_permission,
        )
        .await?;
        handle_questions_at_generation(
            &session,
            pending_questions.iter(),
            &req.session_id,
            context,
            generation,
            cx,
        )
        .await?;

        Ok(ResumeSessionResponse::new()
            .modes(modes_state(meta.mode))
            .config_options(config_options))
    }

    /// Handles `session/prompt`.
    pub async fn handle_prompt(
        &self,
        req: PromptRequest,
        responder: Responder<PromptResponse>,
        cx: ConnectionTo<AcpClient>,
    ) {
        let harness_id = session_id_from_acp(&req.session_id);
        let session = match self.get_or_resume(&harness_id).await {
            Ok(s) => s,
            Err(e) => {
                let _ =
                    responder.respond_with_internal_error(format!("failed to attach session: {e}"));
                return;
            }
        };

        let result = match commands::parse(&req.prompt) {
            Some(command) => session.run_command(command, &req.session_id, &cx).await,
            None => session.run_prompt(&req, &cx).await,
        };
        match result {
            Ok(stop_reason) => {
                let _ = responder.respond(PromptResponse::new(stop_reason));
            }
            Err(e) => {
                let _ = responder.respond_with_internal_error(format!("prompt turn failed: {e}"));
            }
        }
    }

    /// Handles `session/setMode`.
    pub async fn set_mode(
        &self,
        req: SetSessionModeRequest,
    ) -> Result<SetSessionModeResponse, AcpError> {
        let mode_str = &req.mode_id.0;
        let mode = Mode::parse(mode_str.as_ref())
            .ok_or_else(|| AcpError::Internal(format!("unknown mode: {mode_str}")))?;

        let harness_id = session_id_from_acp(&req.session_id);
        let session = self.get_or_resume(&harness_id).await?;
        let context = session.captured_context().await;
        if context.session.as_ref() != Some(&session.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        send_session_ok(session.client.as_ref(), context, Request::SetMode { mode }).await?;

        Ok(SetSessionModeResponse::new())
    }

    /// Handles `session/set_config_option`.
    ///
    /// Sends the validated change to the daemon, folds it into the cached
    /// meta on success and answers with the full rebuilt option list, as the
    /// method contract requires.
    pub async fn set_config_option(
        &self,
        req: SetSessionConfigOptionRequest,
    ) -> Result<SetSessionConfigOptionResponse, AcpError> {
        let change = apply_config_value(req.config_id.0.as_ref(), &req.value)?;
        let harness_id = session_id_from_acp(&req.session_id);
        let session = self.get_or_resume(&harness_id).await?;
        let context = session.captured_context().await;
        if context.session.as_ref() != Some(&session.id) {
            return Err(AcpError::Client(ClientError::StaleSession));
        }
        send_session_ok(session.client.as_ref(), context, change.to_request()).await?;

        let mut config = session.config.lock().await;
        change.apply_to_meta(&mut config.meta);
        Ok(SetSessionConfigOptionResponse::new(session_config_options(
            &config.meta,
            &config.models,
            session.config_caps,
        )))
    }

    /// Handles `session/list`.
    pub async fn list_sessions(
        &self,
        req: ListSessionsRequest,
    ) -> Result<ListSessionsResponse, AcpError> {
        // Use an existing client if available, or create a temporary connection
        let client_opt = {
            let sessions = self.sessions.read().await;
            sessions.values().next().map(|s| Arc::clone(&s.client))
        };

        // The daemon narrows by cwd: filtering the 50 newest of every
        // project here could leave a project's history empty.
        let metas = if let Some(client) = client_opt {
            client.list_sessions(50, req.cwd.clone()).await?
        } else {
            let (client, _rx) = Client::connect(self.client_opts.clone()).await?;
            client.list_sessions(50, req.cwd.clone()).await?
        };

        let mut session_infos = Vec::new();
        for meta in metas {
            let acp_id = session_id_to_acp(&meta.id);
            let title = meta.title();
            let mut info = SessionInfo::new(acp_id, meta.cwd);
            if !title.is_empty() {
                info = info.title(title);
            }
            if meta.updated_at_ms > 0
                && let Some(dt) = chrono::DateTime::from_timestamp_millis(meta.updated_at_ms as i64)
            {
                info = info.updated_at(dt.to_rfc3339());
            }
            session_infos.push(info);
        }

        Ok(ListSessionsResponse::new(session_infos))
    }

    /// Handles `session/close`.
    pub async fn close_session(
        &self,
        req: CloseSessionRequest,
    ) -> Result<CloseSessionResponse, AcpError> {
        let harness_id = session_id_from_acp(&req.session_id);
        let _resume_guard = self.resume_lock.lock().await;
        let session = {
            let sessions = self.sessions.read().await;
            sessions.get(&harness_id).cloned()
        };
        let had_session = session.is_some();
        if let Some(session) = session.as_ref() {
            if session.is_usable() {
                session.close().await?;
            } else {
                {
                    let mut sessions = self.sessions.write().await;
                    sessions.remove(&harness_id);
                }
                self.order.lock().await.retain(|id| id != &harness_id);
                let (client, _events) = Client::connect(self.client_opts.clone()).await?;
                client
                    .attach(Attach::Resume {
                        session: harness_id.clone(),
                    })
                    .await?;
                expect_session_ok(Request::CloseSession.name(), client.close_session().await?)?;
            }
        } else {
            let (client, _events) = Client::connect(self.client_opts.clone()).await?;
            client
                .attach(Attach::Resume {
                    session: harness_id.clone(),
                })
                .await?;
            expect_session_ok(Request::CloseSession.name(), client.close_session().await?)?;
        }
        let mut closed_sessions = self.closed_sessions.lock().await;
        let mut order = self.order.lock().await;
        let mut sessions = self.sessions.write().await;
        if had_session {
            sessions.remove(&harness_id);
            order.retain(|id| id != &harness_id);
            closed_sessions.insert(harness_id);
        }
        Ok(CloseSessionResponse::new())
    }

    /// Handles `session/cancel`.
    pub async fn handle_cancel(&self, notif: CancelNotification) {
        let harness_id = session_id_from_acp(&notif.session_id);
        let session_opt = {
            let sessions = self.sessions.read().await;
            sessions.get(&harness_id).cloned()
        };

        if let Some(session) = session_opt
            && let Err(e) = session.interrupt().await
        {
            log::warn!("failed to interrupt session {harness_id}: {e}");
        }
    }
}

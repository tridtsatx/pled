//! Attach the headless client and drive its event loop until the turn ends.

use super::super::run_wait;
use super::*;

async fn interrupt_all(client_slot: &Mutex<Option<Arc<Client>>>) {
    let client = {
        let guard = client_slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.clone()
    };
    let Some(client) = client else {
        return;
    };
    let deadline = tokio::time::Instant::now() + INTERRUPT_TIMEOUT;
    loop {
        let context = client.event_context();
        if context.session.is_some() && client.is_connected() {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(
                remaining,
                client.request_session_for(context, Request::InterruptAll),
            )
            .await
            {
                Ok(Ok(_)) => return,
                Ok(Err(
                    ClientError::Disconnected | ClientError::StaleSession | ClientError::Timeout(_),
                )) => {}
                Ok(Err(_)) | Err(_) => return,
            }
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return;
        }
        tokio::time::sleep(std::cmp::min(
            remaining,
            std::time::Duration::from_millis(25),
        ))
        .await;
    }
}

#[cfg(test)]
pub(super) async fn run_headless(opts: RunOptions) -> anyhow::Result<()> {
    run_headless_with_timeout(opts, HEADLESS_TIMEOUT).await
}

#[cfg(test)]
pub(super) async fn run_headless_with_timeout(
    opts: RunOptions,
    timeout: std::time::Duration,
) -> anyhow::Result<()> {
    run_headless_with_extras(
        opts,
        RunExtras {
            timeout: Some(timeout),
            ..RunExtras::default()
        },
    )
    .await
}

pub(super) async fn run_headless_with_extras(
    opts: RunOptions,
    extras: RunExtras,
) -> anyhow::Result<()> {
    let timeout = extras.timeout.unwrap_or(HEADLESS_TIMEOUT);
    let client_slot = Arc::new(Mutex::new(None));
    match tokio::time::timeout(
        timeout,
        run_headless_inner(opts, extras, Arc::clone(&client_slot)),
    )
    .await
    {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => {
            interrupt_all(&client_slot).await;
            Err(error)
        }
        Err(_) => {
            interrupt_all(&client_slot).await;
            Err(anyhow::anyhow!(
                "{}",
                t!("cli-run-timeout", seconds = timeout.as_secs())
            ))
        }
    }
}

fn finish_turn_checked(
    state: &RunState,
    stop: TurnStop,
    json: bool,
    output_schema: Option<&serde_json::Value>,
) -> anyhow::Result<()> {
    finish_turn(stop, json)?;
    if let Some(schema) = output_schema {
        super::schema::validate_output_text(&state.final_assistant_text(), schema)?;
    }
    Ok(())
}

async fn run_headless_inner(
    opts: RunOptions,
    extras: RunExtras,
    client_slot: Arc<Mutex<Option<Arc<Client>>>>,
) -> anyhow::Result<()> {
    let RunOptions {
        prompt,
        json,
        attach,
        overrides,
        socket,
        paths,
    } = opts;
    let RunExtras {
        files,
        timeout: _,
        output_schema,
    } = extras;
    let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
    client_opts.socket = socket;
    client_opts.frontend = Some(pled_harness_types::ClientFrontend::Run);
    client_opts.spawn_daemon = true;

    let (client, mut events_rx) = Client::connect(client_opts).await.map_err(|err| {
        anyhow::anyhow!(
            "{}",
            t!("cli-run-connection-error", error = err.to_string())
        )
    })?;
    let client = Arc::new(client);
    *client_slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(&client));

    let snapshot = match client.attach(attach).await {
        Ok(snapshot) => snapshot,
        Err(ClientError::Disconnected | ClientError::StaleSession) => {
            wait_for_attached_snapshot(&client, &mut events_rx).await?
        }
        Err(error) => {
            return Err(anyhow::anyhow!(
                "{}",
                t!("cli-run-attach-error", error = error.to_string())
            ));
        }
    };
    for request in overrides {
        let name = request.name();
        match client.request_session(request).await {
            Ok(Reply::Ok) => {}
            Ok(Reply::Error { message }) => {
                anyhow::bail!(
                    "{}",
                    t!("cli-run-override-failed", name = name, error = message)
                )
            }
            Ok(other) => anyhow::bail!(
                "{}",
                t!(
                    "cli-run-override-failed",
                    name = name,
                    error = t!("cli-unexpected-reply", reply = format!("{other:?}"))
                )
            ),
            Err(error) => anyhow::bail!(
                "{}",
                t!(
                    "cli-run-override-failed",
                    name = name,
                    error = error.to_string()
                )
            ),
        }
    }
    let context = client.event_context();
    let message_id = format!("headless-{}", ClientId::generate());
    let admission_turn = TurnId::new(format!("trn_{message_id}"));
    let mut state = RunState::new(&snapshot, context, admission_turn);
    if !json {
        for item in &snapshot.transcript {
            if let pled_harness_types::TranscriptKind::Notice {
                level: pled_harness_types::ToastLevel::Warn,
                text,
            } = &item.kind
                && text.contains("--max-budget-usd")
            {
                eprintln!("pled: warning: {text}");
                let _ = std::io::stderr().flush();
            }
        }
    }

    drain_pending_permissions(&client, &mut state).await?;
    let mut prompt_retry =
        match submit_prompt(&client, &mut state, &prompt, &files, &message_id).await? {
            PromptAttempt::Submitted => false,
            PromptAttempt::Retry => true,
        };
    if let Some(stop) = state.current_stop() {
        return finish_turn_checked(&state, stop, json, output_schema.as_ref());
    }
    let mut recovery_reason: Option<&'static str> = None;
    let mut saw_disconnect = false;

    loop {
        if prompt_retry && state.snapshot_ready {
            match submit_prompt(&client, &mut state, &prompt, &files, &message_id).await? {
                PromptAttempt::Submitted => prompt_retry = false,
                PromptAttempt::Retry => {}
            }
            if !prompt_retry && let Some(stop) = state.current_stop() {
                return finish_turn_checked(&state, stop, json, output_schema.as_ref());
            }
        }
        let client_event = events_rx.recv().await.ok_or_else(|| {
            if saw_disconnect {
                anyhow::anyhow!("{}", t!("cli-run-stream-closed-after-disconnect"))
            } else {
                anyhow::anyhow!("{}", t!("cli-run-stream-closed"))
            }
        })?;

        match client_event {
            ClientEvent::Connected {
                context,
                version_change,
                ..
            } => {
                if let Some(change) = version_change {
                    eprintln!("pled: {change}");
                }
                let previous_epoch = state.context.connection_epoch;
                if state.observe_connected(&context, &client)
                    && context.connection_epoch > previous_epoch
                {
                    recovery_reason = Some("reconnect");
                }
            }
            ClientEvent::Snapshot { context, snapshot } => {
                match apply_snapshot(
                    &client,
                    &mut state,
                    SnapshotInput {
                        context: &context,
                        snapshot: &snapshot,
                        json,
                        recovery_reason,
                        prompt: &prompt,
                        files: &files,
                        message_id: &message_id,
                    },
                    &mut prompt_retry,
                )
                .await?
                {
                    SnapshotOutcome::Ignored => {}
                    SnapshotOutcome::Continue => recovery_reason = None,
                    SnapshotOutcome::Complete(stop) => {
                        return finish_turn_checked(&state, stop, json, output_schema.as_ref());
                    }
                }
            }
            ClientEvent::ResyncNeeded { context } => {
                if !state.mark_resync(&context) {
                    continue;
                }
                recovery_reason = Some("resync");
                match fetch_recovery_snapshot(&client, context.clone(), &state).await {
                    Ok(Some(snapshot)) => {
                        match apply_snapshot(
                            &client,
                            &mut state,
                            SnapshotInput {
                                context: &context,
                                snapshot: &snapshot,
                                json,
                                recovery_reason,
                                prompt: &prompt,
                                files: &files,
                                message_id: &message_id,
                            },
                            &mut prompt_retry,
                        )
                        .await?
                        {
                            SnapshotOutcome::Ignored => {}
                            SnapshotOutcome::Continue => recovery_reason = None,
                            SnapshotOutcome::Complete(stop) => {
                                return finish_turn_checked(
                                    &state,
                                    stop,
                                    json,
                                    output_schema.as_ref(),
                                );
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(ClientError::Disconnected | ClientError::StaleSession) => {
                        state.snapshot_ready = false;
                    }
                    Err(error) => {
                        return Err(anyhow::anyhow!(
                            "{}",
                            t!("cli-run-snapshot-recovery-error", error = error.to_string())
                        ));
                    }
                }
            }
            ClientEvent::Disconnected { context, .. } => {
                if state.mark_disconnected(&context) {
                    saw_disconnect = true;
                    recovery_reason = Some("disconnect");
                }
            }
            ClientEvent::Reconnecting { context, .. } => {
                if state.mark_disconnected(&context) {
                    saw_disconnect = true;
                    recovery_reason = Some("reconnect");
                }
            }
            ClientEvent::AttachFailed {
                context,
                attach,
                reason,
            } => {
                let targets_session = match &attach {
                    Attach::Resume { session } => session == &state.session_id,
                    Attach::New { .. } | Attach::Latest { .. } => {
                        context.session.as_ref() == Some(&state.session_id)
                    }
                };
                if targets_session && context.connection_epoch >= state.context.connection_epoch {
                    return Err(anyhow::anyhow!(
                        "{}",
                        t!(
                            "cli-run-attach-failed",
                            attach = format!("{attach:?}"),
                            reason = reason
                        )
                    ));
                }
            }
            ClientEvent::Event {
                context,
                seq,
                event,
            } => {
                let accepted = if json {
                    let current_context = client.event_context();
                    match json_event_line(&mut state, &context, &current_context, seq, &event)? {
                        Some(line) => {
                            print_stdout_line(&line)?;
                            true
                        }
                        None => false,
                    }
                } else {
                    state.accept_event(&context, seq, &event, &client)
                };
                if !accepted {
                    continue;
                }
                let recovered = state.apply_event(&event);
                if !json {
                    for text in recovered {
                        print_text(&text);
                    }
                    // A backoff or queue can last minutes: say so as it starts.
                    if let Event::ProviderWait {
                        agent,
                        wait: Some(wait),
                    } = &event
                        && agent.is_main()
                    {
                        eprintln!(
                            "{}",
                            run_wait::wait_line(wait, pled_harness_types::now_ms())
                        );
                        let _ = std::io::stderr().flush();
                    }
                    if let Event::ItemAdded(item) = &event
                        && let pled_harness_types::TranscriptKind::Notice {
                            level: pled_harness_types::ToastLevel::Warn,
                            text,
                        } = &item.kind
                        && text.contains("--max-budget-usd")
                    {
                        eprintln!("pled: warning: {text}");
                        let _ = std::io::stderr().flush();
                    }
                    if let Event::ItemAdded(item) | Event::ItemUpdated(item) = &event
                        && let Some((title, status)) = state.observe_tool(item)
                    {
                        let status_text = pled_harness_i18n::tr(tool_status_key(status));
                        eprintln!(
                            "{}",
                            t!("cli-run-tool-line", title = title, status = status_text)
                        );
                        let _ = std::io::stderr().flush();
                    }
                }
                match &event {
                    Event::TurnStarted { agent, turn } => {
                        state.observe_turn_started(agent, turn);
                    }
                    Event::TurnEnded {
                        agent, turn, stop, ..
                    } => {
                        state.observe_turn_ended(agent, turn, stop);
                    }
                    Event::AgentAdded(info) | Event::AgentUpdated(info) => {
                        state.observe_agent(info);
                    }
                    Event::PermissionRequested(request) => {
                        state.observe_permission(request);
                    }
                    Event::PermissionResolved { permission, .. } => {
                        state.finish_permission(permission);
                    }
                    _ => {}
                }
                if let Event::QuestionAsked(question) = &event {
                    client
                        .request_session_for(
                            state.context.clone(),
                            Request::AnswerQuestion {
                                question: question.id.clone(),
                                answer: pled_harness_types::QuestionAnswer::cancelled(),
                            },
                        )
                        .await
                        .map_err(|error| {
                            anyhow::anyhow!(
                                "{}",
                                t!("cli-run-question-cancel-failed", error = error.to_string())
                            )
                        })?;
                }
                drain_pending_permissions(&client, &mut state).await?;
                if let Some(stop) = state.current_stop() {
                    return finish_turn_checked(&state, stop, json, output_schema.as_ref());
                }
            }
        }
    }
}

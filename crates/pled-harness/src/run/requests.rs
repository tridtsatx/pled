//! Submit prompts, deny pending permissions and recover session snapshots.

use super::*;

pub(super) async fn submit_prompt(
    client: &Client,
    state: &mut RunState,
    prompt: &str,
    files: &[FileAttachment],
    message_id: &str,
) -> anyhow::Result<PromptAttempt> {
    if state.prompt_submitted {
        return Ok(PromptAttempt::Submitted);
    }
    if !state.snapshot_ready
        || !client.is_connected()
        || !state.accepts_context(&client.event_context())
    {
        state.snapshot_ready = false;
        return Ok(PromptAttempt::Retry);
    }
    let reply = client
        .request_session_for(
            state.context.clone(),
            Request::UserMessage {
                text: prompt.to_string(),
                images: Vec::new(),
                message_id: Some(message_id.to_string()),
                attachments: Vec::new(),
                files: files.to_vec(),
            },
        )
        .await;
    match reply {
        Ok(Reply::Ok) => {
            state.mark_prompt_submitted();
            Ok(PromptAttempt::Submitted)
        }
        Ok(Reply::Error { message }) => Err(anyhow::anyhow!(
            "{}",
            t!("cli-run-send-error", error = message)
        )),
        Ok(other) => Err(anyhow::anyhow!(
            "{}",
            t!(
                "cli-run-send-error",
                error = t!("cli-unexpected-reply", reply = format!("{other:?}"))
            )
        )),
        Err(ClientError::Disconnected | ClientError::StaleSession) => {
            state.snapshot_ready = false;
            Ok(PromptAttempt::Retry)
        }
        Err(error) => Err(anyhow::anyhow!(
            "{}",
            t!("cli-run-send-error", error = error.to_string())
        )),
    }
}

pub(super) async fn drain_pending_permissions(
    client: &Client,
    state: &mut RunState,
) -> anyhow::Result<()> {
    loop {
        let Some((id, request)) = state.next_permission() else {
            return Ok(());
        };
        eprintln!(
            "{}",
            t!(
                "cli-run-auto-deny-permission",
                title = &request.title,
                tool = &request.tool
            )
        );
        let _ = std::io::stderr().flush();
        let reply = client
            .request_session_for(
                state.context.clone(),
                Request::PermissionReply {
                    permission: id.clone(),
                    decision: PermissionDecision::Deny,
                    reason: Some(
                        "permission prompts are auto-denied in headless `pled run`".to_string(),
                    ),
                },
            )
            .await;
        match reply {
            Ok(Reply::Ok) => state.mark_permission_replied(&id),
            Ok(Reply::Error { message }) => {
                state.finish_permission(&id);
                if message != "unknown permission request" {
                    return Err(anyhow::anyhow!(
                        "{}",
                        t!("cli-run-permission-reply-failed", error = message)
                    ));
                }
            }
            Ok(other) => {
                return Err(anyhow::anyhow!(
                    "{}",
                    t!(
                        "cli-run-permission-reply-failed",
                        error = t!("cli-unexpected-reply", reply = format!("{other:?}"))
                    )
                ));
            }
            Err(ClientError::Disconnected | ClientError::StaleSession) => {
                state.snapshot_ready = false;
                state.reset_lifecycle_after_disconnect();
                return Ok(());
            }
            Err(error) => {
                return Err(anyhow::anyhow!(
                    "{}",
                    t!("cli-run-permission-reply-failed", error = error.to_string())
                ));
            }
        }
    }
}

pub(super) async fn fetch_recovery_snapshot(
    client: &Client,
    context: ClientEventContext,
    state: &RunState,
) -> Result<Option<SessionSnapshot>, ClientError> {
    if !state.accepts_context(&context) || !client.is_connected() {
        return Ok(None);
    }
    match client
        .request_session_for(context, Request::GetSnapshot)
        .await
    {
        Ok(Reply::Snapshot(snapshot)) => Ok(Some(snapshot)),
        Ok(Reply::Error { message }) => Err(ClientError::Daemon(message)),
        Ok(other) => Err(ClientError::UnexpectedReply {
            request: "get_snapshot".to_string(),
            reply: format!("{other:?}"),
        }),
        Err(error) => Err(error),
    }
}

pub(super) async fn apply_snapshot(
    client: &Client,
    state: &mut RunState,
    input: SnapshotInput<'_>,
    prompt_retry: &mut bool,
) -> anyhow::Result<SnapshotOutcome> {
    let SnapshotInput {
        context,
        snapshot,
        json,
        recovery_reason,
        prompt,
        files,
        message_id,
    } = input;
    if !state.accept_snapshot(context, snapshot, client) {
        return Ok(SnapshotOutcome::Ignored);
    }
    state.reconcile_permissions(snapshot);
    state.observe_snapshot_agents(&snapshot.agents);
    state.observe_snapshot_turn(snapshot);
    let recovered = state.replay_snapshot(snapshot);
    if json {
        print_stdout_line(&snapshot_json_line(recovery_reason, snapshot)?)?;
    } else {
        for text in recovered {
            print_text(&text);
        }
    }
    for question in &snapshot.pending_questions {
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
    drain_pending_permissions(client, state).await?;
    if *prompt_retry {
        match submit_prompt(client, state, prompt, files, message_id).await? {
            PromptAttempt::Submitted => *prompt_retry = false,
            PromptAttempt::Retry => {}
        }
    }
    if *prompt_retry {
        return Ok(SnapshotOutcome::Continue);
    }
    Ok(match state.snapshot_stop(snapshot) {
        Some(stop) => SnapshotOutcome::Complete(stop),
        None => SnapshotOutcome::Continue,
    })
}

pub(super) async fn wait_for_attached_snapshot(
    client: &Client,
    events: &mut EventReceiver,
) -> anyhow::Result<SessionSnapshot> {
    loop {
        let event = events
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-run-stream-closed-attach")))?;
        match event {
            ClientEvent::Snapshot { context, snapshot }
                if context == client.event_context()
                    && client.session().as_ref() == Some(&snapshot.meta.id) =>
            {
                return Ok(*snapshot);
            }
            ClientEvent::AttachFailed { attach, reason, .. } => {
                return Err(anyhow::anyhow!(
                    "{}",
                    t!(
                        "cli-run-attach-failed",
                        attach = format!("{attach:?}"),
                        reason = reason
                    )
                ));
            }
            _ => {}
        }
    }
}

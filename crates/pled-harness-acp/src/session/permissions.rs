//! Forward permission requests and apply replies within the active generation.

use super::*;

#[cfg(test)]
pub(super) async fn handle_permissions<'a, I, Reply, ReplyFuture>(
    session: &SessionState,
    permissions: I,
    acp_session_id: &AcpSessionId,
    context: ClientEventContext,
    cx: &ConnectionTo<AcpClient>,
    mut reply: Reply,
) -> Result<(), AcpError>
where
    I: IntoIterator<Item = &'a PermissionRequest> + Send,
    I::IntoIter: Send,
    Reply: FnMut(ClientEventContext, PermissionId, PermissionDecision) -> ReplyFuture + Send,
    ReplyFuture: Future<Output = Result<(), AcpError>> + Send,
{
    let generation = session.cancellation_generation();
    handle_permissions_at_generation(
        session,
        permissions,
        acp_session_id,
        context,
        generation,
        cx,
        move |context, permission, decision, _| reply(context, permission, decision),
    )
    .await
}

pub(super) async fn handle_permissions_at_generation<'a, I, Reply, ReplyFuture>(
    session: &SessionState,
    permissions: I,
    acp_session_id: &AcpSessionId,
    context: ClientEventContext,
    generation: u64,
    cx: &ConnectionTo<AcpClient>,
    mut reply: Reply,
) -> Result<(), AcpError>
where
    I: IntoIterator<Item = &'a PermissionRequest> + Send,
    I::IntoIter: Send,
    Reply: FnMut(ClientEventContext, PermissionId, PermissionDecision, u64) -> ReplyFuture + Send,
    ReplyFuture: Future<Output = Result<(), AcpError>> + Send,
{
    for permission in permissions {
        if session.cancellation_generation() != generation {
            session.wait_for_interrupt_result(generation).await?;
            return Err(session.cancellation_error());
        }
        if !session
            .handled_permissions
            .lock()
            .await
            .insert(permission.id.clone())
        {
            continue;
        }
        if session.cancellation_generation() != generation {
            session.wait_for_interrupt_result(generation).await?;
            session
                .handled_permissions
                .lock()
                .await
                .remove(&permission.id);
            return Err(session.cancellation_error());
        }
        let request = permission_request_to_acp(acp_session_id, permission, &session.cwd);
        let response = tokio::select! {
            _ = session.wait_for_cancellation(generation) => {
                session.wait_for_interrupt_result(generation).await?;
                session
                    .handled_permissions
                    .lock()
                    .await
                    .remove(&permission.id);
                return Err(session.cancellation_error());
            }
            result = cx.send_request(request).block_task() => match result {
                Ok(response) => response,
                Err(error) => {
                    session
                        .handled_permissions
                        .lock()
                        .await
                        .remove(&permission.id);
                    return Err(AcpError::Protocol(error));
                }
            }
        };
        if session.cancellation_generation() != generation {
            session.wait_for_interrupt_result(generation).await?;
            session
                .handled_permissions
                .lock()
                .await
                .remove(&permission.id);
            return Err(session.cancellation_error());
        }
        if let Err(error) = reply(
            context.clone(),
            permission.id.clone(),
            permission_response_to_decision(&response),
            generation,
        )
        .await
        {
            if session.cancellation_generation() != generation {
                session.wait_for_interrupt_result(generation).await?;
            }
            session
                .handled_permissions
                .lock()
                .await
                .remove(&permission.id);
            return Err(error);
        }
    }
    Ok(())
}

impl SessionState {
    #[cfg(test)]
    pub(super) async fn reply_permission(
        &self,
        context: ClientEventContext,
        permission: PermissionId,
        decision: PermissionDecision,
    ) -> Result<(), AcpError> {
        self.reply_permission_at_generation(
            context,
            permission,
            decision,
            self.cancellation_generation(),
        )
        .await
    }

    pub(super) async fn reply_permission_at_generation(
        &self,
        context: ClientEventContext,
        permission: PermissionId,
        decision: PermissionDecision,
        generation: u64,
    ) -> Result<(), AcpError> {
        let _guard = self.submission_lock.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(AcpError::Internal("session is closed".into()));
        }
        if self.cancellation_generation() != generation {
            return Err(self.cancellation_error());
        }
        let request = Request::PermissionReply {
            permission,
            decision,
            reason: None,
        };
        let request_name = request.name();
        match self.request_with_retry(context, request).await? {
            Reply::Ok => Ok(()),
            Reply::Error { message } if message == "unknown permission request" => Ok(()),
            Reply::Error { message } => Err(AcpError::Client(ClientError::Daemon(message))),
            other => Err(AcpError::Client(ClientError::UnexpectedReply {
                request: request_name.to_string(),
                reply: format!("{other:?}"),
            })),
        }
    }
}

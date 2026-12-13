//! Send session requests and recover their connection context after reconnects.

use super::*;

pub(super) fn expect_session_ok(request_name: &'static str, reply: Reply) -> Result<(), AcpError> {
    match reply {
        Reply::Ok => Ok(()),
        Reply::Error { message } => Err(AcpError::Client(ClientError::Daemon(message))),
        other => Err(AcpError::Client(ClientError::UnexpectedReply {
            request: request_name.to_string(),
            reply: format!("{other:?}"),
        })),
    }
}

pub(super) fn context_not_older(
    candidate: &ClientEventContext,
    stored: &ClientEventContext,
) -> bool {
    candidate.connection_epoch > stored.connection_epoch
        || (candidate.connection_epoch == stored.connection_epoch
            && candidate.session_epoch >= stored.session_epoch)
}

pub(super) async fn send_session_ok(
    client: &Client,
    context: ClientEventContext,
    request: Request,
) -> Result<(), AcpError> {
    let request_name = request.name();
    expect_session_ok(
        request_name,
        client.request_session_for(context, request).await?,
    )
}

pub(super) async fn send_session_ok_with_retry(
    session: &SessionState,
    context: ClientEventContext,
    request: Request,
) -> Result<(), AcpError> {
    let request_name = request.name();
    expect_session_ok(
        request_name,
        session.request_with_retry(context, request).await?,
    )
}

pub(super) async fn request_prompt_snapshot_with_retry(
    session: &SessionState,
    context: ClientEventContext,
) -> Result<(ClientEventContext, SessionSnapshot), AcpError> {
    for attempt in 0..SESSION_REQUEST_MAX_ATTEMPTS {
        match session
            .request_with_retry(context.clone(), Request::GetSnapshot)
            .await
        {
            Ok(Reply::Snapshot(snapshot)) => {
                return Ok((session.captured_context().await, snapshot));
            }
            Ok(Reply::Error { message: _ }) if attempt + 1 < SESSION_REQUEST_MAX_ATTEMPTS => {}
            Ok(Reply::Error { message }) => {
                return Err(AcpError::Client(ClientError::Daemon(message)));
            }
            Ok(other) => {
                return Err(AcpError::Client(ClientError::UnexpectedReply {
                    request: "get_snapshot".into(),
                    reply: format!("{other:?}"),
                }));
            }
            Err(error) => return Err(error),
        }
    }
    Err(AcpError::Client(ClientError::Disconnected))
}

impl SessionState {
    pub(super) async fn remember_context(&self, context: &ClientEventContext) {
        if context.session.as_ref() != Some(&self.id) {
            return;
        }
        let mut stored = self.context.lock().await;
        if context_not_older(context, &stored) {
            *stored = context.clone();
        }
    }

    pub(super) async fn captured_context(&self) -> ClientEventContext {
        let current = self.client.event_context();
        let mut stored = self.context.lock().await;
        if current.session.as_ref() != Some(&self.id) {
            return current;
        }
        if !context_not_older(&current, &stored) {
            return current;
        }
        if current != *stored {
            *stored = current.clone();
        }
        current
    }

    async fn wait_for_reconnected_context(
        &self,
        previous: &ClientEventContext,
        events: &mut broadcast::Receiver<ClientEvent>,
    ) -> Result<ClientEventContext, ClientError> {
        let deadline = tokio::time::Instant::now() + RECONNECT_CONTEXT_TIMEOUT;
        loop {
            let current = self.client.event_context();
            if current.session.is_some() && current.session.as_ref() != Some(&self.id) {
                return Err(ClientError::StaleSession);
            }
            if current.session.as_ref() == Some(&self.id)
                && (current.connection_epoch > previous.connection_epoch
                    || (current.connection_epoch == previous.connection_epoch
                        && current.session_epoch > previous.session_epoch))
            {
                return Ok(current);
            }
            let connected = match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Ok(ClientEvent::Connected { context, .. })) => context,
                Ok(Ok(_)) => continue,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) | Err(_) => return Err(ClientError::Disconnected),
            };
            if connected.session.as_ref() == Some(&self.id)
                && (connected.connection_epoch > previous.connection_epoch
                    || (connected.connection_epoch == previous.connection_epoch
                        && connected.session_epoch > previous.session_epoch))
            {
                return Ok(connected);
            }
        }
    }

    pub(super) async fn request_with_retry(
        &self,
        mut context: ClientEventContext,
        request: Request,
    ) -> Result<Reply, AcpError> {
        let mut events = self.events.subscribe();
        for attempt in 0..SESSION_REQUEST_MAX_ATTEMPTS {
            match self
                .client
                .request_session_for(context.clone(), request.clone())
                .await
            {
                Ok(reply) => return Ok(reply),
                Err(
                    ClientError::Disconnected | ClientError::StaleSession | ClientError::Timeout(_),
                ) if attempt + 1 < SESSION_REQUEST_MAX_ATTEMPTS => {
                    context = self
                        .wait_for_reconnected_context(&context, &mut events)
                        .await?;
                    self.remember_context(&context).await;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(AcpError::Client(ClientError::Disconnected))
    }
}

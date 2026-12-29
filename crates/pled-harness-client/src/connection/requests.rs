//! Session transitions, request scoping and pending reply ownership.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use pled_harness_types::{
    Attach, AttachEnvelope, Envelope, Reply, Request, SessionId, SessionSnapshot,
};
use tokio::sync::oneshot;

use super::Client;
use crate::{
    AttachAttempt, ClientError, ClientEventContext, LifecycleState,
    lifecycle::clear_unacknowledged_attach_state, lock,
};

enum RequestScope {
    Unscoped,
    Session(ClientEventContext),
    Attach(AttachAttempt),
}

fn requires_session(req: &Request) -> bool {
    !matches!(
        req,
        Request::Hello(_)
            | Request::Attach(_)
            | Request::Detach
            | Request::CloseSession
            | Request::Shutdown { .. }
            | Request::ShutdownIfIdle
            | Request::Ping
            | Request::ListSessions { .. }
            | Request::DeleteSession { .. }
            | Request::RenameSession { .. }
            | Request::CloneSession { .. }
            | Request::ArchiveSession { .. }
            | Request::PinSession { .. }
            | Request::BulkSessions { .. }
            | Request::SearchSessions { .. }
            | Request::RuntimeStats
            | Request::ListModels
            | Request::RefreshModels
            | Request::ListMcpServers
            | Request::McpCli { .. }
            | Request::RestartMcpServer { .. }
            | Request::SetMcpServerEnabled { .. }
            | Request::GetMcpPrompt { .. }
            | Request::ListPlugins
            | Request::RunPluginCommand { .. }
            | Request::BrowseMarketplace { .. }
            | Request::InstallPlugin { .. }
            | Request::UninstallPlugin { .. }
            | Request::ListAuth
            | Request::Login { .. }
            | Request::CancelLogin { .. }
            | Request::RefreshRateLimits { .. }
            | Request::ResetCredits { .. }
            | Request::RedeemResetCredit { .. }
            | Request::NetworkStatus
            | Request::NetworkRetest
            | Request::RemoteStatus
            | Request::RemoteStartPairing
            | Request::RemoteStartLocalPairing
            | Request::RemoteCancelPairing
            | Request::RemoteRenameDevice { .. }
            | Request::RemoteRevokeDevice { .. }
            | Request::UpdateStatus
            | Request::UpdateCheck
            | Request::UpdateInstall
            | Request::TelemetryStatus
            | Request::TelemetrySetEnabled { .. }
            | Request::TelemetryNewId
            | Request::TelemetryDeleteData
            | Request::PreviewBugReport { .. }
            | Request::SubmitBugReport { .. }
            | Request::SubmitFeedback { .. }
            | Request::DiskUsage
            | Request::DiskClearCache
            | Request::DiskDeleteOldLogs
            | Request::UploadChunk { .. }
            | Request::VoiceStart { .. }
            | Request::VoiceChunk { .. }
            | Request::VoiceFinish { .. }
            | Request::VoiceCancel { .. }
            | Request::SetApiKey { .. }
            | Request::Logout { .. }
            | Request::SetAuthAccount { .. }
            | Request::GetUsageOverview { .. }
            | Request::GenerateMedia { .. }
            | Request::ListMemories { .. }
            | Request::SaveMemory { .. }
            | Request::DeleteMemory { .. }
            | Request::SetMemoryPinned { .. }
            | Request::ListPermissionRules { .. }
            | Request::MutatePermissionRule { .. }
            | Request::McpAuth { .. }
            | Request::CancelMcpAuth { .. }
            | Request::McpLogout { .. }
            | Request::ReloadPlugins
    )
}

struct PendingRequestGuard {
    id: u64,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    pending_attaches: Arc<Mutex<HashMap<u64, AttachAttempt>>>,
    lifecycle: Arc<LifecycleState>,
    attach: Option<AttachAttempt>,
    armed: bool,
}

impl PendingRequestGuard {
    fn new(
        id: u64,
        pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
        pending_attaches: Arc<Mutex<HashMap<u64, AttachAttempt>>>,
        lifecycle: Arc<LifecycleState>,
        attach: Option<AttachAttempt>,
    ) -> Self {
        Self {
            id,
            pending,
            pending_attaches,
            lifecycle,
            attach,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingRequestGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        lock(&self.pending).remove(&self.id);
        lock(&self.pending_attaches).remove(&self.id);
        if let Some(attempt) = self.attach.as_ref() {
            clear_unacknowledged_attach_state(&self.lifecycle, attempt);
        }
    }
}

impl Client {
    fn begin_attach(&self, attach: Attach) -> AttachAttempt {
        self.begin_attach_with_window(attach, None, None)
    }

    fn begin_attach_with_window(
        &self,
        attach: Attach,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> AttachAttempt {
        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let idempotency_key = SessionId::generate().as_str().to_owned();
        self.lifecycle.begin_attach_with_window(
            attach,
            request_id,
            idempotency_key,
            history_limit,
            after_item_seq,
        )
    }

    /// Attach to a session and return its snapshot; remembered for reconnects.
    pub async fn attach(&self, attach: Attach) -> Result<SessionSnapshot, ClientError> {
        self.attach_with_window(attach, None, None).await
    }

    /// Attach to a session requesting an optional chunk size and delta anchor.
    pub async fn attach_with_window(
        &self,
        attach: Attach,
        history_limit: Option<u32>,
        after_item_seq: Option<u64>,
    ) -> Result<SessionSnapshot, ClientError> {
        let _guard = self.session_gate.write().await;
        let attempt = self.begin_attach_with_window(attach, history_limit, after_item_seq);
        self.attach_inner(attempt).await
    }

    pub async fn retry_attach(&self, attach: Attach) -> Result<SessionSnapshot, ClientError> {
        let _guard = self.session_gate.write().await;
        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let Some(attempt) = self.lifecycle.retry_attach(&attach, request_id) else {
            return Err(ClientError::StaleSession);
        };
        log::info!("retrying attach: {:?}", attempt.target);
        self.attach_inner(attempt).await
    }

    async fn attach_inner(&self, attempt: AttachAttempt) -> Result<SessionSnapshot, ClientError> {
        log::info!("attaching to session: {:?}", attempt.target);
        let reply = self
            .request_inner(
                Request::Attach(attempt.target.clone()),
                RequestScope::Attach(attempt.clone()),
            )
            .await?;
        match reply {
            Reply::Attached(snapshot) => {
                if !self
                    .lifecycle
                    .is_attach_current(&attempt, &snapshot.meta.id)
                {
                    return Err(ClientError::StaleSession);
                }
                log::info!("attached to session {}", snapshot.meta.id);
                Ok(snapshot)
            }
            Reply::Error { message } => {
                self.clear_failed_attach(&attempt);
                log::warn!("failed to attach to session: {message}");
                Err(ClientError::Daemon(message))
            }
            Reply::NoModel => {
                self.clear_failed_attach(&attempt);
                log::warn!("failed to attach to session: no model configured");
                Err(ClientError::NoModel)
            }
            other => {
                self.clear_failed_attach(&attempt);
                Err(ClientError::UnexpectedReply {
                    request: "attach".into(),
                    reply: format!("{other:?}"),
                })
            }
        }
    }

    /// Detach and attach as one ordered transition on the connection.
    pub async fn switch_session(&self, attach: Attach) -> Result<SessionSnapshot, ClientError> {
        let _guard = self.session_gate.write().await;
        let attempt = self.begin_attach(attach);
        let detach = self
            .request_inner(Request::Detach, RequestScope::Unscoped)
            .await;
        match detach {
            Ok(Reply::Ok) => {}
            Ok(Reply::Error { message }) => {
                self.clear_failed_attach(&attempt);
                return Err(ClientError::Daemon(message));
            }
            Ok(other) => {
                self.clear_failed_attach(&attempt);
                return Err(ClientError::UnexpectedReply {
                    request: "detach".into(),
                    reply: format!("{other:?}"),
                });
            }
            Err(error) => return Err(error),
        }
        self.attach_inner(attempt).await
    }

    /// Send a request and await its reply (with `request_timeout`).
    pub async fn request(&self, req: Request) -> Result<Reply, ClientError> {
        self.request_with_timeout(req, self.opts.request_timeout)
            .await
    }

    /// Send a request with a caller-specified timeout (used by long-running STT finalize).
    pub async fn request_with_timeout(
        &self,
        req: Request,
        timeout: std::time::Duration,
    ) -> Result<Reply, ClientError> {
        match req {
            Request::Attach(attach) => self.attach(attach).await.map(Reply::Attached),
            Request::Detach => self.detach().await,
            Request::Hello(_) => Err(ClientError::InvalidSequenceRequest { request: "hello" }),
            req if requires_session(&req) => self.request_session_with_timeout(req, timeout).await,
            req => {
                self.request_inner_with_timeout(req, RequestScope::Unscoped, timeout)
                    .await
            }
        }
    }

    async fn detach(&self) -> Result<Reply, ClientError> {
        let _guard = self.session_gate.write().await;
        self.lifecycle.begin_detach();
        self.request_inner(Request::Detach, RequestScope::Unscoped)
            .await
    }

    pub async fn close_session(&self) -> Result<Reply, ClientError> {
        let _guard = self.session_gate.write().await;
        let context = self.lifecycle.context();
        if context.session.is_none() {
            return Err(ClientError::StaleSession);
        }
        let reply = self
            .request_inner(Request::CloseSession, RequestScope::Session(context))
            .await?;
        if matches!(reply, Reply::Ok) {
            self.lifecycle.begin_detach();
        }
        Ok(reply)
    }

    pub async fn request_session_for(
        &self,
        context: ClientEventContext,
        req: Request,
    ) -> Result<Reply, ClientError> {
        if !requires_session(&req) {
            return Err(ClientError::InvalidSequenceRequest {
                request: req.name(),
            });
        }
        if context.session.is_none() {
            return Err(ClientError::StaleSession);
        }
        let _guard = self.session_gate.read().await;
        self.request_inner(req, RequestScope::Session(context))
            .await
    }

    pub async fn request_sequence<I>(
        &self,
        context: ClientEventContext,
        requests: I,
    ) -> Result<Vec<Reply>, ClientError>
    where
        I: IntoIterator<Item = Request>,
    {
        if context.session.is_none() {
            return Err(ClientError::StaleSession);
        }
        let requests = requests.into_iter().collect::<Vec<_>>();
        let _guard = self.session_gate.read().await;
        if !self.lifecycle.is_context_current(&context) {
            return Err(ClientError::StaleSession);
        }
        if let Some(request) = requests.iter().find(|request| !requires_session(request)) {
            return Err(ClientError::InvalidSequenceRequest {
                request: request.name(),
            });
        }
        let mut replies = Vec::with_capacity(requests.len());
        for request in requests {
            let reply = self
                .request_inner(request, RequestScope::Session(context.clone()))
                .await?;
            match reply {
                Reply::Error { message } => return Err(ClientError::Daemon(message)),
                Reply::FusionRejected { reason } => {
                    return Err(ClientError::FusionRejected(reason));
                }
                reply => replies.push(reply),
            }
        }
        Ok(replies)
    }

    /// Send a session-bound request while holding the session transition gate.
    pub async fn request_session(&self, req: Request) -> Result<Reply, ClientError> {
        let context = self.event_context();
        self.request_session_for(context, req).await
    }

    async fn request_session_with_timeout(
        &self,
        req: Request,
        timeout: std::time::Duration,
    ) -> Result<Reply, ClientError> {
        let context = self.event_context();
        if context.session.is_none() {
            return Err(ClientError::StaleSession);
        }
        let _guard = self.session_gate.read().await;
        self.request_inner_with_timeout(req, RequestScope::Session(context), timeout)
            .await
    }

    fn clear_failed_attach(&self, attempt: &AttachAttempt) {
        let _ = self.lifecycle.clear_failed_attach(attempt);
    }

    async fn request_inner(&self, req: Request, scope: RequestScope) -> Result<Reply, ClientError> {
        self.request_inner_with_timeout(req, scope, self.opts.request_timeout)
            .await
    }

    async fn request_inner_with_timeout(
        &self,
        req: Request,
        scope: RequestScope,
        timeout: std::time::Duration,
    ) -> Result<Reply, ClientError> {
        if !self.is_connected() {
            return Err(ClientError::Disconnected);
        }
        let attach_metadata = match &scope {
            RequestScope::Attach(attempt) => Some(attempt.clone()),
            RequestScope::Unscoped | RequestScope::Session(_) => None,
        };
        let id = attach_metadata
            .as_ref()
            .map(|attempt| attempt.request_id)
            .unwrap_or_else(|| self.next_id.fetch_add(1, Ordering::Relaxed));
        let req_name = req.name();
        let (tx, rx) = oneshot::channel();
        let mut pending_guard = PendingRequestGuard::new(
            id,
            self.pending.clone(),
            self.pending_attaches.clone(),
            self.lifecycle.clone(),
            attach_metadata.clone(),
        );
        lock(&self.pending).insert(id, tx);
        if let Some(attempt) = &attach_metadata {
            lock(&self.pending_attaches).insert(id, attempt.clone());
        }

        let subscribed = if let Request::Subscribe { agents, all } = &req {
            Some((agents.clone(), *all))
        } else {
            None
        };
        let envelope = Envelope { id, req };
        let serialized = match attach_metadata.as_ref() {
            Some(attempt) => serde_json::to_string(&AttachEnvelope {
                envelope,
                idempotency_key: Some(attempt.idempotency_key.clone()),
                history_limit: attempt.history_limit,
                after_item_seq: attempt.after_item_seq,
            }),
            None => serde_json::to_string(&envelope),
        };
        let mut line = match serialized {
            Ok(line) => line,
            Err(error) => return Err(ClientError::Json(error)),
        };
        if line.len() > super::reconnect::MAX_NDJSON_LINE {
            return Err(ClientError::Daemon(format!(
                "request {req_name} is {} bytes, over the {} byte wire limit",
                line.len(),
                super::reconnect::MAX_NDJSON_LINE,
            )));
        }
        line.push('\n');
        let writer = lock(&self.writer_tx).clone();
        let Some(writer) = writer else {
            return Err(ClientError::Disconnected);
        };
        let deadline = tokio::time::Instant::now() + timeout;
        let permit = tokio::select! {
            _ = self.cancel_token.cancelled() => {
                return Err(ClientError::Disconnected);
            }
            result = tokio::time::timeout_at(deadline, writer.reserve()) => {
                match result {
                    Ok(Ok(permit)) => permit,
                    Ok(Err(_)) => {
                        return Err(ClientError::Disconnected);
                    }
                    Err(_) => {
                        return Err(ClientError::Timeout(req_name));
                    }
                }
            }
        };
        {
            let _transition = lock(&self.lifecycle.transition_lock);
            let current = match &scope {
                RequestScope::Unscoped => true,
                RequestScope::Session(expected) => self.lifecycle.context_unlocked() == *expected,
                RequestScope::Attach(attempt) => {
                    self.lifecycle.outgoing_attach_is_current_unlocked(attempt)
                }
            };
            if !current {
                drop(permit);
                return Err(ClientError::StaleSession);
            }
            if let Some(subscribed) = subscribed {
                // Recorded as it is sent: a reconnect racing the reply still replays
                // the newest interest, not the one the lost connection had.
                *lock(&self.interest) = Some(subscribed);
            }
            permit.send(line);
        }

        match tokio::time::timeout_at(deadline, rx).await {
            Ok(Ok(reply)) => {
                if let Reply::Snapshot(snapshot) = &reply {
                    let _ = self.lifecycle.observe_snapshot(snapshot);
                }
                pending_guard.disarm();
                Ok(reply)
            }
            Ok(Err(_)) => Err(ClientError::Disconnected),
            Err(_) => Err(ClientError::Timeout(req_name)),
        }
    }
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod requests_tests;

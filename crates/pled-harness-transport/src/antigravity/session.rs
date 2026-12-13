//! Per-session handle, model-apply helper, and turn stream for [`super::AntigravityTransport`].

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures::Stream;
use pled_harness_types::Effort;
use serde_json::json;
use tokio::sync::{Mutex, mpsc};

use crate::antigravity::models::{resolve_model_id, split_effort_suffix};
use crate::antigravity::protocol::{
    build_load_session_params, build_prompt_blocks, map_prompt_response, map_session_update,
    parse_config_option_flags,
};
use crate::antigravity::rpc::RpcProcess;
use crate::antigravity::rpc_io::TurnMsg;
use crate::antigravity::{
    CLOSE_RPC_TIMEOUT, CONTROL_RPC_TIMEOUT, LOGIN_HINT, ProcessSlot, TransportInner,
};
use crate::{
    SessionSpec, TransportError, TransportEvent, TransportModel, TransportSession, TurnStream,
    UserInput,
};

pub(super) struct SessionState {
    pub(super) spec: SessionSpec,
    pub(super) guard: SessionGuard,
    pub(super) pending_seed: Option<String>,
    pub(super) has_model_config_option: bool,
    pub(super) has_thought_level_config_option: bool,
}

struct Connection {
    slot: Arc<ProcessSlot>,
    proc: Arc<RpcProcess>,
}

impl Connection {
    fn close(self, session_id: Option<String>) -> impl Future<Output = ()> {
        // Detach the turn and permissions even if cleanup cannot be spawned.
        if let Some(sid) = &session_id {
            self.proc.unregister_session(sid);
        }
        async move {
            if let Some(sid) = session_id
                && self.proc.is_alive()
            {
                let _ = self
                    .proc
                    .request(
                        "session/close",
                        json!({ "sessionId": sid }),
                        Some(CLOSE_RPC_TIMEOUT),
                    )
                    .await;
            }
            self.slot.release().await;
        }
    }
}

/// Reserve the slot before the first session RPC, including for probes and
/// pending opens. A successful open hands the reservation to the live session.
pub(super) struct SessionGuard {
    connection: Option<Connection>,
    pub(super) session_id: Option<String>,
}

impl SessionGuard {
    pub(super) fn new(slot: Arc<ProcessSlot>, proc: Arc<RpcProcess>) -> Self {
        Self {
            connection: Some(Connection { slot, proc }),
            session_id: None,
        }
    }

    pub(super) async fn cleanup_now(&mut self) {
        if let Some(connection) = self.connection.take() {
            connection.close(self.session_id.take()).await;
        }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        let Some(connection) = self.connection.take() else {
            return;
        };
        let close = connection.close(self.session_id.take());
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(close);
        }
    }
}

/// One multiplexed ACP session running on its prompt's shared `agy acp` process.
pub(super) struct AntigravitySession {
    inner: Arc<TransportInner>,
    external_id: String,
    state: Mutex<SessionState>,
}

impl AntigravitySession {
    pub(super) fn new(
        inner: Arc<TransportInner>,
        external_id: String,
        state: SessionState,
    ) -> Self {
        Self {
            inner,
            external_id,
            state: Mutex::new(state),
        }
    }

    async fn ensure_loaded(
        &self,
        state: &mut SessionState,
    ) -> Result<Arc<RpcProcess>, TransportError> {
        let Some(connection) = state.guard.connection.as_mut() else {
            return Err(TransportError::Protocol("session is closed".to_string()));
        };
        let proc = connection.slot.ensure_process(&self.inner.config).await?;
        if !Arc::ptr_eq(&connection.proc, &proc) {
            let params = build_load_session_params(&self.external_id, &state.spec);
            let resp = proc
                .request("session/load", params, Some(CONTROL_RPC_TIMEOUT))
                .await
                .map_err(|err| err.into_transport_error(LOGIN_HINT))?;
            let (has_model, has_thought) = parse_config_option_flags(&resp);
            if has_model || has_thought {
                state.has_model_config_option = has_model;
                state.has_thought_level_config_option = has_thought;
            }
            proc.set_session_allowed_tools(&self.external_id, state.spec.mcp.tools.clone());
            if !state.spec.model.is_empty() {
                let catalog = self.inner.cached_models().await;
                apply_session_model(
                    &proc,
                    &self.external_id,
                    &state.spec.model,
                    state.spec.effort,
                    None,
                    catalog.as_deref(),
                    state.has_model_config_option,
                    state.has_thought_level_config_option,
                )
                .await?;
            }
            connection.proc = Arc::clone(&proc);
        }
        Ok(proc)
    }
}

#[async_trait]
impl TransportSession for AntigravitySession {
    fn external_id(&self) -> Option<String> {
        Some(self.external_id.clone())
    }

    async fn send(&self, input: UserInput) -> Result<TurnStream, TransportError> {
        let mut state = self.state.lock().await;
        let proc = self.ensure_loaded(&mut state).await?;
        let session_id = self.external_id.clone();
        let blocks = build_prompt_blocks(&input, state.pending_seed.as_deref());
        let (prompt_id, rx) = proc
            .start_prompt(&session_id, blocks)
            .await
            .map_err(|err| err.into_transport_error(LOGIN_HINT))?;
        state.pending_seed = None;
        drop(state);

        Ok(Box::pin(AntigravityTurnStream::new(
            proc, session_id, prompt_id, rx,
        )))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        let state = self.state.lock().await;
        if let Some(connection) = &state.guard.connection
            && connection.proc.is_alive()
        {
            connection
                .proc
                .notify("session/cancel", json!({ "sessionId": self.external_id }))
                .await
                .map_err(|err| err.into_transport_error(LOGIN_HINT))?;
        }
        Ok(())
    }

    async fn set_model(&self, model: &str, effort: Option<Effort>) -> Result<(), TransportError> {
        let mut state = self.state.lock().await;
        let proc = self.ensure_loaded(&mut state).await?;
        let catalog = self.inner.cached_models().await;
        apply_session_model(
            &proc,
            &self.external_id,
            model,
            effort,
            None,
            catalog.as_deref(),
            state.has_model_config_option,
            state.has_thought_level_config_option,
        )
        .await?;
        state.spec.model = model.to_string();
        state.spec.effort = effort;
        Ok(())
    }

    async fn close(&self) {
        self.state.lock().await.guard.cleanup_now().await;
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_session_model(
    proc: &RpcProcess,
    session_id: &str,
    model: &str,
    effort: Option<Effort>,
    current_model_id: Option<&str>,
    catalog: Option<&[TransportModel]>,
    has_model_config_option: bool,
    has_thought_level_config_option: bool,
) -> Result<(), TransportError> {
    let target_id = resolve_model_id(model, effort, catalog);
    if current_model_id == Some(target_id.as_str()) {
        return Ok(());
    }

    match proc
        .request(
            "session/set_model",
            json!({
                "sessionId": session_id,
                "modelId": target_id,
            }),
            Some(CONTROL_RPC_TIMEOUT),
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(err) if err.is_method_not_found() => {
            if !has_model_config_option {
                return Err(TransportError::Unsupported("session/set_model"));
            }
            let (base_model, resolved_effort) = match split_effort_suffix(&target_id) {
                Some((base, eff)) => (base.to_string(), Some(eff)),
                None => (target_id.clone(), effort),
            };
            proc.request(
                "session/set_config_option",
                json!({
                    "sessionId": session_id,
                    "configId": "model",
                    "value": base_model,
                }),
                Some(CONTROL_RPC_TIMEOUT),
            )
            .await
            .map_err(|e| {
                if e.is_method_not_found() {
                    TransportError::Unsupported("session/set_config_option")
                } else {
                    e.into_transport_error(LOGIN_HINT)
                }
            })?;
            if has_thought_level_config_option && let Some(eff) = resolved_effort {
                let _ = proc
                    .request(
                        "session/set_config_option",
                        json!({
                            "sessionId": session_id,
                            "configId": "thought_level",
                            "value": eff.as_str(),
                        }),
                        Some(CONTROL_RPC_TIMEOUT),
                    )
                    .await;
            }
            Ok(())
        }
        Err(err) => Err(err.into_transport_error(LOGIN_HINT)),
    }
}

struct AntigravityTurnStream {
    proc: Arc<RpcProcess>,
    prompt_id: u64,
    pending: VecDeque<TransportEvent>,
    rx: mpsc::Receiver<TurnMsg>,
    tool_index: u32,
    finished: bool,
}

impl AntigravityTurnStream {
    fn new(
        proc: Arc<RpcProcess>,
        session_id: String,
        prompt_id: u64,
        rx: mpsc::Receiver<TurnMsg>,
    ) -> Self {
        let mut pending = VecDeque::with_capacity(2);
        pending.push_back(TransportEvent::ExternalSessionId(session_id));
        Self {
            proc,
            prompt_id,
            pending,
            rx,
            tool_index: 0,
            finished: false,
        }
    }
}

impl Drop for AntigravityTurnStream {
    fn drop(&mut self) {
        self.proc.unregister_prompt(self.prompt_id);
    }
}

impl Stream for AntigravityTurnStream {
    type Item = Result<TransportEvent, TransportError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(ev) = this.pending.pop_front() {
            return Poll::Ready(Some(Ok(ev)));
        }
        if this.finished {
            return Poll::Ready(None);
        }

        loop {
            match this.rx.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.finished = true;
                    return Poll::Ready(None);
                }
                Poll::Ready(Some(TurnMsg::Update(update))) => {
                    this.pending
                        .extend(map_session_update(&update, &mut this.tool_index));
                    if let Some(ev) = this.pending.pop_front() {
                        return Poll::Ready(Some(Ok(ev)));
                    }
                }
                Poll::Ready(Some(TurnMsg::PromptDone(Ok(result)))) => {
                    this.finished = true;
                    let item = map_prompt_response(&result);
                    return Poll::Ready(Some(item));
                }
                Poll::Ready(Some(TurnMsg::PromptDone(Err(err)))) => {
                    this.finished = true;
                    return Poll::Ready(Some(Err(err.into_transport_error(LOGIN_HINT))));
                }
            }
        }
    }
}

//! Per-session handle, model-apply helper, and transparent wake.

use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_types::Effort;
use serde_json::json;
use tokio::sync::Mutex;

use crate::antigravity::models::{
    fetch_cli_models, fold_models, resolve_model_id, split_effort_suffix,
};
use crate::antigravity::pool::{EvictableSession, PoolMode};
use crate::antigravity::protocol::{
    build_load_session_params, build_prompt_blocks, build_resume_session_params,
    parse_session_open_response,
};
use crate::antigravity::rpc::RpcProcess;
use crate::antigravity::stream::AntigravityTurnStream;
use crate::antigravity::{
    CLOSE_RPC_TIMEOUT, CONTROL_RPC_TIMEOUT, LOGIN_HINT, ProcessSlot, TransportInner,
};
use crate::{SessionSpec, TransportError, TransportModel, TransportSession, TurnStream, UserInput};

pub(super) struct SessionState {
    pub(super) spec: SessionSpec,
    pub(super) guard: SessionGuard,
    pub(super) pending_seed: Option<String>,
    pub(super) has_model_config_option: bool,
    pub(super) has_thought_level_config_option: bool,
    pub(super) use_http_mcp: bool,
    pub(super) closed: bool,
}

struct Connection {
    slot: Arc<ProcessSlot>,
    proc: Arc<RpcProcess>,
}

impl Connection {
    fn close(self, session_id: Option<String>) -> impl Future<Output = ()> {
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

/// Reserve the slot before the first session RPC; a successful open hands it to the session.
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

/// Shared core of one session so the LRU pool can hold a `Weak` eviction handle.
pub(super) struct SessionCore {
    inner: Arc<TransportInner>,
    local_id: u64,
    pool_mode: PoolMode,
    external_id: String,
    state: Arc<Mutex<SessionState>>,
}

impl EvictableSession for SessionCore {
    fn begin_evict(&self) -> Option<Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        let state = Arc::clone(&self.state);
        Some(Box::pin(async move {
            let mut st = state.lock().await;
            if !st.closed {
                st.guard.cleanup_now().await;
            }
        }))
    }
}

/// One ACP session (with LRU eviction + transparent `session/resume` wake + mid-turn `steer`).
pub(super) struct AntigravitySession {
    core: Arc<SessionCore>,
}

impl AntigravitySession {
    pub(super) fn new(
        inner: Arc<TransportInner>,
        local_id: u64,
        pool_mode: PoolMode,
        external_id: String,
        state: SessionState,
    ) -> Self {
        let core = Arc::new(SessionCore {
            inner: Arc::clone(&inner),
            local_id,
            pool_mode,
            external_id: external_id.clone(),
            state: Arc::new(Mutex::new(state)),
        });
        inner.pool.register_live(
            local_id,
            pool_mode,
            external_id,
            false,
            Arc::downgrade(&(Arc::clone(&core) as Arc<dyn EvictableSession>)),
        );
        Self { core }
    }

    async fn ensure_loaded(
        &self,
        state: &mut SessionState,
    ) -> Result<Arc<RpcProcess>, TransportError> {
        if state.closed {
            return Err(TransportError::Protocol("session is closed".to_string()));
        }
        let needs_wake = state.guard.connection.is_none();
        let (slot, proc) = if let Some(connection) = state.guard.connection.as_ref() {
            let proc = connection
                .slot
                .ensure_process(
                    &self.core.inner,
                    self.core.pool_mode == PoolMode::PerSession,
                    state.use_http_mcp,
                )
                .await?;
            if Arc::ptr_eq(&connection.proc, &proc) {
                return Ok(proc);
            }
            (Arc::clone(&connection.slot), proc)
        } else {
            let slot = self.core.inner.slot(Some((
                state.spec.system.stable.clone(),
                state.spec.native_web_search,
            )));
            let proc = slot
                .ensure_process(
                    &self.core.inner,
                    self.core.pool_mode == PoolMode::PerSession,
                    state.use_http_mcp,
                )
                .await?;
            (slot, proc)
        };

        let effective_http = state.use_http_mcp && proc.capabilities().mcp_http;
        let parsed =
            resume_or_load_session(&proc, &self.core.external_id, &state.spec, effective_http)
                .await?;
        if !parsed.available_models.is_empty() {
            let folded = fold_models(&parsed.available_models, parsed.current_model_id.as_deref());
            self.core.inner.set_cached_models(folded).await;
        }
        if parsed.has_model_config_option || parsed.has_thought_level_config_option {
            state.has_model_config_option = parsed.has_model_config_option;
            state.has_thought_level_config_option = parsed.has_thought_level_config_option;
        }
        proc.set_session_allowed_tools(
            &self.core.external_id,
            state.spec.mcp.tools.clone(),
            state.spec.native_web_search,
        );
        if !state.spec.model.is_empty() {
            let catalog =
                ensure_catalog_if_needed(&self.core.inner, state.spec.effort.is_some()).await;
            apply_session_model(
                &proc,
                &self.core.external_id,
                &state.spec.model,
                state.spec.effort,
                parsed.current_model_id.as_deref(),
                catalog.as_deref(),
                state.has_model_config_option,
                state.has_thought_level_config_option,
            )
            .await?;
        }
        if needs_wake {
            state.guard = SessionGuard::new(slot, Arc::clone(&proc));
            state.guard.session_id = Some(self.core.external_id.clone());
        } else if let Some(connection) = state.guard.connection.as_mut() {
            connection.proc = Arc::clone(&proc);
        }
        self.core
            .inner
            .pool
            .set_external_id(self.core.local_id, self.core.external_id.clone());
        Ok(proc)
    }
}

impl Drop for AntigravitySession {
    fn drop(&mut self) {
        self.core.inner.pool.remove(self.core.local_id);
    }
}

#[async_trait]
impl TransportSession for AntigravitySession {
    fn external_id(&self) -> Option<String> {
        Some(self.core.external_id.clone())
    }

    async fn send(&self, input: UserInput) -> Result<TurnStream, TransportError> {
        let victims = self.core.inner.pool.mark_busy(
            self.core.local_id,
            self.core.pool_mode,
            self.core.inner.config.max_live,
        );
        self.core.inner.pool.run_evictions(victims).await;

        let mut state = self.core.state.lock().await;
        let proc = match self.ensure_loaded(&mut state).await {
            Ok(p) => p,
            Err(err) => {
                let overflow = self
                    .core
                    .inner
                    .pool
                    .on_turn_finished(self.core.local_id, self.core.inner.config.max_live);
                self.core.inner.pool.spawn_evictions(overflow);
                return Err(err);
            }
        };
        let session_id = self.core.external_id.clone();
        let blocks = build_prompt_blocks(&input, state.pending_seed.as_deref());
        let (prompt_id, inbox) = match proc.start_prompt(&session_id, blocks).await {
            Ok(res) => res,
            Err(err) => {
                let overflow = self
                    .core
                    .inner
                    .pool
                    .on_turn_finished(self.core.local_id, self.core.inner.config.max_live);
                self.core.inner.pool.spawn_evictions(overflow);
                return Err(err.into_transport_error(LOGIN_HINT));
            }
        };
        state.pending_seed = None;
        drop(state);

        Ok(Box::pin(AntigravityTurnStream::new(
            Arc::clone(&self.core.inner),
            self.core.local_id,
            proc,
            session_id,
            prompt_id,
            inbox,
        )))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        let state = self.core.state.lock().await;
        if let Some(connection) = &state.guard.connection
            && connection.proc.is_alive()
        {
            connection
                .proc
                .notify(
                    "session/cancel",
                    json!({ "sessionId": self.core.external_id }),
                )
                .await
                .map_err(|err| err.into_transport_error(LOGIN_HINT))?;
        }
        Ok(())
    }

    async fn set_model(&self, model: &str, effort: Option<Effort>) -> Result<(), TransportError> {
        let mut state = self.core.state.lock().await;
        let proc = self.ensure_loaded(&mut state).await?;
        let catalog = ensure_catalog_if_needed(&self.core.inner, effort.is_some()).await;
        apply_session_model(
            &proc,
            &self.core.external_id,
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
        self.core.inner.pool.remove(self.core.local_id);
        let mut state = self.core.state.lock().await;
        state.closed = true;
        state.guard.cleanup_now().await;
    }

    fn supports_mid_turn_steer(&self) -> bool {
        true
    }

    async fn steer(&self, input: UserInput) -> Result<(), TransportError> {
        let state = self.core.state.lock().await;
        let Some(connection) = &state.guard.connection else {
            return Err(TransportError::Protocol(
                "session is not active".to_string(),
            ));
        };
        let blocks = build_prompt_blocks(&input, None);
        connection
            .proc
            .steer_prompt(&self.core.external_id, blocks)
            .await
            .map_err(|err| err.into_transport_error(LOGIN_HINT))
    }
}

pub(super) async fn resume_or_load_session(
    proc: &RpcProcess,
    session_id: &str,
    spec: &SessionSpec,
    use_http_mcp: bool,
) -> Result<crate::antigravity::protocol::SessionOpenParsed, TransportError> {
    if proc.capabilities().resume_session {
        let params = build_resume_session_params(session_id, spec, use_http_mcp);
        match proc
            .request("session/resume", params, Some(CONTROL_RPC_TIMEOUT))
            .await
        {
            Ok(resp) => return parse_session_open_response(&resp, Some(session_id)),
            Err(err) if err.is_method_not_found() => {
                // Fall back to `session/load` below.
            }
            Err(err) => return Err(err.into_transport_error(LOGIN_HINT)),
        }
    }
    let params = build_load_session_params(session_id, spec, use_http_mcp);
    let resp = proc
        .request("session/load", params, Some(CONTROL_RPC_TIMEOUT))
        .await
        .map_err(|err| err.into_transport_error(LOGIN_HINT))?;
    parse_session_open_response(&resp, Some(session_id))
}

pub(super) async fn ensure_catalog_if_needed(
    inner: &TransportInner,
    has_effort: bool,
) -> Option<Vec<TransportModel>> {
    if let Some(cached) = inner.cached_models().await {
        return Some(cached);
    }
    if !has_effort {
        return None;
    }
    if let Ok(Some(fetched)) = fetch_cli_models(&inner.config).await {
        inner.set_cached_models(fetched.clone()).await;
        return Some(fetched);
    }
    None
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
    let model_already_set = current_model_id == Some(target_id.as_str());
    let unresolved_effort =
        catalog.is_none_or(|c| !c.iter().any(|m| m.id == model)) && effort.is_some();

    if !model_already_set {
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
            Ok(_) => {}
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
                return Ok(());
            }
            Err(err) => return Err(err.into_transport_error(LOGIN_HINT)),
        }
    }

    // When catalog was cold so `modelId` stayed un-suffixed, apply effort safely via configOption.
    if unresolved_effort
        && has_thought_level_config_option
        && let Some(eff) = effort
    {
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

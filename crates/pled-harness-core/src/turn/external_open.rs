//! Lazy open, reuse, model-switch, prompt-change, and history-seed wiring for
//! external turns.

use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_mcp::server::HttpMcpHub;
use pled_harness_transport::{
    LoopTransport, McpServerSpec, SessionSpec, SystemPrompt, TransportError, TransportSession,
    UserInput,
};
use pled_harness_types::{AntigravityMcpTransport, Effort, ModelRoute, Role, ToolDefinition};
use tokio_util::sync::CancellationToken;

use super::external_helpers::{
    append_wire_tool_note, build_dynamic_context_update, build_history_seed, dynamic_prompt_hash,
    dynamic_section_hashes, messages_to_user_input, persist_external_id_if_changed,
    prepend_context_update, seed_token_cap, split_prior_and_current, stable_prompt_and_tools_hash,
};
use crate::agent::Agent;
use crate::agent::external::{ExternalState, SentUserSeqs};
use crate::session::Session;
use crate::transport_mcp::TransportMcpEndpoint;

pub(super) struct ReadyExternal {
    pub(super) ext_session: Arc<dyn TransportSession>,
    pub(super) mcp: Arc<TransportMcpEndpoint>,
    pub(super) input: UserInput,
    pub(super) model_route: ModelRoute,
}

pub(super) enum EnsureOutcome {
    Ready(ReadyExternal),
    Interrupted,
    Failed(String),
}

/// Ensure `agent.external` holds an open [`ExternalState`] matching `transport`,
/// `model_route`, `effort`, and `(system_static, tools_def)`, opening lazily
/// (with `resume` or history `seed`) when needed and preparing the `UserInput`
/// for the next `send()`.
///
/// The `agent.external` mutex is released before returning so streaming,
/// MCP tool execution, and compaction never contend on it.
#[allow(clippy::too_many_arguments)]
pub(super) async fn ensure_external_session(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    provider: &dyn pled_harness_provider::Provider,
    transport: &Arc<dyn LoopTransport>,
    model_route: &ModelRoute,
    effort: Effort,
    system_static: &str,
    system_dynamic: &str,
    tools_def: &[ToolDefinition],
    native_web_search_tool: Option<&'static str>,
) -> EnsureOutcome {
    agent.commit_pending_user_messages();

    // Apply any model/effort change recorded while an earlier external turn ran.
    let mut effective_model = model_route.model.clone();
    let mut effective_effort = effort;
    if let Some(pending) = agent.take_pending_external_route() {
        if pending.route.provider == transport.id() {
            effective_model = pending.route.model;
            effective_effort = pending.effort;
        } else {
            // Switch targets a different provider; preserve it until this turn exits.
            agent.set_pending_external_route(Some(pending));
        }
    }
    let effective_route = ModelRoute::new(transport.id(), effective_model.clone());

    let native_web_search = native_web_search_tool.is_some();
    let stable_hash = stable_prompt_and_tools_hash(system_static, tools_def, native_web_search);
    let dynamic_hash = dynamic_prompt_hash(system_dynamic);

    let mut guard = agent.external.lock().await;

    // Reuse an already-open session if it matches this transport and stable prompt/tools
    // (and model/effort can be switched in place if they changed).
    if let Some(existing) = guard.as_mut() {
        let same_transport = existing.transport_id == transport.id();
        let stable_changed = existing.stable_hash != stable_hash;
        let needs_model_change =
            existing.model != effective_model || existing.effort != effective_effort;
        let keep = if !same_transport || stable_changed {
            false
        } else if needs_model_change {
            match existing
                .session
                .set_model(&effective_model, Some(effective_effort))
                .await
            {
                Ok(()) => {
                    existing.model = effective_model.clone();
                    existing.effort = effective_effort;
                    true
                }
                Err(TransportError::Unsupported(_)) | Err(_) => false,
            }
        } else {
            true
        };

        if keep {
            let rows = agent
                .history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .rows();
            let new_user_rows: Vec<(u64, Arc<pled_harness_types::Message>)> = rows
                .iter()
                .filter(|(seq, msg)| msg.role == Role::User && !existing.sent_users.contains(*seq))
                .cloned()
                .collect();
            let mut input = if new_user_rows.is_empty() {
                let (_, tail) = split_prior_and_current(&rows);
                messages_to_user_input(tail)
            } else {
                existing.sent_users.mark_rows(&new_user_rows);
                messages_to_user_input(&new_user_rows)
            };
            if existing.dynamic_hash != dynamic_hash {
                if let Some(update) =
                    build_dynamic_context_update(&existing.dynamic_sections, system_dynamic)
                {
                    prepend_context_update(&mut input, &update);
                }
                existing.dynamic_hash = dynamic_hash;
                existing.dynamic_sections = dynamic_section_hashes(system_dynamic);
            }
            let ext_session = Arc::clone(&existing.session);
            let mcp = Arc::clone(&existing.mcp);
            return EnsureOutcome::Ready(ReadyExternal {
                ext_session,
                mcp,
                input,
                model_route: effective_route,
            });
        }

        // Different transport, changed stable prompt/tools, or `set_model` unsupported:
        // close and reseed fresh.
        if let Some(old) = guard.take() {
            old.close().await;
        }
        if same_transport {
            // Clear persisted id so we do not resume a stale external session with
            // the old model, stable prompt, or tool allowlist.
            clear_persisted_external_session(session, agent).await;
        }
    }

    // Open lazily: snapshot history to compute `fork_from`, `resume`, or `seed`.
    let (summary, rows) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        (hist.summary.clone(), hist.rows())
    };
    let (prior_rows, current_rows) = split_prior_and_current(&rows);
    let persisted = agent
        .persisted_external_session()
        .filter(|ext| ext.transport == transport.id());
    let fork_from = persisted
        .as_ref()
        .and_then(|ext| ext.fork_source_id().map(ToString::to_string));
    let resume = if fork_from.is_some() {
        None
    } else {
        persisted
            .as_ref()
            .and_then(|ext| ext.resume_id().map(ToString::to_string))
    };
    let build_seed = || {
        let window = crate::compaction::context_window(session, &effective_route);
        build_history_seed(summary.as_deref(), prior_rows, seed_token_cap(window))
    };
    let seed = if fork_from.is_some() || resume.is_some() {
        None
    } else {
        build_seed()
    };
    let input = if current_rows.is_empty() {
        UserInput {
            text: "Continue.".to_string(),
            images: Vec::new(),
        }
    } else {
        messages_to_user_input(current_rows)
    };

    let mcp_transport = session.config.transports.antigravity.mcp_transport;
    let http_hub = resolve_http_mcp_hub(session, transport.id(), mcp_transport).await;
    let mcp = match TransportMcpEndpoint::start_with_http(
        transport.id(),
        tools_def.to_vec(),
        http_hub,
        mcp_transport,
    ) {
        Ok(mcp) => mcp,
        Err(err) => return EnsureOutcome::Failed(format!("failed to start MCP endpoint: {err}")),
    };

    let mut dynamic_prompt = system_dynamic.to_string();
    append_wire_tool_note(&mut dynamic_prompt, provider, native_web_search_tool);

    let cwd = session.meta().cwd;
    let tool_names: Vec<String> = tools_def.iter().map(|t| t.name.clone()).collect();
    let spec = build_session_spec(
        cwd.clone(),
        &effective_model,
        effective_effort,
        system_static,
        &dynamic_prompt,
        &mcp,
        tool_names.clone(),
        native_web_search,
        resume.clone(),
        fork_from.clone(),
        seed,
    );

    let ext_session = match open_with_cancel(transport, spec, cancel).await {
        OpenAttempt::Opened(s) => s,
        OpenAttempt::Interrupted => {
            mcp.shutdown().await;
            return EnsureOutcome::Interrupted;
        }
        OpenAttempt::Failed(err) => {
            let should_fallback_fork = fork_from.is_some()
                && matches!(
                    err,
                    TransportError::Unsupported(_)
                        | TransportError::SessionNotFound(_)
                        | TransportError::Remote(_)
                );
            let should_reseed_resume =
                resume.is_some() && matches!(err, TransportError::SessionNotFound(_));
            if !should_fallback_fork && !should_reseed_resume {
                mcp.shutdown().await;
                return EnsureOutcome::Failed(err.to_string());
            }
            if let Some(parent_id) = fork_from.as_deref() {
                log::warn!(
                    "native fork from {parent_id} failed on {}: {err}; clearing pending_fork and reseeding once",
                    transport.id()
                );
            } else if let Some(ext_id) = resume.as_deref() {
                log::warn!(
                    "external session {ext_id} not found on {}: clearing and reseeding once",
                    transport.id()
                );
            }
            clear_persisted_external_session(session, agent).await;
            let fresh_spec = build_session_spec(
                cwd,
                &effective_model,
                effective_effort,
                system_static,
                &dynamic_prompt,
                &mcp,
                tool_names,
                native_web_search,
                None,
                None,
                build_seed(),
            );
            match open_with_cancel(transport, fresh_spec, cancel).await {
                OpenAttempt::Opened(s) => s,
                OpenAttempt::Interrupted => {
                    mcp.shutdown().await;
                    return EnsureOutcome::Interrupted;
                }
                OpenAttempt::Failed(retry_err) => {
                    mcp.shutdown().await;
                    return EnsureOutcome::Failed(retry_err.to_string());
                }
            }
        }
    };

    if cancel.is_cancelled() {
        ext_session.close().await;
        mcp.shutdown().await;
        return EnsureOutcome::Interrupted;
    }

    if let Some(ext_id) = ext_session.external_id() {
        persist_external_id_if_changed(session, agent, transport.id(), ext_id).await;
    } else if fork_from.is_some() {
        clear_persisted_external_session(session, agent).await;
    }

    *guard = Some(ExternalState::new(
        transport.id().to_string(),
        Arc::clone(&ext_session),
        Arc::clone(&mcp),
        effective_model,
        effective_effort,
        stable_hash,
        dynamic_hash,
        dynamic_section_hashes(system_dynamic),
        SentUserSeqs::from_rows(&rows),
    ));

    EnsureOutcome::Ready(ReadyExternal {
        ext_session,
        mcp,
        input,
        model_route: effective_route,
    })
}

/// Clear the persisted external session reference in memory and SQLite.
pub(super) async fn clear_persisted_external_session(session: &Session, agent: &Agent) {
    agent.set_persisted_external_session(None);
    if let Err(err) = session
        .store
        .set_agent_external_session(&session.id, &agent.id(), None)
        .await
    {
        log::warn!(
            "failed to clear persisted external session: session={} agent={}: {err}",
            session.id,
            agent.id()
        );
    }
}

pub(super) fn last_assistant_text(agent: &Agent) -> Option<String> {
    let answer = agent
        .history
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .messages
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant)
        .cloned()?;
    answer.content.iter().find_map(|block| match block {
        pled_harness_types::ContentBlock::Text { text } if !text.is_empty() => Some(text.clone()),
        _ => None,
    })
}

pub(super) fn maybe_spawn_external_title(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    provider: &Arc<dyn pled_harness_provider::Provider>,
    model: &str,
) {
    if !agent.id().is_main()
        || session
            .meta
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .name
            .is_some()
    {
        return;
    }
    if let Some(text) = last_assistant_text(agent) {
        crate::naming::maybe_spawn_title(session, agent, provider, model, &text);
    }
}

async fn resolve_http_mcp_hub(
    session: &Session,
    transport_id: &str,
    mcp_transport: AntigravityMcpTransport,
) -> Option<Arc<HttpMcpHub>> {
    if transport_id != pled_harness_transport::ANTIGRAVITY_ID
        || mcp_transport == AntigravityMcpTransport::Stdio
    {
        return None;
    }
    let core = session.idle_watch.core()?;
    core.http_mcp_hub().await.ok()
}

#[allow(clippy::too_many_arguments)]
fn build_session_spec(
    cwd: PathBuf,
    model: &str,
    effort: Effort,
    system_static: &str,
    dynamic_prompt: &str,
    mcp: &TransportMcpEndpoint,
    tools: Vec<String>,
    native_web_search: bool,
    resume: Option<String>,
    fork_from: Option<String>,
    seed: Option<String>,
) -> SessionSpec {
    let exe = std::env::current_exe()
        .map(|p| pled_harness_exec::resolve_pled_exe(&p))
        .unwrap_or_else(|_| PathBuf::from(if cfg!(windows) { "pled.exe" } else { "pled" }));
    SessionSpec {
        cwd,
        model: model.to_string(),
        effort: Some(effort),
        system: SystemPrompt {
            stable: system_static.to_string(),
            dynamic: dynamic_prompt.to_string(),
        },
        mcp: McpServerSpec {
            command: exe,
            args: vec![
                "mcp-bridge".to_string(),
                "--socket".to_string(),
                mcp.socket_path().to_string_lossy().into_owned(),
            ],
            tools,
            http: mcp.http_endpoint().cloned(),
        },
        native_web_search,
        resume,
        fork_from,
        seed,
    }
}

enum OpenAttempt {
    Opened(Arc<dyn TransportSession>),
    Interrupted,
    Failed(TransportError),
}

/// Spawn `transport.open` so that if cancellation wins the race after the
/// transport already created a session, we still close it instead of leaking.
async fn open_with_cancel(
    transport: &Arc<dyn LoopTransport>,
    spec: SessionSpec,
    cancel: &CancellationToken,
) -> OpenAttempt {
    let transport_for_open = Arc::clone(transport);
    let mut open_task = tokio::spawn(async move { transport_for_open.open(spec).await });
    let open_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            tokio::spawn(async move {
                if let Ok(Ok(session)) = open_task.await {
                    session.close().await;
                }
            });
            return OpenAttempt::Interrupted;
        }
        res = &mut open_task => res,
    };
    match open_res {
        Ok(Ok(boxed)) => OpenAttempt::Opened(Arc::from(boxed)),
        Ok(Err(err)) => OpenAttempt::Failed(err),
        Err(join_err) => OpenAttempt::Failed(TransportError::Protocol(format!(
            "transport open task failed: {join_err}"
        ))),
    }
}

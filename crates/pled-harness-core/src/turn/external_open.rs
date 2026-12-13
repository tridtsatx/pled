//! Lazy open, reuse, model-switch, prompt-change, and history-seed wiring for
//! external turns.

use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_transport::{
    LoopTransport, McpServerSpec, SessionSpec, SystemPrompt, TransportError, TransportSession,
    UserInput,
};
use pled_harness_types::{Effort, ModelRoute, Role, ToolDefinition};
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

    let stable_hash = stable_prompt_and_tools_hash(system_static, tools_def);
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
            agent.set_persisted_external_session(None);
            let _ = session
                .store
                .set_agent_external_session(&session.id, &agent.id(), None)
                .await;
        }
    }

    // Open lazily: snapshot history to compute either `resume` or `seed`.
    let (summary, rows) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        (hist.summary.clone(), hist.rows())
    };
    let (prior_rows, current_rows) = split_prior_and_current(&rows);
    let persisted = agent.persisted_external_session();
    let resume = persisted
        .filter(|ext| ext.transport == transport.id())
        .map(|ext| ext.external_id);
    let seed = if resume.is_some() {
        None
    } else {
        let window = crate::compaction::context_window(session, &effective_route);
        build_history_seed(summary.as_deref(), prior_rows, seed_token_cap(window))
    };
    let input = if current_rows.is_empty() {
        UserInput {
            text: "Continue.".to_string(),
            images: Vec::new(),
        }
    } else {
        messages_to_user_input(current_rows)
    };

    let mcp = match TransportMcpEndpoint::start(transport.id(), Arc::downgrade(agent)) {
        Ok(mcp) => mcp,
        Err(err) => return EnsureOutcome::Failed(format!("failed to start MCP endpoint: {err}")),
    };

    let mut dynamic_prompt = system_dynamic.to_string();
    append_wire_tool_note(&mut dynamic_prompt, provider);

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("pled"));
    let spec = SessionSpec {
        cwd: session.meta().cwd,
        model: effective_model.clone(),
        effort: Some(effective_effort),
        system: SystemPrompt {
            stable: system_static.to_string(),
            dynamic: dynamic_prompt,
        },
        mcp: McpServerSpec {
            command: exe,
            args: vec![
                "mcp-bridge".to_string(),
                "--socket".to_string(),
                mcp.socket_path().to_string_lossy().into_owned(),
            ],
            tools: tools_def.iter().map(|t| t.name.clone()).collect(),
        },
        resume,
        seed,
    };

    // Spawn `transport.open` so that if cancellation wins the race after the
    // transport already created a session, we still close it instead of leaking.
    let transport_for_open = Arc::clone(transport);
    let mut open_task = tokio::spawn(async move { transport_for_open.open(spec).await });
    let open_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            mcp.shutdown().await;
            tokio::spawn(async move {
                if let Ok(Ok(session)) = open_task.await {
                    session.close().await;
                }
            });
            return EnsureOutcome::Interrupted;
        }
        res = &mut open_task => res,
    };

    let ext_session: Arc<dyn TransportSession> = match open_res {
        Ok(Ok(boxed)) => Arc::from(boxed),
        Ok(Err(err)) => {
            mcp.shutdown().await;
            return EnsureOutcome::Failed(err.to_string());
        }
        Err(join_err) => {
            mcp.shutdown().await;
            return EnsureOutcome::Failed(format!("transport open task failed: {join_err}"));
        }
    };

    if cancel.is_cancelled() {
        ext_session.close().await;
        mcp.shutdown().await;
        return EnsureOutcome::Interrupted;
    }

    if let Some(ext_id) = ext_session.external_id() {
        persist_external_id_if_changed(session, agent, transport.id(), ext_id).await;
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

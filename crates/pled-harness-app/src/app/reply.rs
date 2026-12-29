//! Daemon requests and their replies: which requests need a session, the
//! scope a reply must still match to be applied, sending a request, and
//! folding a reply into state.

use std::sync::Arc;

use pled_harness_client::{Client, ClientEventContext};
use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{FusionRefusal, PluginCommandOutcome, Reply, Request};
use tokio::sync::mpsc;

use super::OrchestrationHooks;
use super::attach::apply_scoped_snapshot;
use super::bg_response::BgResponse;
use super::dispatch::{defer_unbound_request, queue_pending_request};
use super::prompt::{prompt_gate_open, prompt_steer_gate_open, queue_user_message_request};
use crate::action::Action;
use crate::state::session_list::bulk_summary;
use crate::state::transcript::TranscriptRender;
use crate::state::{ClientState, RequestBarrier, SessionContext};

pub enum ReplyScope {
    Global {
        context: crate::state::UiContext,
    },
    Ui {
        context: crate::state::UiContext,
    },
    Session {
        context: SessionContext,
        client_context: ClientEventContext,
    },
}

/// `Action::Send`: one request to the daemon. A user message the gate
/// holds back is queued, a session-bound request waits for an attach, and
/// the reply comes back as a `BgResponse` scoped to the state it was sent
/// from.
pub fn send_request<T: TranscriptRender, D, F: Send + 'static>(
    mut req: Request,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    global_refresh: bool,
    hooks: &mut impl OrchestrationHooks,
) {
    let is_user_message = matches!(&req, Request::UserMessage { .. });
    let is_resync = matches!(&req, Request::GetSnapshot);
    let session_bound = request_needs_session(&req);
    if is_user_message && (state.initial_prompt.is_some() || !prompt_gate_open(state)) {
        queue_user_message_request(state, req, hooks);
        return;
    }
    if session_bound && (state.meta.is_none() || (state.awaiting_snapshot && !is_resync)) {
        queue_pending_request(state, req);
        return;
    }
    let client_context = client.event_context();
    if session_bound && client_context.session.is_none() {
        defer_unbound_request(state, req, hooks);
        return;
    }
    let kind = crate::cache::ListKind::for_request(&req);
    if let Some(kind) = kind {
        state.lists.mark_sent(kind);
    }
    match &req {
        Request::InstallPlugin { .. } | Request::UninstallPlugin { .. } => {
            state.invalidate_cache(crate::cache::ListKind::Plugins);
            state.invalidate_cache(crate::cache::ListKind::Commands);
        }
        Request::SetMcpServerEnabled { .. } | Request::RestartMcpServer { .. } => {
            state.invalidate_cache(crate::cache::ListKind::McpServers);
            state.invalidate_cache(crate::cache::ListKind::Commands);
        }
        _ => {}
    }
    let session_context = state.session_context();
    let scope = (!is_user_message).then(|| {
        reply_scope(
            &req,
            session_context.clone(),
            client_context.clone(),
            state.ui_context(),
        )
    });
    let barrier = RequestBarrier::for_request(&req);
    if let Some(barrier) = barrier {
        state.raise_barrier(barrier);
    }
    let ticket = match &req {
        Request::UserMessage { .. } => Some(
            state
                .session
                .begin_user_message(session_context, req.clone()),
        ),
        _ => None,
    };
    if let Some(ticket) = ticket.as_ref() {
        req = ticket.request.clone();
    }
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let res = if session_bound {
            cl.request_session_for(client_context.clone(), req).await
        } else {
            cl.request(req).await
        };
        if let Some(ticket) = ticket {
            let _ = tx.send(BgResponse::UserMessageDone {
                ticket,
                client_context,
                result: res,
            });
        } else if is_resync {
            if let Some(ReplyScope::Session {
                context,
                client_context,
            }) = scope
            {
                let _ = tx.send(BgResponse::ResyncDone {
                    context,
                    client_context,
                    result: res,
                });
            }
        } else if let Some(scope) = scope {
            let _ = tx.send(match barrier {
                Some(barrier) => BgResponse::BarrierReply {
                    barrier,
                    scope,
                    res,
                },
                None => BgResponse::Reply {
                    scope,
                    kind,
                    global_refresh,
                    res,
                },
            });
        }
    });
}

/// `Action::SendNow`: send a user message straight to the daemon even while a turn
/// runs, so the daemon preempts at the next step (`DeferredAdmission`). If no turn
/// is active (or it is not a user message), falls back to [`send_request`].
pub fn send_request_now<T: TranscriptRender, D, F: Send + 'static>(
    req: Request,
    state: &mut ClientState<T, D>,
    client: &Arc<Client>,
    bg_tx: &mpsc::UnboundedSender<BgResponse<F>>,
    hooks: &mut impl OrchestrationHooks,
) {
    if !state.turn_active || !matches!(&req, Request::UserMessage { .. }) {
        send_request(req, state, client, bg_tx, false, hooks);
        return;
    }
    let client_context = client.event_context();
    if !prompt_steer_gate_open(state) || client_context.session.is_none() {
        if let Some(prompt) = crate::state::QueuedPrompt::from_request(req)
            && !state.input.queue_push_front(prompt)
        {
            state.push_toast(
                ToastLevel::Warn,
                t!("app-prompt-queue-full-title"),
                Some(t!(
                    "app-prompt-queue-full-detail",
                    max = crate::state::input::PROMPT_QUEUE_CAP
                )),
                std::time::Instant::now(),
            );
        }
        return;
    }
    let session_context = state.session_context();
    let ticket = state.session.begin_steer_user_message(session_context, req);
    let sent_req = ticket.request.clone();
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let res = cl
            .request_session_for(client_context.clone(), sent_req)
            .await;
        let _ = tx.send(BgResponse::UserMessageDone {
            ticket,
            client_context,
            result: res,
        });
    });
}

/// Whether the daemon needs an attached session to answer this request:
/// everything `Core::handle_global` serves (plus the connection-level
/// requests the daemon's serve loop answers itself) may fly before the first
/// attach lands; the rest waits in `state.pending_requests`.
fn request_needs_session(req: &Request) -> bool {
    match req {
        // Connection-level — `connection::serve_connection` answers these.
        Request::Hello(_)
        | Request::Attach(_)
        | Request::Detach
        | Request::Shutdown { .. }
        | Request::ShutdownIfIdle
        | Request::Ping
        // `Core::handle_global` — no session needed.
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
        | Request::SetApiKey { .. }
        | Request::Logout { .. }
        | Request::SetAuthAccount { .. }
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
        | Request::DebugStats => false,
        Request::ContextBreakdown
        | Request::UserMessage { .. }
        | Request::Subscribe { .. }
        | Request::Interrupt
        | Request::InterruptAll
        | Request::CloseSession
        | Request::PermissionReply { .. }
        | Request::ExplainPermission { .. }
        | Request::SetModel(_)
        | Request::SetFusion { .. }
        | Request::SetEffort { .. }
        | Request::SetAutoEffort { .. }
        | Request::SetMode { .. }
        | Request::SetZdr { .. }
        | Request::SetModelFlag { .. }
        | Request::StopAgent { .. }
        | Request::SteerAgent { .. }
        | Request::GetToolCall { .. }
        | Request::ReadToolOutput { .. }
        | Request::StatPaths { .. }
        | Request::ReadPath { .. }
        | Request::KillTask { .. }
        | Request::AckTask { .. }
        | Request::GetSnapshot
        | Request::GetHistory { .. }
        | Request::GetAgents { .. }
        | Request::GetTaskOutput { .. }
        | Request::Compact
        | Request::ClearContext
        | Request::PruneContext { .. }
        | Request::DetachTurn
        | Request::AnswerQuestion { .. }
        | Request::ListCronJobs
        | Request::ListSkills
        | Request::AddCronJob { .. }
        | Request::RemoveCronJob { .. }
        | Request::SetCronEnabled { .. }
        | Request::RunCronJobNow { .. }
        | Request::ListMonitors
        | Request::StopMonitor { .. }
        | Request::ClearSessionPermissionGrants
        | Request::SetProfile { .. } => true,
    }
}

fn unix_secs() -> i64 {
    i64::try_from(pled_harness_types::now_ms() / 1000).unwrap_or(i64::MAX)
}

fn request_needs_reply_ui_context(req: &Request) -> bool {
    matches!(
        req,
        Request::GetMcpPrompt { .. } | Request::RunPluginCommand { .. }
    )
}

fn reply_scope(
    req: &Request,
    session_context: SessionContext,
    client_context: ClientEventContext,
    ui_context: crate::state::UiContext,
) -> ReplyScope {
    if request_needs_session(req) {
        return ReplyScope::Session {
            context: session_context,
            client_context,
        };
    }
    if request_needs_reply_ui_context(req) {
        return ReplyScope::Ui {
            context: ui_context,
        };
    }
    ReplyScope::Global {
        context: ui_context,
    }
}

pub fn session_reply_is_current<T: TranscriptRender, D>(
    state: &ClientState<T, D>,
    context: &SessionContext,
    client_context: &ClientEventContext,
) -> bool {
    state.context_is_current(context) && state.event_context_is_current(client_context)
}

pub fn deferred_reply_is_current<T: TranscriptRender, D>(
    state: &ClientState<T, D>,
    context: &SessionContext,
    client_context: &ClientEventContext,
) -> bool {
    state.context_is_current(context)
        && (client_context.session.is_none() || state.event_context_is_current(client_context))
}

pub fn reply_scope_is_current<T: TranscriptRender, D>(
    state: &ClientState<T, D>,
    scope: &ReplyScope,
) -> bool {
    match scope {
        ReplyScope::Global { context } | ReplyScope::Ui { context } => {
            state.ui_context_is_current(context)
        }
        ReplyScope::Session {
            context,
            client_context,
        } => session_reply_is_current(state, context, client_context),
    }
}

/// Fold one daemon reply into state. List replies replace their section
/// wholesale (§8.2) and — once state moved — rewrite their cache file.
pub fn handle_reply<T: TranscriptRender, D>(
    res: Result<Reply, pled_harness_client::ClientError>,
    state: &mut ClientState<T, D>,
    context: Option<&SessionContext>,
    hooks: &mut impl OrchestrationHooks,
) -> Vec<Action> {
    use crate::cache::ListKind;
    match res {
        Ok(Reply::Error { message }) => {
            if state
                .pending_branch_prefill
                .as_ref()
                .is_some_and(|p| p.session.is_none())
            {
                state.clear_pending_branch_prefill();
            }
            state.push_notice_with_level(ToastLevel::Error, message);
            vec![]
        }
        Ok(Reply::FusionRejected { reason })
        | Err(pled_harness_client::ClientError::FusionRejected(reason)) => {
            let message = match reason {
                FusionRefusal::Zdr => t!("app-fusion-error-zdr"),
                FusionRefusal::UnsupportedProvider { provider } => {
                    t!("app-fusion-error-provider", provider = provider)
                }
                FusionRefusal::NoLead { provider } => {
                    t!("app-fusion-error-lead", provider = provider)
                }
                FusionRefusal::MixedProviders { route, provider } => t!(
                    "app-fusion-error-mixed",
                    route = route.to_string(),
                    provider = provider
                ),
                FusionRefusal::Recursive => t!("app-fusion-error-recursive"),
                FusionRefusal::Restricted { route } => {
                    t!("app-fusion-error-restricted", route = route.to_string())
                }
            };
            state.push_notice_with_level(ToastLevel::Error, message);
            vec![]
        }
        Ok(Reply::ContextBreakdown { breakdown }) => {
            // The context view reads this copy; the view asks again after each step.
            state.context_breakdown = Some(*breakdown);
            vec![]
        }
        Ok(Reply::ContextPruned { items, tokens }) => {
            let text = if items == 0 {
                t!("app-context-prune-nothing")
            } else {
                t!("app-context-prune-done", items = items, tokens = tokens)
            };
            state.push_notice_with_level(ToastLevel::Success, text);
            vec![Action::Send(Request::ContextBreakdown)]
        }
        Ok(Reply::SessionArchived { meta }) => {
            state.sessions.retain(|row| row.id != meta.id);
            state.push_notice_with_level(ToastLevel::Success, t!("app-session-archived"));
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionPinned { meta }) | Ok(Reply::SessionRenamed { meta }) => {
            if let Some(row) = state.sessions.iter_mut().find(|row| row.id == meta.id) {
                *row = meta;
            }
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionCloned { meta }) => {
            let target = meta.id.clone();
            let notice = if meta.branched_from_seq.is_some() {
                t!("app-session-branched", title = meta.title())
            } else {
                t!("app-session-cloned", title = meta.title())
            };
            state.bind_branch_prefill_session(&target);
            state.sessions.retain(|row| row.id != meta.id);
            state.sessions.insert(0, meta);
            state.push_notice_with_level(ToastLevel::Success, notice);
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![Action::SwitchSession {
                attach: pled_harness_types::Attach::Resume { session: target },
            }]
        }
        Ok(Reply::SessionsBulk { op, done, failed }) => {
            state.sessions.retain(|row| !done.contains(&row.id));
            let (level, text) = bulk_summary(op, done.len(), &failed);
            state.push_notice_with_level(level, text);
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::Models { models }) => {
            // A cold daemon may answer with nothing before its catalogs land (the
            // push follows): that must not blank a list we already show, nor the
            // disk copy the next start reads.
            if !(models.is_empty() && !state.models.is_empty()) {
                state.models = models;
                crate::cache::write_after_reply(state, ListKind::Models);
            }
            vec![]
        }
        Ok(Reply::AuthStatus { providers }) => {
            state.auth_providers = providers;
            crate::cache::write_after_reply(state, ListKind::Auth);
            vec![]
        }
        Ok(Reply::NetworkStatus(status)) => {
            state.network_status = Some(status);
            vec![]
        }
        Ok(Reply::RemoteStatus(status)) => {
            state.apply_remote_status(status);
            vec![]
        }
        Ok(Reply::UpdateStatus(status)) => {
            state.update_status = Some(status);
            vec![]
        }
        Ok(Reply::DiskUsage(usage)) => {
            state.disk_usage = Some(usage);
            vec![]
        }
        Ok(Reply::TelemetryStatus(status)) => {
            if std::mem::take(&mut state.telemetry_announce) {
                let now = pled_harness_types::now_ms() / 1000;
                state.push_notice(crate::commands::telemetry::status_text(&status, now));
            }
            state.telemetry_status = Some(status);
            vec![]
        }
        Ok(Reply::ResetCredits(list)) => {
            if std::mem::take(&mut state.reset.announce) {
                let (level, text) = crate::commands::reset_usage::credits_text(&list, unix_secs());
                state.push_notice_with_level(level, text);
            }
            state.reset.note(*list, std::time::Instant::now());
            vec![]
        }
        Ok(Reply::ResetRedeemed(done)) => {
            let (level, text) = crate::commands::reset_usage::redeemed_text(&done, unix_secs());
            state.push_notice_with_level(level, text);
            if let Some(list) = done.credits {
                state.reset.note(list, std::time::Instant::now());
            }
            vec![]
        }
        Ok(Reply::RemotePairing(offer)) => {
            state.apply_remote_pairing(offer);
            vec![]
        }
        Ok(Reply::Sessions {
            sessions,
            cwd: None,
            before: None,
            ..
        }) => {
            state.sessions = sessions;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            vec![]
        }
        Ok(Reply::SessionDeleted { session }) => {
            state.sessions.retain(|row| row.id != session);
            state.push_notice_with_level(ToastLevel::Success, format!("deleted session {session}"));
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::McpServers { servers }) => {
            state.mcp_servers = servers;
            // A server removal must drop its prompt commands — rebuild, not
            // merge (§8.2 wholesale replacement).
            crate::commands::rebuild_dynamic_commands(&state.plugins, &state.mcp_servers);
            crate::cache::write_after_reply(state, ListKind::McpServers);
            vec![]
        }
        Ok(Reply::McpPrompt { text }) => {
            hooks.on_prompt_inserted(text);
            vec![]
        }
        // The reply's `stale` flag belonged to the legacy overlay; the menu
        // reads the `offline copy` badge from `state.lists` instead (§8.2).
        Ok(Reply::MarketplacePlugins {
            plugins: listing, ..
        }) => {
            state.marketplace = listing;
            crate::cache::write_after_reply(state, ListKind::Marketplace);
            vec![]
        }
        Ok(Reply::Skills { skills, warnings }) => {
            crate::commands::register_skills(&skills);
            if let Some(first) = warnings.first() {
                let more = match warnings.len() {
                    1 => String::new(),
                    n => format!(" (+{} more)", n - 1),
                };
                state.push_notice_with_level(
                    ToastLevel::Warn,
                    format!("Some skills did not load: {first}{more}"),
                );
            }
            vec![]
        }
        Ok(Reply::Plugins { plugins }) => {
            crate::commands::rebuild_dynamic_commands(&plugins, &state.mcp_servers);
            state.plugins = plugins;
            crate::cache::write_after_reply(state, ListKind::Plugins);
            vec![]
        }
        Ok(Reply::PluginCommand(outcome)) => match outcome {
            PluginCommandOutcome::InsertText { text } => {
                hooks.on_prompt_inserted(text);
                vec![]
            }
            PluginCommandOutcome::SendPrompt { text } => {
                vec![Action::Send(Request::UserMessage {
                    text,
                    images: Vec::new(),
                    message_id: None,
                    attachments: Vec::new(),
                    files: Vec::new(),
                })]
            }
            PluginCommandOutcome::Nothing => vec![],
        },
        Ok(Reply::Attached(snapshot)) | Ok(Reply::Snapshot(snapshot)) => context
            .map(|context| apply_scoped_snapshot(state, snapshot, context, hooks))
            .unwrap_or_default(),
        Ok(_) => vec![],
        Err(err) => {
            if state
                .pending_branch_prefill
                .as_ref()
                .is_some_and(|p| p.session.is_none())
            {
                state.clear_pending_branch_prefill();
            }
            state.push_notice_with_level(ToastLevel::Error, err.to_string());
            vec![]
        }
    }
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod reply_tests;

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
use super::prompt::{prompt_gate_open, queue_user_message_request, resolve_request};
use crate::action::Action;
use crate::state::session_list::bulk_summary;
use crate::state::transcript::TranscriptRender;
use crate::state::{ClientState, RequestBarrier, SessionContext};

#[cfg(test)]
#[path = "reply_tests.rs"]
mod reply_tests;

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
    req: Request,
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
        queue_user_message_request(state, req);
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
    let mut req = resolve_request(req, hooks);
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
        // A git request that waited in the pending queue arrives here
        // instead of through `Action::GitLog`, so it takes the same
        // loading flags — a page must not be applied as a first page.
        Request::GitLog { after } => state.git.begin_log(after.as_deref()),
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
    let search = match &req {
        Request::SearchSessions { query, cwd, .. } => Some((query.clone(), cwd.clone())),
        _ => None,
    };
    let cl = Arc::clone(client);
    let tx = bg_tx.clone();
    tokio::spawn(async move {
        let res = if session_bound {
            cl.request_session_for(client_context.clone(), req).await
        } else {
            cl.request(req).await
        };
        let res = match search {
            Some((query, cwd)) => search_answer(res, query, cwd),
            None => res,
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

/// A message search's answer as a `SessionSearch` whatever happened to it:
/// the daemon refusing the request or the transport failing comes back as
/// `failed`, which frees the client's one search slot like any answer does
/// (`state::session_list`). Everything else passes through.
pub fn search_answer(
    res: Result<Reply, pled_harness_client::ClientError>,
    query: String,
    cwd: Option<std::path::PathBuf>,
) -> Result<Reply, pled_harness_client::ClientError> {
    let failed = match res {
        Ok(Reply::Error { message }) => message,
        Err(error) => error.to_string(),
        other => return other,
    };
    Ok(Reply::SessionSearch {
        query,
        cwd,
        hits: Vec::new(),
        failed: Some(failed),
    })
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
        | Request::DiskUsage
        | Request::DiskClearCache
        | Request::DiskDeleteOldLogs
        | Request::Memory { .. }
        | Request::DebugStats => false,
        // Session-scoped: the report is this session's, so it waits for an
        // attach rather than flying early and reading an empty ledger.
        Request::Analyze | Request::ContextBreakdown => true,
        Request::UserMessage { .. }
        | Request::Subscribe { .. }
        | Request::Interrupt
        | Request::InterruptAll
        | Request::CloseSession
        | Request::PermissionReply { .. }
        | Request::ExplainPermission { .. }
        | Request::SetModel(_)
        | Request::SetFusion { .. }
        | Request::SetEffort { .. }
        | Request::SetMode { .. }
        | Request::SetZdr { .. }
        | Request::SetNoticeLock { .. }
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
        | Request::GitLog { .. }
        | Request::GitShow { .. }
        | Request::GitDiff { .. }
        | Request::SandboxStatus
        | Request::SandboxApprove { .. }
        | Request::SandboxRevoke => true,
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
        Ok(Reply::Analyze { report }) => {
            // Drawn from this copy, so scrolling never re-asks and a client that
            // reconnects mid-read keeps what it was reading.
            // `/analyze` already opened the page; a reply that lands after the
            // user closed it, or moved to something else, must not take the
            // screen back.
            state.analyze_report = Some(*report);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::ContextBreakdown { breakdown }) => {
            // The context view reads this copy; the view asks again after each step.
            state.context_breakdown = Some(*breakdown);
            state.dirty = true;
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
            state.session_list.remove(&mut state.sessions, &meta.id);
            state.push_notice_with_level(ToastLevel::Success, t!("app-session-archived"));
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionPinned { meta }) => {
            state.session_list.replace(&mut state.sessions, &meta);
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionsBulk { op, done, failed }) => {
            for id in &done {
                state.session_list.remove(&mut state.sessions, id);
            }
            let (level, text) = bulk_summary(op, done.len(), &failed);
            state.push_notice_with_level(level, text);
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::Models { models }) => {
            state.models = models;
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Models);
            vec![]
        }
        Ok(Reply::AuthStatus { providers }) => {
            state.auth_providers = providers;
            state.dirty = true;
            vec![]
        }
        Ok(Reply::NetworkStatus(status)) => {
            state.network_status = Some(status);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::RemoteStatus(status)) => {
            state.apply_remote_status(status);
            state
                .drive_remote_pairing()
                .into_iter()
                .map(Action::Send)
                .collect()
        }
        Ok(Reply::UpdateStatus(status)) => {
            state.apply_update_status(status);
            vec![]
        }
        Ok(Reply::DiskUsage(usage)) => {
            state.disk_usage = Some(usage);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::TelemetryStatus(status)) => {
            if std::mem::take(&mut state.telemetry_announce) {
                let now = pled_harness_types::now_ms() / 1000;
                state.push_notice(crate::commands::telemetry::status_text(&status, now));
            }
            state.telemetry_status = Some(status);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::ResetCredits(list)) => {
            if std::mem::take(&mut state.reset.announce) {
                let (level, text) = crate::commands::reset_usage::credits_text(&list, unix_secs());
                state.push_notice_with_level(level, text);
            }
            state.reset.note(*list, std::time::Instant::now());
            state.dirty = true;
            vec![]
        }
        Ok(Reply::ResetRedeemed(done)) => {
            let (level, text) = crate::commands::reset_usage::redeemed_text(&done, unix_secs());
            state.push_notice_with_level(level, text);
            if let Some(list) = done.credits {
                state.reset.note(list, std::time::Instant::now());
            }
            state.dirty = true;
            vec![]
        }
        Ok(Reply::RemotePairing(offer)) => {
            state.apply_remote_pairing(offer);
            vec![]
        }
        Ok(Reply::MemoryStatus(status)) => {
            if state.apply_memory_status(status) {
                state.dirty = true;
            }
            vec![]
        }
        Ok(Reply::SandboxStatus(status)) => {
            state.sandbox_status = Some(status);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::Sessions {
            sessions,
            cwd,
            before,
            next,
        }) => {
            // A first page of every project is the shared list (attach
            // refresh, cache, the Shift Shift source); any page may also be
            // the Sessions level's own, which `apply_page` decides.
            let shared = cwd.is_none() && before.is_none();
            if shared {
                state.sessions = sessions.clone();
            }
            state.session_list.apply_page(sessions, cwd, before, next);
            state.dirty = true;
            if shared {
                crate::cache::write_after_reply(state, ListKind::Sessions);
            }
            vec![]
        }
        Ok(Reply::SessionDeleted { session }) => {
            state.session_list.remove(&mut state.sessions, &session);
            state.push_notice_with_level(ToastLevel::Success, format!("deleted session {session}"));
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionRenamed { meta }) => {
            state.session_list.replace(&mut state.sessions, &meta);
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Sessions);
            hooks.on_sessions_changed();
            vec![]
        }
        Ok(Reply::SessionSearch {
            query,
            cwd,
            hits,
            failed,
        }) => {
            if state.session_list.search.apply(query, cwd, hits, failed) {
                state.dirty = true;
                hooks.on_sessions_changed();
            }
            vec![]
        }
        Ok(Reply::McpServers { servers }) => {
            state.mcp_servers = servers;
            // A server removal must drop its prompt commands — rebuild, not
            // merge (§8.2 wholesale replacement).
            crate::commands::rebuild_dynamic_commands(&state.plugins, &state.mcp_servers);
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::McpServers);
            vec![]
        }
        Ok(Reply::McpPrompt { text }) => {
            state.input.insert_str(&text);
            state.dirty = true;
            vec![]
        }
        // The reply's `stale` flag belonged to the legacy overlay; the menu
        // reads the `offline copy` badge from `state.lists` instead (§8.2).
        Ok(Reply::MarketplacePlugins {
            plugins: listing, ..
        }) => {
            state.marketplace = listing;
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Marketplace);
            vec![]
        }
        Ok(Reply::GitLog {
            commits,
            has_more,
            status,
        }) => {
            let first_page = !state.git.loading_more;
            state.git.apply_log(commits, has_more, status);
            state.dirty = true;
            if first_page {
                crate::cache::write_after_reply(state, ListKind::GitLog);
            }
            vec![]
        }
        Ok(Reply::GitShow { hash, stat }) => {
            state.git.apply_show(hash, stat);
            state.dirty = true;
            vec![]
        }
        Ok(Reply::GitDiff {
            hash,
            patch,
            truncated,
        }) => {
            state.git.apply_diff(hash, patch, truncated);
            state.dirty = true;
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
            state.dirty = true;
            vec![]
        }
        Ok(Reply::Plugins { plugins }) => {
            crate::commands::rebuild_dynamic_commands(&plugins, &state.mcp_servers);
            state.plugins = plugins;
            state.dirty = true;
            crate::cache::write_after_reply(state, ListKind::Plugins);
            vec![]
        }
        Ok(Reply::PluginCommand(outcome)) => match outcome {
            PluginCommandOutcome::InsertText { text } => {
                state.input.insert_str(&text);
                state.dirty = true;
                vec![]
            }
            PluginCommandOutcome::SendPrompt { text } => {
                vec![Action::Send(Request::UserMessage {
                    text,
                    images: Vec::new(),
                    message_id: None,
                    attachments: Vec::new(),
                })]
            }
            PluginCommandOutcome::Nothing => vec![],
        },
        Ok(Reply::Attached(snapshot)) | Ok(Reply::Snapshot(snapshot)) => context
            .map(|context| apply_scoped_snapshot(state, snapshot, context, hooks))
            .unwrap_or_default(),
        Ok(_) => vec![],
        Err(err) => {
            state.push_notice_with_level(ToastLevel::Error, err.to_string());
            vec![]
        }
    }
}

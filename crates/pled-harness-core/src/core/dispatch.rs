//! Dispatch client requests under a session lease after handling daemon-wide requests.

mod mutation;

use pled_harness_types::{Event, Reply, Request, SessionId, TaskId};

use super::{Core, messages, schedule, skills};
use crate::CoreError;
use crate::path_read::Caller;
use crate::session::Session;

impl Core {
    fn task_for_session(
        &self,
        session: &Session,
        task: &TaskId,
    ) -> Option<pled_harness_types::TaskInfo> {
        self.deps
            .tasks
            .info(task)
            .filter(|info| info.session == session.id)
    }

    /// Handle every request except the connection-level ones (`Hello`, `Attach`,
    /// `Detach`, `Shutdown`, `Ping`), which the daemon answers itself. Unknown or
    /// inapplicable requests return `Reply::Error`.
    pub async fn handle(&self, id: &SessionId, req: Request) -> Reply {
        self.handle_from(id, req, Caller::Local).await
    }

    async fn dispatch_session(&self, id: &SessionId, req: Request, caller: Caller) -> Reply {
        let _request_lease = self.request_lease(id);
        let session = match self.session(id) {
            Some(s) => s,
            None => {
                return Reply::Error {
                    message: "session not found".to_string(),
                };
            }
        };

        match req {
            // Handled above, before a session is resolved: the caller does not
            // have to be attached to ask.
            Request::RuntimeStats => unreachable!("runtime stats are answered globally"),
            Request::Analyze => Reply::Analyze {
                // A point-in-time copy: the page outlives the borrow, and a
                // client reading an older report is reading history, not a
                // half-updated ledger.
                report: Box::new(match self.session(id) {
                    Some(session) => session.accounting.report(),
                    None => pled_harness_types::analyze::AnalyzeReport::default(),
                }),
            },
            Request::ContextBreakdown => {
                match crate::context_breakdown::breakdown(&session).await {
                    Ok(breakdown) => Reply::ContextBreakdown {
                        breakdown: Box::new(breakdown),
                    },
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::PruneContext { keep } => {
                match crate::context_breakdown::prune(&session, &keep).await {
                    Ok((items, tokens)) => Reply::ContextPruned { items, tokens },
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::CloseSession => {
                self.close_session(id).await;
                Reply::Ok
            }
            Request::UserMessage {
                text,
                images,
                message_id,
                attachments,
            } => {
                self.handle_user_message(session, text, images, message_id, attachments)
                    .await
            }
            Request::Interrupt => {
                session.interrupt();
                Reply::Ok
            }
            Request::InterruptAll => {
                // Main agent's turn plus every live subagent.
                session.interrupt_all().await;
                Reply::Ok
            }
            Request::PermissionReply {
                permission,
                decision,
                reason,
            } => {
                if session.resolve_permission(&permission, decision, reason) {
                    Reply::Ok
                } else {
                    Reply::Error {
                        message: "unknown permission request".to_string(),
                    }
                }
            }
            Request::ExplainPermission { permission } => {
                match session.permissions.get(&permission) {
                    Some(req) => {
                        // Accepted: the model call runs detached — this handler
                        // must not wait on an LLM round-trip. The result is
                        // broadcast as `Event::PermissionExplained`.
                        crate::explain::spawn(session.clone(), req);
                        Reply::Ok
                    }
                    None => Reply::Error {
                        message: "unknown permission request".to_string(),
                    },
                }
            }
            Request::SetModel(route) => match session.set_model(route).await {
                Ok(()) => Reply::Ok,
                Err(CoreError::Fusion(reason)) => Reply::FusionRejected { reason },
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::SetFusion { fusion } => match session.set_fusion(fusion).await {
                Ok(()) => Reply::Ok,
                Err(CoreError::Fusion(reason)) => Reply::FusionRejected { reason },
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::SetEffort { effort } => {
                session.set_effort(effort).await;
                Reply::Ok
            }
            Request::SetMode { mode } => {
                session.set_mode(mode);
                Reply::Ok
            }
            Request::SetZdr { enabled } => match session.set_zdr(enabled) {
                Ok(()) => Reply::Ok,
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::SetNoticeLock { enabled } => {
                session.set_notice_lock(enabled).await;
                Reply::Ok
            }
            Request::SetModelFlag { model, flags } => match session.set_model_flags(model, flags) {
                Ok(()) => Reply::Ok,
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::StopAgent { agent: agent_id } => match session.stop_agent(&agent_id).await {
                Ok(()) => Reply::Ok,
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::SteerAgent {
                agent: target,
                text,
                resume_stopped,
            } => messages::steer_agent(session, target, text, resume_stopped).await,
            Request::GetToolCall { agent, call_id } => {
                match crate::tool_inspection::get_tool_call_details(&session, &agent, &call_id)
                    .await
                {
                    Ok(details) => Reply::ToolCallDetails { details },
                    Err(message) => Reply::Error { message },
                }
            }
            Request::ReadToolOutput {
                agent,
                call_id,
                offset,
                max_bytes,
            } => {
                match crate::tool_output::read_tool_output(
                    &session, &agent, &call_id, offset, max_bytes,
                )
                .await
                {
                    Ok(page) => Reply::ToolOutputPage { page },
                    Err(message) => Reply::Error { message },
                }
            }
            Request::StatPaths { paths } => Reply::PathStats {
                stats: crate::path_read::stat_paths(
                    session.meta().cwd,
                    paths,
                    caller,
                    session.sandbox.policy(),
                )
                .await,
            },
            Request::ReadPath {
                path,
                offset,
                max_bytes,
                image,
            } => {
                match crate::path_read::read_path(
                    session.meta().cwd,
                    path,
                    offset,
                    max_bytes,
                    image,
                    caller,
                    session.sandbox.policy(),
                )
                .await
                {
                    Ok(page) => Reply::PathPage(Box::new(page)),
                    Err(message) => Reply::Error { message },
                }
            }
            Request::KillTask { task: task_id } => {
                let Some(info) = self.task_for_session(&session, &task_id) else {
                    return Reply::Error {
                        message: "task not found".to_string(),
                    };
                };
                match self.deps.tasks.kill(&task_id).await {
                    Ok(()) => {
                        if let Some(info) = session.tasks.info(&task_id) {
                            session.events.emit(Event::TaskUpdated(info));
                        } else {
                            session.events.emit(Event::TaskUpdated(info));
                        }
                        Reply::Ok
                    }
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::AckTask { task: task_id } => {
                let Some(info) = self.task_for_session(&session, &task_id) else {
                    return Reply::Error {
                        message: "task not found".to_string(),
                    };
                };
                self.deps.tasks.ack(&task_id);
                if let Some(info) = session.tasks.info(&task_id) {
                    session.events.emit(Event::TaskUpdated(info));
                } else {
                    session.events.emit(Event::TaskUpdated(info));
                }
                Reply::Ok
            }
            Request::GetSnapshot => Reply::Snapshot(session.snapshot()),
            Request::GetAgents { after } => {
                let (agents, next) = session.agent_page(Some(&after));
                Reply::Agents { agents, next }
            }
            Request::GetHistory {
                agent,
                before_seq,
                limit,
            } => {
                let limit = limit.clamp(1, 500);
                let agent_obj = match session.agent(&agent) {
                    Some(a) => a,
                    None => {
                        return Reply::Error {
                            message: "agent not found".to_string(),
                        };
                    }
                };
                let (tail_items, has_more, floor) = agent_obj.tail_page(before_seq, limit as usize);
                if let Some(floor) = floor.filter(|_| tail_items.len() < limit as usize) {
                    // The tail cannot fill the page, so the rest comes from the
                    // store, positioned by the caller's own cursor: store item
                    // seqs encode their page position, so every client paging
                    // with the same cursor reads the same window.
                    let room = (limit as usize).saturating_sub(tail_items.len());
                    self.record_history_page();
                    let (mut older_items, older_has_more) = agent_obj
                        .history_before(&session.store, &session.id, before_seq, room, floor)
                        .await;
                    older_items.extend(tail_items);
                    Reply::History {
                        agent,
                        items: older_items,
                        has_more: older_has_more,
                    }
                } else {
                    Reply::History {
                        agent,
                        items: tail_items,
                        has_more,
                    }
                }
            }
            Request::GetTaskOutput { task, tail_lines } => {
                if self.task_for_session(&session, &task).is_none() {
                    return Reply::Error {
                        message: "task not found".to_string(),
                    };
                }
                match self.deps.tasks.tail(&task, tail_lines as usize).await {
                    Ok(lines) => {
                        let count = lines.len() as u64;
                        Reply::TaskOutput {
                            task,
                            lines,
                            total_lines: count,
                        }
                    }
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::AnswerQuestion { question, answer } => {
                match session.questions.resolve(&question, answer.clone()) {
                    Some(q) => {
                        session.record_question_answer(&q, &answer);
                        session
                            .events
                            .emit(Event::QuestionResolved { question, answer });
                        session.emit_session_status();
                        Reply::Ok
                    }
                    None => Reply::Error {
                        message: "unknown question".to_string(),
                    },
                }
            }
            Request::ListSkills => skills::reply(&session.skills.current()),
            Request::ListCronJobs => Reply::CronJobs {
                jobs: session.scheduler.jobs(),
            },
            Request::AddCronJob {
                name,
                schedule,
                prompt,
            } => schedule::add_job(&session, name, schedule, prompt).await,
            Request::RemoveCronJob { id } => schedule::remove_job(&session, id).await,
            Request::SetCronEnabled { id, enabled } => {
                schedule::set_enabled(&session, id, enabled).await
            }
            Request::RunCronJobNow { id } => schedule::run_now(&session, id),
            Request::ListMonitors => Reply::Monitors {
                monitors: session.scheduler.monitors(),
            },
            Request::StopMonitor { id } => schedule::stop_monitor(&session, id),
            Request::GitLog { after } => {
                let cwd = session.meta().cwd;
                match pled_harness_vcs::log(&cwd, after.as_deref(), pled_harness_vcs::LOG_PAGE_SIZE)
                    .await
                {
                    Ok(page) => Reply::GitLog {
                        commits: page.commits,
                        has_more: page.has_more,
                        status: pled_harness_types::GitStatus::Ready,
                    },
                    Err(pled_harness_vcs::VcsError::NotARepo) => Reply::GitLog {
                        commits: Vec::new(),
                        has_more: false,
                        status: pled_harness_types::GitStatus::NotARepo,
                    },
                    Err(pled_harness_vcs::VcsError::GitMissing) => Reply::GitLog {
                        commits: Vec::new(),
                        has_more: false,
                        status: pled_harness_types::GitStatus::GitMissing,
                    },
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::GitShow { hash } => {
                let cwd = session.meta().cwd;
                match pled_harness_vcs::show_stat(&cwd, &hash).await {
                    Ok(stat) => Reply::GitShow { hash, stat },
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::GitDiff { hash } => {
                let cwd = session.meta().cwd;
                match pled_harness_vcs::commit_diff(&cwd, &hash).await {
                    Ok((patch, truncated)) => Reply::GitDiff {
                        hash,
                        patch,
                        truncated,
                    },
                    Err(e) => Reply::Error {
                        message: e.to_string(),
                    },
                }
            }
            Request::Compact => {
                if let Some(main) = session.main_agent() {
                    if main.is_running() {
                        return Reply::Error {
                            message: "cannot compact while a turn is running".to_string(),
                        };
                    }
                    let _compact_guard = session.submit_lock.lock().await;
                    if main.is_running() {
                        return Reply::Error {
                            message: "cannot compact while a turn is running".to_string(),
                        };
                    }
                    match crate::compaction::compact(&session, &main).await {
                        Ok(_) => Reply::Ok,
                        Err(e) => Reply::Error {
                            message: e.to_string(),
                        },
                    }
                } else {
                    Reply::Error {
                        message: "main agent not found".to_string(),
                    }
                }
            }
            Request::ClearContext => match crate::clear::clear_context(&session).await {
                Ok(()) => Reply::Ok,
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::SandboxStatus | Request::SandboxApprove { .. } | Request::SandboxRevoke => {
                // A refresh owns the private directory and proxy until it publishes.
                let lifecycle = self.session_lock(id);
                let _guard = lifecycle.lock().await;
                if session.closed.load(std::sync::atomic::Ordering::SeqCst) {
                    return Reply::Error {
                        message: "session is closed".into(),
                    };
                }
                crate::sandbox::handle_request(&session, &req)
                    .await
                    .unwrap_or_else(|| Reply::Error {
                        message: "unhandled request".to_string(),
                    })
            }
            Request::DetachTurn => match session.detach_main_turn().await {
                Ok(agent) => Reply::TurnDetached { agent },
                Err(e) => Reply::Error {
                    message: e.to_string(),
                },
            },
            Request::Hello(_)
            | Request::Attach(_)
            | Request::Detach
            | Request::Shutdown { .. }
            | Request::ShutdownIfIdle
            | Request::Subscribe { .. }
            | Request::DebugStats
            | Request::RemoteStatus
            | Request::RemoteStartPairing
            | Request::RemoteCancelPairing
            | Request::RemoteRenameDevice { .. }
            | Request::RemoteRevokeDevice { .. }
            | Request::Ping => Reply::Error {
                message: "connection-level request handled by daemon".to_string(),
            },
            Request::ListMcpServers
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
            | Request::ListSessions { .. }
            | Request::DeleteSession { .. }
            | Request::RenameSession { .. }
            | Request::ArchiveSession { .. }
            | Request::PinSession { .. }
            | Request::BulkSessions { .. }
            | Request::SearchSessions { .. }
            | Request::NetworkStatus
            | Request::NetworkRetest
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
            | Request::ListModels
            | Request::RefreshModels => {
                self.handle_global(&req)
                    .await
                    .unwrap_or_else(|| Reply::Error {
                        message: "unhandled request".to_string(),
                    })
            }
        }
    }
}

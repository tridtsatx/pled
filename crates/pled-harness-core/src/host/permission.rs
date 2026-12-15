//! The permission flow of a tool call: the deny rules, the gate, the allow
//! rules and project grants, the session grant cache, the prompt, and the
//! wait for the user's answer (or the turn's cancel).

use pled_harness_tools::host::{PermissionDraft, PermissionOutcome};
use pled_harness_types::PermissionDecision;

use crate::permissions::GateDecision;
use crate::permissions::rules::DenyVerdict;

use super::SessionHost;

/// The resource a permission prompt is about, as the `AllowSession` cache keys
/// it: the path for file edits, the detail (the command) for everything else.
pub(crate) fn permission_target(tool: &str, title: &str, detail: &str) -> String {
    if !matches!(tool, "write" | "edit" | "multi_edit") {
        return detail.trim().to_string();
    }
    let title = title.trim();
    let target = title
        .split_once(' ')
        .map(|(_, target)| target.trim())
        .unwrap_or(title)
        .strip_suffix(" (outside workspace)")
        .unwrap_or_else(|| {
            title
                .split_once(' ')
                .map(|(_, target)| target.trim())
                .unwrap_or(title)
        })
        .trim();
    if target.is_empty() {
        detail.trim().to_string()
    } else {
        target.to_string()
    }
}

impl SessionHost {
    pub(super) async fn request_permission_inner(
        &self,
        draft: PermissionDraft,
        force_ask: bool,
    ) -> PermissionOutcome {
        let (tool_name, kind) = {
            let session_tools = self.session.tools.read().unwrap_or_else(|p| p.into_inner());

            let name = if let Some(ref name) = draft.tool_name {
                name.clone()
            } else {
                let prefix = draft
                    .title
                    .split(|c: char| c == ':' || c.is_whitespace())
                    .next()
                    .unwrap_or("")
                    .to_lowercase();
                if session_tools.get(&prefix).is_some() {
                    prefix
                } else if draft.risk.is_some() {
                    "bash".to_string()
                } else {
                    prefix
                }
            };

            let kind = if let Some(k) = draft.tool_kind {
                k
            } else if draft.risk.is_some() {
                pled_harness_tools::ToolKind::Exec
            } else if let Some(t) = session_tools.get(&name) {
                t.kind()
            } else if name == "bash" {
                pled_harness_tools::ToolKind::Exec
            } else if name == "write" || name == "edit" || name == "multi_edit" {
                pled_harness_tools::ToolKind::Edit
            } else {
                // Unknown or unclassifiable tool MUST fail closed:
                // treat as the most restrictive kind so it requires an explicit permission prompt.
                pled_harness_tools::ToolKind::Exec
            };

            (name, kind)
        };

        // ZDR hard isolation for tools that do ask (network tools normally
        // bypass this path; `run_single_tool` denies them before dispatch).
        if let Some(reason) =
            crate::permissions::zdr_tool_violation(&self.session, &tool_name, kind)
        {
            return PermissionOutcome {
                decision: PermissionDecision::Deny,
                reason: Some(reason),
            };
        }

        let mode = self.session.meta().mode;
        let allow_catastrophic = self.session.config.permissions.allow_catastrophic;
        let permissions = &self.session.permissions;
        let call = crate::permissions::rules::Call {
            tool: &tool_name,
            subject: draft.subject.as_ref(),
            risk: draft.risk,
        };
        // A forced prompt (a subagent route change) is outside the rules.
        let verdict = if force_ask {
            DenyVerdict::Clear
        } else {
            permissions.deny_verdict(&call)
        };
        let gate_decision = if force_ask {
            GateDecision::Ask
        } else {
            let gate = crate::permissions::gate(mode, kind, draft.risk, allow_catastrophic);
            match (&verdict, gate) {
                // Deny wins, in every mode.
                (DenyVerdict::Denied(rule), _) => {
                    log::info!("permission denied by rule `{rule}`: tool={tool_name}");
                    GateDecision::Deny(format!("denied by permission rule `{rule}`"))
                }
                // A deny rule that may match: never allowed unasked, and the
                // allow rules are not consulted.
                (DenyVerdict::Unsure(_), GateDecision::Allow) => GateDecision::Ask,
                (DenyVerdict::Unsure(_), gate) => gate,
                // The user attached this very file: where the gate would ask (Build and
                // Auto), the attachment is the answer. A deny rule (above), Plan mode and
                // ZDR (the gate and the check before it) were decided first and still win.
                (DenyVerdict::Clear, GateDecision::Ask) if draft.user_attached => {
                    log::info!("permission allowed: the user attached the file: tool={tool_name}");
                    GateDecision::Allow
                }
                (DenyVerdict::Clear, GateDecision::Ask)
                    if permissions.allowed_by_rules(&call).await =>
                {
                    log::info!("permission allowed by rule: tool={tool_name}");
                    GateDecision::Allow
                }
                (DenyVerdict::Clear, gate) => gate,
            }
        };
        // Offered only where no deny rule may match: a grant must never be
        // one click away from a call a deny rule might cover.
        let offer_grant = !force_ask
            && matches!(verdict, DenyVerdict::Clear)
            && matches!(gate_decision, GateDecision::Ask);
        let project_rule = if offer_grant {
            permissions.project_rule(&call)
        } else {
            None
        };

        match gate_decision {
            GateDecision::Allow => PermissionOutcome {
                decision: PermissionDecision::AllowOnce,
                reason: None,
            },
            GateDecision::Deny(reason) => PermissionOutcome {
                decision: PermissionDecision::Deny,
                reason: Some(reason),
            },
            GateDecision::Ask => {
                let owner = self.owner_agent();
                let owner_id = owner
                    .as_ref()
                    .map(|agent| agent.id())
                    .unwrap_or_else(|| self.agent.clone());
                let target = permission_target(&tool_name, &draft.title, &draft.detail);
                let cache_key = crate::permissions::session_key(&tool_name, &target);
                let owner_name = owner
                    .as_ref()
                    .map(|agent| {
                        agent
                            .info
                            .read()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .name
                            .clone()
                    })
                    .unwrap_or_else(|| draft.agent_name.clone());

                let perm_id = pled_harness_types::PermissionId::generate();
                let perm_req = pled_harness_types::PermissionRequest {
                    id: perm_id.clone(),
                    agent: owner_id.clone(),
                    agent_name: owner_name,
                    call_id: draft.call_id.clone(),
                    tool: tool_name,
                    title: draft.title.clone(),
                    detail: draft.detail.clone(),
                    risk: draft.risk,
                    created_at_ms: pled_harness_types::now_ms(),
                    project_rule,
                };

                // One atomic step: the session grant and the queue insert are
                // decided together, so two concurrent calls for the same target
                // cannot both miss the cache and raise two prompts.
                let mut rx = match self
                    .session
                    .permissions
                    .register_or_cached(perm_req.clone(), &cache_key)
                {
                    crate::permissions::Registration::Granted => {
                        return PermissionOutcome {
                            decision: PermissionDecision::AllowSession,
                            reason: None,
                        };
                    }
                    crate::permissions::Registration::QueueFull => {
                        return PermissionOutcome {
                            decision: PermissionDecision::Deny,
                            reason: Some(format!(
                                "permission queue is full (maximum {})",
                                crate::permissions::MAX_PENDING
                            )),
                        };
                    }
                    crate::permissions::Registration::Pending(rx) => rx,
                };
                self.session
                    .events
                    .emit(pled_harness_types::Event::PermissionRequested(
                        perm_req.clone(),
                    ));
                self.session.emit_session_status();
                crate::hooks::notification(&self.session, &owner_id, Some(perm_req.tool.clone()));

                let agent_opt = owner;
                let item_seq = agent_opt
                    .as_ref()
                    .map(|a| {
                        a.transcript
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .next_seq()
                    })
                    .unwrap_or(0);

                let perm_item = pled_harness_types::TranscriptItem {
                    seq: item_seq,
                    agent: owner_id.clone(),
                    ts_ms: perm_req.created_at_ms,
                    kind: pled_harness_types::TranscriptKind::Permission(perm_req.clone()),
                };

                if let Some(agent) = &agent_opt {
                    agent
                        .transcript
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .upsert(perm_item.clone());
                }
                self.session
                    .events
                    .emit(pled_harness_types::Event::ItemAdded(perm_item.clone()));

                let (prev_status, prev_activity) = agent_opt
                    .as_ref()
                    .map(|agent| {
                        let info = agent.info.read().unwrap_or_else(|p| p.into_inner());
                        (info.status, info.activity.clone())
                    })
                    .unwrap_or((pled_harness_types::AgentStatus::Idle, None));

                if let Some(agent) = &agent_opt {
                    // From the status read above, in one step: a stop that
                    // landed since keeps `Stopped`.
                    agent.restore_status(
                        prev_status,
                        pled_harness_types::AgentStatus::WaitingApproval,
                        Some(draft.title.clone()),
                    );
                    self.session
                        .events
                        .emit(pled_harness_types::Event::AgentUpdated(agent.info()));
                }

                let cancel_token = agent_opt
                    .as_ref()
                    .and_then(|a| a.cancel.lock().unwrap_or_else(|p| p.into_inner()).clone());
                let normalize = |decision: PermissionDecision, reason: Option<String>| {
                    if reason.as_deref() == Some(crate::permissions::CANCELLED_BY_AGENT_REASON) {
                        (
                            PermissionDecision::Deny,
                            Some("interrupted".to_string()),
                            false,
                        )
                    } else {
                        (decision, reason, true)
                    }
                };

                let (decision, reason, emit_resolution) = match cancel_token {
                    Some(token) => {
                        let mut received = None;
                        let cancelled = {
                            tokio::select! {
                                biased;
                                _ = token.cancelled() => true,
                                res = &mut rx => {
                                    received = Some(res);
                                    false
                                }
                            }
                        };
                        if cancelled {
                            if self.session.permissions.cancel(&perm_id) {
                                (
                                    PermissionDecision::Deny,
                                    Some("interrupted".to_string()),
                                    true,
                                )
                            } else if let Ok((decision, reason)) = rx.try_recv() {
                                normalize(decision, reason)
                            } else {
                                (
                                    PermissionDecision::Deny,
                                    Some("interrupted".to_string()),
                                    false,
                                )
                            }
                        } else {
                            match received {
                                Some(Ok((decision, reason))) => normalize(decision, reason),
                                Some(Err(_)) if token.is_cancelled() => (
                                    PermissionDecision::Deny,
                                    Some("interrupted".to_string()),
                                    false,
                                ),
                                Some(Err(_)) => (
                                    PermissionDecision::Deny,
                                    Some("permission request aborted".to_string()),
                                    true,
                                ),
                                None => (
                                    PermissionDecision::Deny,
                                    Some("permission request aborted".to_string()),
                                    true,
                                ),
                            }
                        }
                    }
                    None => match rx.await {
                        Ok((decision, reason)) => normalize(decision, reason),
                        Err(_) => (
                            PermissionDecision::Deny,
                            Some("permission request aborted".to_string()),
                            true,
                        ),
                    },
                };

                // `AllowProject` for a request that offered no rule is the
                // user's yes to this call, and nothing more.
                let decision = match (decision, &perm_req.project_rule) {
                    (PermissionDecision::AllowProject, None) => {
                        log::warn!(
                            "allow_project for permission {perm_id} without a project rule; \
                             allowed once"
                        );
                        PermissionDecision::AllowOnce
                    }
                    (decision, _) => decision,
                };

                // Recorded before the resolution goes out, so a call that
                // follows the event already sees the grant.
                match (decision, &perm_req.project_rule) {
                    (PermissionDecision::AllowSession, _) => {
                        self.session.permissions.allow_for_session(cache_key);
                    }
                    (PermissionDecision::AllowProject, Some(rule)) => {
                        if let Err(error) = self
                            .session
                            .permissions
                            .grant_for_project(rule.clone())
                            .await
                        {
                            // The user's intent stands for this session even
                            // when the file cannot be written.
                            log::warn!("project grant `{rule}` not saved: {error}");
                            self.session.permissions.allow_for_session(cache_key);
                        }
                    }
                    (PermissionDecision::AllowProject, None)
                    | (PermissionDecision::AllowOnce | PermissionDecision::Deny, _) => {}
                }

                if emit_resolution {
                    self.session.emit_permission_resolution(
                        &perm_req,
                        Some(perm_item.seq),
                        decision,
                        reason.clone(),
                    );
                }

                if let Some(agent) = &agent_opt {
                    // A stop that landed during the permission wait wins over
                    // restoring the pre-permission status: only a status still
                    // `WaitingApproval` is put back, checked and set under one
                    // lock.
                    agent.restore_status(
                        pled_harness_types::AgentStatus::WaitingApproval,
                        prev_status,
                        prev_activity,
                    );
                    self.session
                        .events
                        .emit(pled_harness_types::Event::AgentUpdated(agent.info()));
                }

                PermissionOutcome { decision, reason }
            }
        }
    }
}

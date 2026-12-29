//! Subagent route policy, authorization, and spawn commit checks.

use pled_harness_tools::host::PermissionDraft;
use pled_harness_tools::{AgentSpec, ToolError};
use pled_harness_types::{
    AgentId, CallId, ModelInfo, ModelKind, ModelRoute, PermissionDecision, is_fusion_route,
    truncate_head_tail,
};

use super::SessionHost;

pub(super) fn detail(from: &ModelRoute, to: &ModelRoute) -> String {
    format!("Subagent route {to} differs from orchestrator route {from}")
}

impl SessionHost {
    pub(super) fn route_granted(&self, from: &ModelRoute, to: &ModelRoute) -> bool {
        let key = crate::permissions::session_key("agent.route", &detail(from, to));
        self.session.permissions.is_allowed_for_session(&key)
    }

    pub(super) fn filter_routes(
        &self,
        models: &mut Vec<ModelInfo>,
        from: &ModelRoute,
        no_prompt: bool,
    ) {
        let grants = no_prompt && self.session.permissions.has_session_grants();
        models.retain(|model| {
            let to = &model.route;
            !is_fusion_route(to)
                && restricted_subagent_denial(to, &self.session.config.agents).is_none()
                && (!no_prompt
                    || route_auto_allowed(from, to)
                    || grants && self.route_granted(from, to))
        });
    }

    pub(super) fn route_denial(&self, asked: &ModelRoute, reason: &str) -> ToolError {
        let from = self.session.meta().model;
        let (mut models, _) = self.session.providers.list_models_nowait();
        self.filter_routes(&mut models, &from, true);
        // Keep the active route first, including on providers without a catalog.
        let current = std::iter::once(&from).filter(|route| {
            !is_fusion_route(route)
                && self.session.providers.is_model_allowed(route)
                && self.session.providers.check_zdr(route).is_ok()
                && restricted_subagent_denial(route, &self.session.config.agents).is_none()
        });
        let other = models
            .iter()
            .filter(|m| m.kind == ModelKind::Chat && m.route != from)
            .map(|m| &m.route);
        let routes = current
            .chain(other)
            .take(8)
            .map(|r| truncate_head_tail(&r.to_string(), 120))
            .collect::<Vec<_>>()
            .join(", ");
        let routes = if routes.is_empty() {
            "none listed"
        } else {
            &routes
        };
        ToolError::Denied(format!(
            "agent.route denied for {asked}: {reason}. Do not retry this route. Routes usable without consent: {routes}. Omit `model` and `kind` for the session default."
        ))
    }
}

fn zdr_denied_subagent() -> ToolError {
    ToolError::Denied(format!(
        "{}: subagent spawning is disabled while zero-data-retention is active",
        crate::permissions::ZDR_BLOCKED
    ))
}

pub(crate) fn restricted_subagent_denial(
    route: &ModelRoute,
    agents: &pled_harness_types::AgentsConfig,
) -> Option<ToolError> {
    if agents.allow_restricted {
        return None;
    }
    let lower = route.model.to_ascii_lowercase();
    let matched = agents.restricted_models.iter().find(|pattern| {
        let needle = pattern.trim().to_ascii_lowercase();
        !needle.is_empty() && lower.contains(&needle)
    })?;
    Some(ToolError::Denied(format!(
        "subagent model '{route}' is restricted (matches `{matched}`); \
         set `agents.allow_restricted = true` to allow it"
    )))
}

fn route_auto_allowed(from: &ModelRoute, to: &ModelRoute) -> bool {
    if to == from {
        return true;
    }
    match (
        pled_harness_provider::model_family(&from.model),
        pled_harness_provider::model_family(&to.model),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

impl SessionHost {
    /// The body of [`pled_harness_tools::ToolHost::spawn_agent`], split out so the trait method can
    /// time the whole call. Takes the spec by value so the route can be resolved
    /// in place without cloning the prompt.
    pub(super) async fn spawn_agent_inner(
        &self,
        mut spec: AgentSpec,
    ) -> Result<AgentId, ToolError> {
        if self.session.zdr_active() {
            return Err(zdr_denied_subagent());
        }
        if spec.name.as_deref() == Some(pled_harness_types::SIDEKICK_NAME)
            && self.session.fusion_active()
        {
            return Err(ToolError::invalid(
                "the name `sidekick` is the Fusion sidekick's; use `delegate` to give it work",
            ));
        }
        let requested_route = spec.model.take();
        let owner = self
            .owner_agent()
            .ok_or_else(|| ToolError::failed("agent not found"))?;
        let (owner_id, owner_name, owner_route) = {
            let info = owner.info.read().unwrap_or_else(|p| p.into_inner());
            (info.id.clone(), info.name.clone(), info.model.clone())
        };
        // A spawn that names no model runs on the `[roles].subagent` tier's model
        // (flash by default). The tier is the user's standing setting, so that
        // choice needs no per-spawn `agent.route` approval; a restricted model is
        // never picked.
        let tier_default = match requested_route {
            Some(_) => None,
            None => self.session.role_route(
                self.session.config.roles.subagent,
                &owner_route,
                None,
                &|model| {
                    restricted_subagent_denial(&model.route, &self.session.config.agents).is_none()
                },
            ),
        };
        let requested_route = requested_route.or_else(|| tier_default.clone());
        // The pair this spawn will be judged by: the orchestrator route it
        // departs from, and the route the subagent would actually run on.
        let authorized_from = owner_route;
        let asked_route = requested_route
            .clone()
            .unwrap_or_else(|| authorized_from.clone());
        if let Err(err) = self.session.providers.check_model_allowed(&asked_route) {
            return Err(ToolError::Denied(err.to_string()));
        }
        if let Some(err) = restricted_subagent_denial(&asked_route, &self.session.config.agents) {
            return Err(err);
        }
        if !route_auto_allowed(&authorized_from, &asked_route)
            && tier_default.as_ref() != Some(&asked_route)
        {
            if self.session.permissions.auto_denies_prompts()
                && !self.route_granted(&authorized_from, &asked_route)
            {
                return Err(
                    self.route_denial(&asked_route, "headless sessions cannot ask for consent")
                );
            }
            let outcome = self
                .request_permission_inner(
                    PermissionDraft {
                        agent: owner_id.clone(),
                        agent_name: owner_name,
                        call_id: CallId::generate(),
                        title: format!("Authorize subagent route {asked_route}"),
                        detail: detail(&authorized_from, &asked_route),
                        risk: None,
                        tool_name: Some("agent.route".to_string()),
                        tool_kind: Some(pled_harness_tools::ToolKind::Control),
                        subject: None,
                        user_attached: false,
                    },
                    true,
                )
                .await;
            if outcome.decision == PermissionDecision::Deny {
                return Err(self.route_denial(
                    &asked_route,
                    outcome.reason.as_deref().unwrap_or("user declined"),
                ));
            }
        }

        // Commit point. The user answers that prompt in their own time, and both
        // the session route and the ZDR flag can move while it is open, so the
        // decision above is re-read here — ZDR, restricted, and route under one
        // guard, with nothing awaited in between — and anything it does not
        // cover is refused instead of spawned. A toggle landing after this point
        // still fails closed downstream: `set_model` propagates to live
        // subagents still on the old route, and the turn loop re-checks the ZDR
        // flag before every provider call.
        let effective_route = {
            let meta = self.session.meta.read().unwrap_or_else(|p| p.into_inner());
            if self.session.zdr_active() {
                return Err(zdr_denied_subagent());
            }
            let current_route = meta.model.clone();
            let effective = requested_route.unwrap_or_else(|| current_route.clone());
            if let Err(err) = self.session.providers.check_model_allowed(&effective) {
                return Err(ToolError::Denied(err.to_string()));
            }
            if let Some(err) = restricted_subagent_denial(&effective, &self.session.config.agents) {
                return Err(err);
            }
            let covered = route_auto_allowed(&current_route, &effective)
                || tier_default.as_ref() == Some(&effective)
                || (current_route == authorized_from && effective == asked_route);
            if !covered {
                return Err(ToolError::Denied(format!(
                    "session route changed from {authorized_from} to {current_route} while the \
                     subagent route {effective} was being authorized; spawn again to confirm it"
                )));
            }
            effective
        };

        spec.model = Some(effective_route);
        self.session
            .spawn_agent(spec)
            .await
            .map_err(|e| ToolError::Failed(e.to_string()))
    }

    pub(super) async fn generate_media_inner(
        &self,
        req: pled_harness_tools::host::ToolMediaRequest,
    ) -> Result<pled_harness_types::media::MediaGenResult, String> {
        if let Some(core) = self.session.idle_watch.core()
            && !core.network.online()
        {
            return Err("network is isolated".to_string());
        }
        let media_cfg = self.session.config.media.clone();
        let configured = match req.kind {
            pled_harness_types::media::MediaKind::Image => media_cfg.image_model.as_deref(),
            pled_harness_types::media::MediaKind::Video => media_cfg.video_model.as_deref(),
        };
        let target = self
            .session
            .providers
            .resolve_media_route(req.kind, req.model.as_deref(), configured)
            .await
            .map_err(|e| e.to_string())?;
        let cwd = self.session.meta().cwd;
        let output_dir = media_cfg
            .output_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|raw| {
                let p = std::path::Path::new(raw);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    cwd.join(p)
                }
            })
            .unwrap_or_else(|| cwd.join(".pled").join("media"));
        let output_path = req.output_path.map(|raw| {
            let p = std::path::Path::new(&raw);
            if p.is_absolute() {
                raw
            } else {
                cwd.join(p).to_string_lossy().into_owned()
            }
        });
        let size = req.size.or_else(|| {
            (req.kind == pled_harness_types::media::MediaKind::Image)
                .then(|| media_cfg.default_image_size.clone())
                .flatten()
        });
        let duration_secs = req.duration_secs.or_else(|| {
            (req.kind == pled_harness_types::media::MediaKind::Video)
                .then_some(media_cfg.default_video_duration_secs)
        });
        let count = req
            .count
            .map(|c| u8::try_from(c.min(u32::from(u8::MAX))).unwrap_or(u8::MAX));
        let media_req = pled_harness_provider::media::MediaGenRequest {
            kind: req.kind,
            model: target.route.model,
            prompt: req.prompt,
            size,
            aspect_ratio: req.aspect_ratio,
            duration_secs,
            count,
            reference_images: req.reference_images,
            output_path,
            output_dir,
        };
        target
            .provider
            .generate_media(media_req)
            .await
            .map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn ledger_acquire_borrow_inner(
        &self,
        agent: &AgentId,
        path: &std::path::Path,
        mode: pled_harness_tools::host::BorrowMode,
        glob: Option<&str>,
        symbol: Option<&str>,
        current: Option<&str>,
        proposed: Option<&str>,
    ) -> Result<pled_harness_tools::WriteLock, ToolError> {
        let name = self
            .session
            .agent(agent)
            .map(|a| a.info().name)
            .unwrap_or_else(|| agent.to_string());
        let shown = crate::ledger::shown_path(path, &self.session.meta().cwd);
        self.session
            .ledger
            .borrow_guard(
                agent, &name, path, &shown, mode, glob, symbol, current, proposed,
            )
            .await
            .map(pled_harness_tools::WriteLock::holding)
            .map_err(ToolError::Failed)
    }

    pub(super) async fn ledger_check_bash_inner(
        &self,
        agent: &AgentId,
        command: &str,
        cwd: &std::path::Path,
    ) -> Result<(), ToolError> {
        self.session
            .ledger
            .check_bash_command(agent, command, cwd)
            .await
            .map_err(ToolError::Failed)
    }

    pub(super) async fn ledger_delta_read_inner(
        &self,
        agent: &AgentId,
        path: &std::path::Path,
        text: &str,
        anchors: bool,
    ) -> Option<pled_harness_tools::host::DeltaRead> {
        self.session
            .ledger
            .delta_read(agent, path, text, anchors)
            .await
    }
}

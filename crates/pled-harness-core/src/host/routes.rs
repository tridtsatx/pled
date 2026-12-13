//! Subagent route policy, authorization, and spawn commit checks.

use pled_harness_tools::host::PermissionDraft;
use pled_harness_tools::{AgentSpec, ToolError};
use pled_harness_types::{
    AgentId, CallId, ModelInfo, ModelKind, ModelRoute, PermissionDecision, is_fusion_route,
    truncate_head_tail,
};

use super::SessionHost;

fn route_permission(
    language: &str,
    from: &ModelRoute,
    to: &ModelRoute,
) -> Result<(String, String), ToolError> {
    use pled_harness_i18n::key;
    let messages = super::permission_messages(language);
    let args = [
        ("route", to.to_string().into()),
        ("from", from.to_string().into()),
    ];
    let text = |key| {
        messages
            .get(key, &args)
            .ok_or_else(|| ToolError::failed(format!("missing permission message: {key}")))
    };
    Ok((
        text(key!("common-subagent-route-title"))?,
        text(key!("common-subagent-route-detail"))?,
    ))
}

impl SessionHost {
    pub(super) fn route_granted(&self, from: &ModelRoute, to: &ModelRoute) -> bool {
        let Ok((_, detail)) = route_permission(&self.session.config.ui.language, from, to) else {
            return false;
        };
        let key = crate::permissions::session_key("agent.route", &detail);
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
            let (title, detail) = route_permission(
                &self.session.config.ui.language,
                &authorized_from,
                &asked_route,
            )?;
            let outcome = self
                .request_permission_inner(
                    PermissionDraft {
                        agent: owner_id.clone(),
                        agent_name: owner_name,
                        call_id: CallId::generate(),
                        title,
                        detail,
                        risk: None,
                        tool_name: Some("agent.route".to_string()),
                        tool_kind: Some(pled_harness_tools::ToolKind::Control),
                        subject: None,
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
}

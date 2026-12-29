//! Session model, effort, permission mode and zero-data-retention settings.

use std::sync::Arc;

use pled_harness_types::{
    AgentInfo, AutoEffortMode, Effort, Mode, ModelFlags, ModelRoute, ZdrMode,
};

use super::Session;
use crate::CoreError;
use crate::agent::Agent;

impl Session {
    /// Switch the session model. The route must resolve against this session's
    /// provider registry — the turn loop resolves the same way, so an unknown
    /// provider is rejected here instead of failing the next turn.
    ///
    /// The route propagates to the main agent's `AgentInfo` and to every live
    /// subagent still on the old session model: those inherited it via
    /// `spec.model = None`, while subagents spawned with an explicit model keep
    /// theirs. Each updated info is persisted and broadcast, so the next loop
    /// iteration of a running turn sees the new route too.
    pub async fn set_model(self: &Arc<Self>, route: ModelRoute) -> Result<(), CoreError> {
        // The virtual Fusion entry is not a model: it asks for the default pair.
        if pled_harness_types::is_fusion_route(&route) {
            return self
                .set_fusion(Some(pled_harness_types::FusionChoice {
                    provider: Some(route.provider),
                    ..Default::default()
                }))
                .await;
        }
        self.apply_model(route.clone()).await?;
        // Any other model is a way out of Fusion, unless it is the lead itself.
        if self.fusion_pick().is_some_and(|pick| pick.lead != route) {
            self.end_fusion().await;
        }
        Ok(())
    }

    /// Move the session onto `route`: the model change itself, shared by
    /// `set_model` and Fusion's choice of the lead.
    pub(crate) async fn apply_model(&self, route: ModelRoute) -> Result<(), CoreError> {
        let _settings_guard = self.settings_lock.lock().await;
        self.resolve_model(&route).await?;

        let old_model = {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut meta.model, route.clone())
        };
        if old_model != route {
            self.refresh_efforts(&route);
            let agents: Vec<Arc<Agent>> = self
                .agents
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .values()
                .filter(|a| {
                    let info = a.info();
                    info.id.is_main() || (info.status.is_live() && info.model == old_model)
                })
                .cloned()
                .collect();
            for agent in agents {
                agent.clear_effort_tracking();
                agent
                    .history
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clear_effort_markers();
            }
        }

        self.update_agent_infos(|info| {
            if info.id.is_main()
                || (info.status.is_live()
                    && info.model == old_model
                    && !crate::fusion::is_sidekick(info))
            {
                info.model = route.clone();
                true
            } else {
                false
            }
        })
        .await;
        self.publish_context_window();

        // The new model may not offer the current effort: move it to the nearest
        // level it does support so every client sees a valid pair.
        let current = self.meta().effort;
        let clamped = self.clamp_effort_for(&route, current).await;
        if clamped != current {
            self.set_effort_locked(clamped).await;
        }
        if self.meta().auto_effort.is_enabled() && !self.supports_effort_updates_sync(&route) {
            {
                let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
                meta.auto_effort = AutoEffortMode::Off;
            }
            self.touch();
        }

        // Synchronize live/persisted external CLI sessions for agents that moved
        // onto `route`: keep the live session only if it belongs to the same
        // transport and accepts `set_model` in place; otherwise reset so the next
        // turn opens a fresh session seeded from Pled Harness's complete history.
        let affected: Vec<Arc<Agent>> = self
            .agents
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .filter(|a| {
                let info = a.info();
                info.id.is_main()
                    || (info.status.is_live()
                        && info.model == route
                        && !crate::fusion::is_sidekick(&info))
            })
            .cloned()
            .collect();
        for agent in affected {
            let effective_effort = agent.info().effort;
            // Never touch or close an external session while a turn is running;
            // record a pending switch for `ensure_external_session` to apply
            // before the next `send` (or on turn exit if switching provider).
            let Ok(_turn_guard) = agent.turn_lock.try_lock() else {
                agent.set_pending_external_route(Some(
                    crate::agent::external::PendingExternalRoute {
                        route: route.clone(),
                        effort: effective_effort,
                    },
                ));
                continue;
            };
            agent.set_pending_external_route(None);
            let mut needs_reset = false;
            let has_live = {
                let mut ext = agent.external.lock().await;
                if let Some(state) = ext.as_mut() {
                    if state.transport_id == route.provider {
                        if state.model != route.model || state.effort != effective_effort {
                            match state
                                .session
                                .set_model(&route.model, Some(effective_effort))
                                .await
                            {
                                Ok(()) => {
                                    state.model = route.model.clone();
                                    state.effort = effective_effort;
                                }
                                Err(_) => needs_reset = true,
                            }
                        }
                    } else {
                        needs_reset = true;
                    }
                    true
                } else {
                    false
                }
            };
            let stale_persisted = !has_live
                && agent
                    .persisted_external_session()
                    .is_some_and(|p| p.transport != route.provider || old_model != route);
            if needs_reset || stale_persisted {
                agent.reset_external_session(self).await;
            }
        }

        self.touch();
        Ok(())
    }

    /// Same propagation as `set_model`, for the reasoning effort. An effort the
    /// session model does not support is clamped to the nearest one it does.
    pub async fn set_effort(&self, effort: Effort) {
        let _settings_guard = self.settings_lock.lock().await;
        self.set_effort_locked(effort).await;
    }

    /// Enable or disable cache-safe automatic reasoning effort (`decider` or `self_tool`).
    pub async fn set_auto_effort(&self, mode: AutoEffortMode) -> Result<(), CoreError> {
        let _settings_guard = self.settings_lock.lock().await;
        if mode.is_enabled() {
            let route = self.meta().model;
            let provider = self.resolve_model(&route).await?;
            if !provider.supports_effort_updates(&route.model) {
                return Err(CoreError::Invalid(format!(
                    "auto effort requires cache-safe mid-conversation effort updates, which {route} does not support"
                )));
            }
        }
        {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            meta.auto_effort = mode;
        }
        self.touch();
        Ok(())
    }

    async fn set_effort_locked(&self, effort: Effort) {
        let model = self.meta().model;
        let effort = self.clamp_effort_for(&model, effort).await;
        let old_effort = {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut meta.effort, effort)
        };

        self.update_agent_infos(|info| {
            if info.id.is_main()
                || (info.status.is_live()
                    && info.effort == old_effort
                    && !crate::fusion::is_sidekick(info))
            {
                info.effort = effort;
                true
            } else {
                false
            }
        })
        .await;

        let affected: Vec<Arc<Agent>> = self
            .agents
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .filter(|a| {
                let info = a.info();
                info.id.is_main()
                    || (info.status.is_live()
                        && info.effort == effort
                        && !crate::fusion::is_sidekick(&info))
            })
            .cloned()
            .collect();
        for agent in affected {
            let Ok(_turn_guard) = agent.turn_lock.try_lock() else {
                let info = agent.info();
                agent.set_pending_external_route(Some(
                    crate::agent::external::PendingExternalRoute {
                        route: info.model,
                        effort,
                    },
                ));
                continue;
            };
            agent.set_pending_external_route(None);
            let mut needs_reset = false;
            {
                let mut ext = agent.external.lock().await;
                if let Some(state) = ext.as_mut()
                    && state.effort != effort
                {
                    match state.session.set_model(&state.model, Some(effort)).await {
                        Ok(()) => state.effort = effort,
                        Err(_) => needs_reset = true,
                    }
                }
            }
            if needs_reset {
                agent.reset_external_session(self).await;
            }
        }

        self.touch();
    }

    pub fn set_mode(&self, mode: Mode) {
        {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            meta.mode = mode;
        }
        self.touch();
    }

    /// ZDR is active when the config forces it (`always`) or the session toggle
    /// is on under `zdr = "session"`. While active, network tools, MCP calls
    /// and subagent spawns are denied and model switching is restricted.
    pub fn zdr_active(&self) -> bool {
        match self.config.zdr {
            ZdrMode::Always => true,
            ZdrMode::Session => self.meta().zdr,
            ZdrMode::Off => false,
        }
    }

    /// Session ZDR toggle; persists through `meta` (touch upserts the row and
    /// emits `SessionUpdated`, which the client snapshot carries).
    ///
    /// Enabling requires the current route to be flagged `zdr_capable` —
    /// otherwise the submit guard would just reject the next prompt anyway,
    /// so the refusal happens here with an actionable error.
    pub fn set_zdr(&self, zdr: bool) -> Result<(), CoreError> {
        if zdr {
            let route = self.meta().model;
            if !self.route_zdr_capable(&route.to_string()) {
                return Err(CoreError::Invalid(format!(
                    "zdr_blocked: {route} is not ZDR-capable; choose a ZDR model first"
                )));
            }
        }
        {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            meta.zdr = zdr;
        }
        self.touch();
        Ok(())
    }

    /// Flags for one `provider/model` key; absent entry means all-false.
    pub fn model_flags(&self, key: &str) -> ModelFlags {
        self.model_flags
            .read()
            .map(|f| f.get(key).copied().unwrap_or_default())
            .unwrap_or_default()
    }

    /// Merge a flag update for one `provider/model` key.
    ///
    /// While ZDR is active, `zdr_capable` cannot be stripped from the
    /// currently routed model: the turn loop re-resolves that route on every
    /// iteration, so unmarking it mid-turn would wedge the session.
    pub fn set_model_flags(&self, key: String, flags: ModelFlags) -> Result<(), CoreError> {
        if self.zdr_active()
            && self.meta().model.to_string() == key
            && self.model_flags(&key).zdr_capable
            && !flags.zdr_capable
        {
            return Err(CoreError::Invalid(
                "zdr_blocked: cannot unmark the active route while ZDR is on".into(),
            ));
        }
        let mut map = self.model_flags.write().unwrap_or_else(|p| p.into_inner());
        if flags == ModelFlags::default() {
            map.remove(&key);
        } else {
            map.insert(key, flags);
        }
        Ok(())
    }

    /// Run `update` against each agent's `AgentInfo`; where it returns `true`,
    /// persist the row and emit `AgentUpdated`.
    async fn update_agent_infos(&self, update: impl Fn(&mut AgentInfo) -> bool) {
        let agents: Vec<Arc<Agent>> = self
            .agents
            .read()
            .map(|a| a.values().cloned().collect())
            .unwrap_or_default();
        // Collect first (no lock is held across an await), then pipeline the writes:
        // the store thread queues them, so N rows cost one round of latency, not N.
        let mut updated: Vec<(Arc<Agent>, AgentInfo)> = Vec::new();
        for agent in agents {
            let updated_info = {
                let mut info = agent.info.write().unwrap_or_else(|p| p.into_inner());
                if update(&mut info) {
                    Some(info.clone())
                } else {
                    None
                }
            };
            if let Some(info) = updated_info {
                updated.push((agent, info));
            }
        }
        futures::future::join_all(
            updated
                .into_iter()
                .map(|(agent, info)| async move { self.publish_agent(&agent, info).await }),
        )
        .await;
    }
}

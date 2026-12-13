//! The Fusion team of one session: the lead is the main agent, the sidekick the
//! one persistent subagent named [`SIDEKICK_NAME`]. This module owns turning
//! Fusion on and off, the standing the switching rules read, and delivering
//! their verdicts to the lead.

use std::sync::{Arc, Mutex};

use pled_harness_types::{
    AgentId, AgentInfo, AgentStatus, FusionChoice, FusionPick, FusionRefusal, ModelRoute,
    SIDEKICK_NAME, is_fusion_route,
};

use super::rules::{Decider, Handover, RuleDecider, Signal, Standing};
use crate::CoreError;
use crate::agent::Agent;
use crate::inject::Injection;
use crate::session::Session;

/// What the switching rules track, per session. In memory only: the standing is
/// about the current stretch of work, and a daemon restart is a fresh stretch.
#[derive(Default)]
pub struct Team {
    standing: Mutex<Standing>,
}

impl Team {
    /// Fold `signal` into the standing and ask `decider` what it means.
    pub(crate) fn signal(&self, decider: &dyn Decider, signal: Signal) -> Option<Handover> {
        let mut standing = self.standing.lock().unwrap_or_else(|p| p.into_inner());
        standing.observe(signal);
        let verdict = decider.decide(&standing, &signal);
        if matches!(verdict, Some(Handover::TakeOver { .. })) {
            standing.lead_has_work = true;
        }
        verdict
    }

    /// Whether the lead may hand the sidekick more work right now.
    pub(crate) fn delegation_open(&self) -> bool {
        !self
            .standing
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .lead_has_work
    }

    #[cfg(test)]
    pub(crate) fn standing(&self) -> Standing {
        *self.standing.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Apply `signal` and, when the rules want the lead to act, tell it. A no-op
/// outside Fusion mode, so the call sites need no check of their own.
pub(crate) fn note(session: &Arc<Session>, signal: Signal) {
    if !session.fusion_active() {
        return;
    }
    let Some(handover) = session.fusion_team.signal(&RuleDecider::default(), signal) else {
        return;
    };
    let Some(lead) = session.main_agent() else {
        return;
    };
    let notice = Injection::SystemNotice(handover.notice());
    // A parked notice starts no turn; a delivered one rides the turn the report
    // or question that caused it is already waking.
    if !session.hold_notice(&lead, &notice) {
        lead.injections.push(notice);
    }
}

/// The live sidekick agent: the newest one by that name that is not `Failed`
/// (a failed subagent cannot be resumed; the next delegation starts a new one).
pub(crate) fn find_sidekick(session: &Session) -> Option<Arc<Agent>> {
    session
        .agents
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .values()
        .filter(|agent| {
            let info = agent.info();
            info.name == SIDEKICK_NAME
                && info.kind == pled_harness_types::AgentKind::Sub
                && info.status != AgentStatus::Failed
        })
        .max_by_key(|agent| agent.info().started_at_ms)
        .cloned()
}

/// Whether `info` is the sidekick's card.
pub fn is_sidekick(info: &AgentInfo) -> bool {
    info.name == SIDEKICK_NAME && info.kind == pled_harness_types::AgentKind::Sub
}

impl Session {
    /// Whether this session runs in Fusion mode.
    pub fn fusion_active(&self) -> bool {
        self.meta
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .fusion
            .is_some()
    }

    /// The pair this session runs, if any.
    pub fn fusion_pick(&self) -> Option<FusionPick> {
        self.meta
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .fusion
            .clone()
    }

    /// The lead's tool set follows the mode: `delegate` is there in Fusion and
    /// nowhere else.
    fn refresh_lead_tools(&self) {
        let Some(main) = self.main_agent() else {
            return;
        };
        let all = self.tools.read().unwrap_or_else(|p| p.into_inner()).clone();
        *main.tools.write().unwrap_or_else(|p| p.into_inner()) =
            pled_harness_tools::orchestrator_tools(&all, self.fusion_active());
    }

    /// Turn Fusion on with `choice` (an unset half is picked by tier), or off.
    /// The session's model becomes the lead's route; turning Fusion off leaves
    /// it there, so the user keeps the model they were working with.
    pub async fn set_fusion(
        self: &Arc<Self>,
        choice: Option<FusionChoice>,
    ) -> Result<(), CoreError> {
        let Some(choice) = choice else {
            self.end_fusion().await;
            return Ok(());
        };
        let pick = self.resolve_fusion(choice)?;
        self.providers.resolve(&pick.sidekick).await?;
        self.apply_model(pick.lead.clone()).await?;
        let changed = {
            let mut meta = self.meta.write().unwrap_or_else(|p| p.into_inner());
            let previous = meta.fusion.replace(pick.clone());
            previous.is_none_or(|old| old.sidekick != pick.sidekick)
        };
        if changed {
            // A sidekick on the old route would keep working on a model the
            // user has since swapped out: it ends, the next delegation starts
            // one on the new route.
            self.retire_sidekick().await;
        }
        self.refresh_lead_tools();
        *self
            .fusion_team
            .standing
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Standing::default();
        self.touch();
        Ok(())
    }

    /// Leave Fusion mode: the sidekick stops, the model stays.
    pub(crate) async fn end_fusion(self: &Arc<Self>) {
        let was_on = self
            .meta
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .fusion
            .take()
            .is_some();
        if !was_on {
            return;
        }
        self.retire_sidekick().await;
        self.refresh_lead_tools();
        self.touch();
    }

    async fn retire_sidekick(self: &Arc<Self>) {
        if let Some(sidekick) = find_sidekick(self)
            && sidekick.status().is_live()
        {
            let id: AgentId = sidekick.id();
            // The orchestrator's own stop: the user did not stop it, so a later
            // delegation may resume it without asking.
            let _ = self
                .stop_agent_by(&id, crate::rpc::StopOrigin::Orchestrator)
                .await;
        }
    }

    /// Both halves of the pair for `choice`; an unset half comes from the
    /// provider's catalog by tier (lead: frontier, sidekick: `[roles].sidekick`).
    fn resolve_fusion(&self, choice: FusionChoice) -> Result<FusionPick, CoreError> {
        if self.zdr_active() {
            return Err(CoreError::Fusion(FusionRefusal::Zdr));
        }
        let current = self.meta().model;
        let provider = choice
            .provider
            .clone()
            .or_else(|| choice.lead.as_ref().map(|r| r.provider.clone()))
            .or_else(|| choice.sidekick.as_ref().map(|r| r.provider.clone()))
            .unwrap_or_else(|| current.provider.clone());
        let supported = self
            .providers
            .get(&provider)
            .is_some_and(|p| p.supports_fusion());
        if !supported {
            return Err(CoreError::Fusion(FusionRefusal::UnsupportedProvider {
                provider,
            }));
        }
        let near = ModelRoute::new(provider.clone(), "");
        let lead = choice
            .lead
            .or_else(|| {
                self.role_route(
                    pled_harness_types::RoleTier::Frontier,
                    &near,
                    None,
                    &usable_lead,
                )
            })
            .ok_or_else(|| {
                CoreError::Fusion(FusionRefusal::NoLead {
                    provider: provider.clone(),
                })
            })?;
        let sidekick = choice
            .sidekick
            .or_else(|| {
                self.role_route(self.config.roles.sidekick, &near, None, &|model| {
                    usable_lead(model)
                        && crate::host::restricted_subagent_denial(
                            &model.route,
                            &self.config.agents,
                        )
                        .is_none()
                })
            })
            .unwrap_or_else(|| lead.clone());
        for route in [&lead, &sidekick] {
            if route.provider != provider {
                return Err(CoreError::Fusion(FusionRefusal::MixedProviders {
                    route: route.clone(),
                    provider,
                }));
            }
            if is_fusion_route(route) {
                return Err(CoreError::Fusion(FusionRefusal::Recursive));
            }
        }
        self.providers.check_model_allowed(&lead)?;
        self.providers.check_model_allowed(&sidekick)?;
        if crate::host::restricted_subagent_denial(&sidekick, &self.config.agents).is_some() {
            return Err(CoreError::Fusion(FusionRefusal::Restricted {
                route: sidekick,
            }));
        }
        Ok(FusionPick { lead, sidekick })
    }
}

/// A model the daemon may pick for a Fusion half: never the virtual entry.
fn usable_lead(model: &pled_harness_types::ModelInfo) -> bool {
    !is_fusion_route(&model.route)
}

//! Devin Fusion on the client side: the default pair, the two halves a user may
//! pick, the `SetFusion` batch, and the composer chip text. Pure functions over
//! the model list so the GUI and the TUI share one answer.

use pled_harness_types::{
    FusionChoice, FusionPick, ModelInfo, ModelKind, ModelRoute, ModelTier, Request, SIDEKICK_NAME,
    is_fusion_route,
};

use super::ClientState;
use super::transcript::TranscriptRender;

#[cfg(test)]
#[path = "fusion_tests.rs"]
mod fusion_tests;

/// Whether `model` can be one half of a Fusion pair on `provider`.
fn is_selectable(model: &ModelInfo, provider: &str) -> bool {
    model.route.provider == provider
        && model.kind == ModelKind::Chat
        && !is_fusion_route(&model.route)
}

/// Sort key: higher tier first (unrated last), then higher intelligence first.
fn rank(model: &ModelInfo) -> (std::cmp::Reverse<Option<ModelTier>>, std::cmp::Reverse<i64>) {
    // Intelligence is a catalog score; scaled to keep the key `Ord`.
    let score = model.intelligence.map_or(i64::MIN, |i| (i * 1000.0) as i64);
    (std::cmp::Reverse(model.tier), std::cmp::Reverse(score))
}

/// The chat models of `provider` a user may pick for either half, without the
/// Fusion entry itself: strongest tier first, then by intelligence, ties in
/// catalog order.
pub fn fusion_selectable_models<'a>(models: &'a [ModelInfo], provider: &str) -> Vec<&'a ModelInfo> {
    let mut list: Vec<&ModelInfo> = models
        .iter()
        .filter(|model| is_selectable(model, provider))
        .collect();
    list.sort_by_key(|model| rank(model));
    list
}

/// The pair Fusion starts with on `provider`: the strongest model leads, while
/// the daemon chooses the sidekick from `[roles].sidekick`.
pub fn default_fusion_choice(models: &[ModelInfo], provider: &str) -> FusionChoice {
    let lead = models
        .iter()
        .filter(|model| is_selectable(model, provider))
        .min_by_key(|model| rank(model))
        .map(|model| model.route.clone());
    FusionChoice {
        provider: Some(provider.to_owned()),
        lead,
        sidekick: None,
    }
}

/// The catalog's Fusion entry, if the provider lists one.
pub fn fusion_entry(models: &[ModelInfo]) -> Option<&ModelInfo> {
    models.iter().find(|m| is_fusion_route(&m.route))
}

/// A route's catalog display name, falling back to its model id.
pub fn route_display_name(route: &ModelRoute, models: &[ModelInfo]) -> String {
    models
        .iter()
        .find(|m| &m.route == route)
        .map(|m| m.display_name.trim())
        .filter(|name| !name.is_empty())
        .map_or_else(|| route.model.clone(), str::to_owned)
}

/// `Fusion: <lead> · <sidekick>` with catalog display names.
pub fn fusion_chip_text(pick: &FusionPick, models: &[ModelInfo]) -> String {
    format!(
        "Fusion: {} · {}",
        route_display_name(&pick.lead, models),
        route_display_name(&pick.sidekick, models)
    )
}

/// Whether an agent card is the Fusion sidekick: the reserved name on a
/// subagent. (pled-harness-core owns the daemon-side twin; clients do not depend on it.)
pub fn is_sidekick(info: &pled_harness_types::AgentInfo) -> bool {
    info.kind == pled_harness_types::AgentKind::Sub && info.name == SIDEKICK_NAME
}

/// Whether `choice` names exactly the pair the session already runs.
fn already_picked(choice: &FusionChoice, current: Option<&FusionPick>) -> bool {
    let Some(current) = current else { return false };
    choice.lead.as_ref().is_some_and(|l| *l == current.lead)
        && choice
            .sidekick
            .as_ref()
            .is_some_and(|s| *s == current.sidekick)
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// The session's Fusion pair, when it runs in Fusion mode.
    pub fn fusion_pick(&self) -> Option<&FusionPick> {
        self.meta.as_ref()?.fusion.as_ref()
    }

    /// The chip text while Fusion is on.
    pub fn fusion_chip(&self) -> Option<String> {
        self.fusion_pick()
            .map(|pick| fusion_chip_text(pick, &self.models))
    }

    /// The route the model pickers mark as current: the Fusion entry while the
    /// session runs in Fusion (its own model is only the lead), else the session
    /// model.
    pub fn picker_model(&self) -> Option<ModelRoute> {
        if self.fusion_pick().is_some()
            && let Some(entry) = fusion_entry(&self.models)
        {
            return Some(entry.route.clone());
        }
        self.meta.as_ref().map(|meta| meta.model.clone())
    }

    /// The pair Fusion would start with, on the Fusion entry's provider.
    pub fn default_fusion(&self) -> Option<FusionChoice> {
        let entry = fusion_entry(&self.models)?;
        Some(default_fusion_choice(&self.models, &entry.route.provider))
    }

    /// Turn Fusion on with `choice`. Nothing when the session already runs
    /// exactly that pair. While onboarding there is no session to put Fusion on:
    /// the refused attach is retried on the lead, and the request follows it —
    /// it waits in the pending queue and goes out once the session exists, so the
    /// first session starts in Fusion with the chosen pair.
    pub fn fusion_switch_actions(&self, choice: FusionChoice) -> Vec<crate::action::Action> {
        if let Some(lead) = &choice.lead
            && let Some(attach) = self.onboarding_attach(lead, None)
        {
            return vec![
                crate::action::Action::SwitchSession { attach },
                set_fusion_action(Some(choice)),
            ];
        }
        if already_picked(&choice, self.fusion_pick()) {
            return vec![];
        }
        vec![set_fusion_action(Some(choice))]
    }

    /// Turn Fusion off. The session stays on the lead's model (the daemon keeps
    /// it); nothing when the session is not in Fusion.
    pub fn fusion_off_actions(&self) -> Vec<crate::action::Action> {
        if self.fusion_pick().is_none() {
            return vec![];
        }
        vec![set_fusion_action(None)]
    }

    /// Drop a `SetFusion` still waiting for an attach that failed: the next
    /// attach may name another model, and Fusion must not leak onto it.
    pub(crate) fn discard_queued_fusion(&mut self) {
        self.pending_requests
            .retain(|request| !matches!(request, Request::SetFusion { .. }));
    }
}

/// The request that turns Fusion on with `choice`, or off for `None`.
pub fn set_fusion_action(fusion: Option<FusionChoice>) -> crate::action::Action {
    crate::action::Action::Send(Request::SetFusion { fusion })
}

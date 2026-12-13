//! Devin Fusion: one lead model that plans and reviews, one persistent
//! sidekick that does the legwork. The wire shapes of the selection.
//!
//! The Devin catalog's own composite `fusion-*` uids are hidden; the model list
//! carries one virtual [`FUSION_MODEL_ID`] entry instead, and the user picks the
//! two halves separately. A session in Fusion mode runs its main agent on the
//! lead's route (so context window, effort ladder and pricing are the lead's
//! own) and keeps [`FusionPick`] in `SessionMeta.fusion`.

use serde::{Deserialize, Serialize};

use crate::model::ModelRoute;

/// Model id of the virtual Fusion entry in a Devin catalog.
pub const FUSION_MODEL_ID: &str = "fusion";

/// Name of the session's sidekick agent. Reserved: the daemon refuses another
/// subagent under this name while Fusion is on, so a card with it is the sidekick.
pub const SIDEKICK_NAME: &str = "sidekick";

/// Whether `route` is the virtual Fusion entry rather than a real model.
pub fn is_fusion_route(route: &ModelRoute) -> bool {
    route.model == FUSION_MODEL_ID
}

/// Selection failures are rendered in the receiving client's language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FusionRefusal {
    Zdr,
    UnsupportedProvider { provider: String },
    NoLead { provider: String },
    MixedProviders { route: ModelRoute, provider: String },
    Recursive,
    Restricted { route: ModelRoute },
}

/// The resolved pair of a Fusion session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FusionPick {
    /// Plans, delegates narrow subtasks, reviews; the session's own model.
    pub lead: ModelRoute,
    /// The one persistent subagent: explores, implements, runs tests.
    pub sidekick: ModelRoute,
}

impl FusionPick {
    /// `lead · sidekick`, the provider prefix dropped when both halves share one
    /// (Fusion is Devin only, so in practice always).
    pub fn short_label(&self) -> String {
        if self.lead.provider == self.sidekick.provider {
            format!("{} · {}", self.lead.model, self.sidekick.model)
        } else {
            format!("{} · {}", self.lead, self.sidekick)
        }
    }
}

/// What a client asks for: either half may be left to the daemon, which picks
/// the lead from the frontier tier and the sidekick from `[roles].sidekick`,
/// both on one provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FusionChoice {
    /// The Devin provider whose catalog both halves come from; implied by either
    /// half's route, else by the session's current model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<ModelRoute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidekick: Option<ModelRoute>,
}

#[cfg(test)]
#[path = "fusion_tests.rs"]
mod fusion_tests;

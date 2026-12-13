//! What a fresh session starts on: the model, effort and permission mode the user
//! was last using, not the config defaults (those are for the very first session).

use std::path::PathBuf;

use pled_harness_types::{Attach, FusionChoice, ModelRoute, SessionMeta};

use super::ClientState;
use super::transcript::TranscriptRender;

/// A new session in `cwd` that continues from `current` (the session the user is in), else
/// from the remembered `prefs` (`prefs.toml`: the last model, effort and mode any session
/// changed to). What neither knows stays `None`, so the daemon falls back to the config
/// defaults — the first session ever.
///
/// An explicit `model` wins; the effort of another model's session is not carried over,
/// since that model may not offer it.
pub fn inherited_attach(
    current: Option<&SessionMeta>,
    prefs: impl FnOnce() -> pled_harness_config::Prefs,
    cwd: PathBuf,
    model: Option<ModelRoute>,
) -> Attach {
    let (last_model, effort, mode) = match current {
        Some(meta) => (Some(meta.model.clone()), Some(meta.effort), Some(meta.mode)),
        None => {
            let prefs = prefs();
            let route = prefs.model.as_deref().and_then(ModelRoute::parse_lossy);
            (route, prefs.effort, prefs.mode)
        }
    };
    let same_model = model
        .as_ref()
        .is_none_or(|asked| Some(asked) == last_model.as_ref());
    Attach::New {
        cwd,
        model: model.or(last_model),
        effort: effort.filter(|_| same_model),
        mode,
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// [`inherited_attach`] for this client: the attached session, else `prefs.toml`
    /// (read only when no session is attached).
    pub fn new_session_attach(&self, cwd: PathBuf, model: Option<ModelRoute>) -> Attach {
        inherited_attach(
            self.meta.as_ref(),
            || pled_harness_config::load_prefs(&self.paths),
            cwd,
            model,
        )
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// The request that puts a session started by [`Self::new_session_attach`] into the same
    /// Fusion pair as this one. It rides the pending queue and goes out once the new session
    /// exists, as the model does for onboarding. Nothing when this session is not in Fusion, or
    /// when the new session asks for a model other than the lead (Fusion must not leak onto
    /// it). Compute it before the attach: leaving the session drops its meta.
    pub fn new_session_fusion(&self, model: Option<&ModelRoute>) -> Option<crate::action::Action> {
        let pick = self.fusion_pick()?;
        if model.is_some_and(|asked| *asked != pick.lead) {
            return None;
        }
        Some(super::fusion::set_fusion_action(Some(FusionChoice {
            provider: Some(pick.lead.provider.clone()),
            lead: Some(pick.lead.clone()),
            sidekick: Some(pick.sidekick.clone()),
        })))
    }
}

#[cfg(test)]
#[path = "new_session_tests.rs"]
mod new_session_tests;

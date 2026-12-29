//! What a fresh session starts on: the model, effort and permission mode the user
//! was last using, not the config defaults (those are for the very first session).

use std::path::{Path, PathBuf};

use pled_harness_types::{
    Attach, FusionChoice, ModelRoute, NewSessionDir, NewSessionModel, SessionMeta,
};

use super::ClientState;
use super::transcript::TranscriptRender;

/// A new session in `cwd` that continues from `current` (the session the user is in), else
/// from the remembered `prefs` (`prefs.toml`: the last model, effort and mode any session
/// changed to). What neither knows stays `None`, so the daemon falls back to the config
/// defaults — the first session ever.
///
/// An explicit `model` wins; the effort of another model's session is not carried over,
/// since that model may not offer it.
pub fn resolve_new_session_attach(
    policy: NewSessionModel,
    custom_model: Option<&str>,
    current: Option<&SessionMeta>,
    prefs: impl FnOnce() -> pled_harness_config::Prefs,
    cwd: PathBuf,
    model: Option<ModelRoute>,
) -> Attach {
    let (last_model, last_effort, mode) = match current {
        Some(meta) => (Some(meta.model.clone()), Some(meta.effort), Some(meta.mode)),
        None => {
            let prefs = prefs();
            let route = prefs.model.as_deref().and_then(ModelRoute::parse_lossy);
            (route, prefs.effort, prefs.mode)
        }
    };
    if let Some(explicit) = model {
        let same_model = Some(&explicit) == last_model.as_ref();
        return Attach::New {
            cwd,
            model: Some(explicit),
            effort: last_effort.filter(|_| same_model),
            mode,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        };
    }
    let (resolved_model, resolved_effort) = match policy {
        NewSessionModel::Last => (last_model, last_effort),
        NewSessionModel::Default => (None, None),
        NewSessionModel::Custom => match custom_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(ModelRoute::parse_lossy)
        {
            Some(custom) => {
                let same_model = Some(&custom) == last_model.as_ref();
                (Some(custom), last_effort.filter(|_| same_model))
            }
            None => (last_model, last_effort),
        },
    };
    Attach::New {
        cwd,
        model: resolved_model,
        effort: resolved_effort,
        mode,
        profile: None,
        max_turns: None,
        max_budget_usd: None,
    }
}

pub fn inherited_attach(
    current: Option<&SessionMeta>,
    prefs: impl FnOnce() -> pled_harness_config::Prefs,
    cwd: PathBuf,
    model: Option<ModelRoute>,
) -> Attach {
    resolve_new_session_attach(NewSessionModel::Last, None, current, prefs, cwd, model)
}

/// Resolves the directory a new session should start in when no folder was explicitly picked.
pub fn resolve_new_session_cwd(
    policy: NewSessionDir,
    custom_dir: Option<&str>,
    last_dir: &Path,
    launch_dir: &Path,
    home_dir: Option<&Path>,
) -> PathBuf {
    let fallback_home = || {
        home_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| launch_dir.to_path_buf())
    };
    match policy {
        NewSessionDir::Home => fallback_home(),
        NewSessionDir::Last => last_dir.to_path_buf(),
        NewSessionDir::Launch => launch_dir.to_path_buf(),
        NewSessionDir::Custom => {
            let Some(raw) = custom_dir.map(str::trim).filter(|s| !s.is_empty()) else {
                return fallback_home();
            };
            if raw == "~" {
                fallback_home()
            } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
                match home_dir {
                    Some(home) => home.join(rest),
                    None => PathBuf::from(raw),
                }
            } else {
                PathBuf::from(raw)
            }
        }
    }
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// Default directory for a new session according to `[ui] new_session_dir`.
    pub fn default_new_session_cwd(&self) -> PathBuf {
        let last_dir = self
            .meta
            .as_ref()
            .map(|m| m.cwd.as_path())
            .or_else(|| self.sessions.first().map(|s| s.cwd.as_path()))
            .unwrap_or(self.cwd.as_path());
        resolve_new_session_cwd(
            self.config.ui.new_session_dir,
            self.config.ui.new_session_custom_dir.as_deref(),
            last_dir,
            &self.launch_cwd,
            std::env::home_dir().as_deref(),
        )
    }

    /// [`inherited_attach`] for this client: the attached session, else `prefs.toml`
    /// (read only when no session is attached).
    pub fn new_session_attach(&self, cwd: PathBuf, model: Option<ModelRoute>) -> Attach {
        resolve_new_session_attach(
            self.config.ui.new_session_model,
            self.config.ui.new_session_custom_model.as_deref(),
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
        if model.is_none() && self.config.ui.new_session_model != NewSessionModel::Last {
            return None;
        }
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

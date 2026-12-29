//! First run without a model, and the config report shown on attach.
//!
//! Onboarding: the daemon refuses to open a new session while nothing names a
//! model (`Reply::NoModel`, `ClientError::NoModel`). Instead of exiting, the GUI
//! stays up without a session and opens the model picker in sign-in mode; the
//! model picked there (after a sign-in, when needed) retries the refused attach
//! with that model, and becomes the default for the next start.

use pled_harness_i18n::t;
use pled_harness_types::{Attach, Effort, ModelRoute, ToastLevel};

use super::transcript::TranscriptRender;
use super::{ClientState, Connection, PrefsDelta};

#[cfg(test)]
#[path = "onboarding_tests.rs"]
mod onboarding_tests;

/// Body lines a config notice lists; the rest is counted.
const CONFIG_NOTICE_MAX_LINES: usize = 8;
/// Chars of a config load error a notice repeats.
const CONFIG_ERROR_MAX_CHARS: usize = 600;

/// Whether an attach failed only because no model is configured.
pub fn is_no_model(error: &pled_harness_client::ClientError) -> bool {
    matches!(error, pled_harness_client::ClientError::NoModel)
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// The daemon refused `attach` for want of a model: drop the attach, keep
    /// the connection (it is fine — only the session is missing), and say what
    /// to do once. The frontend opens its model/sign-in picker right after.
    pub fn begin_onboarding(&mut self, attach: Attach, reopen_hint: Option<&str>) {
        self.drop_pending_attach();
        self.discard_queued_fusion();
        self.connection = Connection::Connected;
        if self.onboarding.replace(attach).is_none() {
            let msg = match reopen_hint {
                Some(key) => t!("app-onboarding-no-model-key", key = key),
                None => t!("app-onboarding-no-model"),
            };
            self.push_notice_with_level(ToastLevel::Warn, msg);
        }
    }

    /// While onboarding: the refused attach again, now naming `route` (and
    /// `effort` when the picker changed it). `None` when not onboarding.
    pub fn onboarding_attach(&self, route: &ModelRoute, effort: Option<Effort>) -> Option<Attach> {
        match self.onboarding.as_ref()? {
            Attach::New {
                cwd,
                effort: asked,
                mode,
                profile,
                max_turns,
                max_budget_usd,
                ..
            } => Some(Attach::New {
                cwd: cwd.clone(),
                model: Some(route.clone()),
                effort: effort.or(*asked),
                mode: *mode,
                profile: *profile,
                max_turns: *max_turns,
                max_budget_usd: *max_budget_usd,
            }),
            Attach::Latest { cwd } => Some(Attach::New {
                cwd: cwd.clone(),
                model: Some(route.clone()),
                effort,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            }),
            // A resumed session carries its own model; it never lands here.
            Attach::Resume { .. } => None,
        }
    }

    /// An attach landed: onboarding is over, and the model it opened with is
    /// the default from now on — nothing else would record it, since the
    /// session never switched models.
    pub fn finish_onboarding(&mut self) {
        if self.onboarding.take().is_none() {
            return;
        }
        let Some(model) = self.meta.as_ref().map(|meta| meta.model.to_string()) else {
            return;
        };
        self.push_recent_model(&model);
        self.pending_prefs.merge(PrefsDelta {
            model: Some(model),
            recent_models: Some(self.recent_models.clone()),
            ..PrefsDelta::default()
        });
    }

    /// The config check an attach asked for came back: show it as one warning
    /// notice, unless it is the notice already shown.
    pub fn show_config_notice(&mut self, check: ConfigCheck) {
        let previous = std::mem::replace(&mut self.config_notice_shown, check);
        if let Some(text) = config_check_notice(&self.config_notice_shown)
            && config_check_notice(&previous).as_ref() != Some(&text)
        {
            self.push_notice_with_level(ToastLevel::Warn, text);
        }
    }
}

/// A blocking check may finish under a different language than the one the
/// client will use for its notice or a later first-run banner.
pub type ConfigCheck = Result<pled_harness_config::ConfigReport, pled_harness_config::ConfigError>;

pub fn config_check_notice(check: &ConfigCheck) -> Option<String> {
    match check {
        Ok(report) => config_notice(report),
        Err(err) => {
            // A parse error quotes the offending line; the notice keeps a head.
            let err: String = err
                .to_string()
                .chars()
                .take(CONFIG_ERROR_MAX_CHARS)
                .collect();
            Some(t!("app-onboarding-config-load-failed", error = err))
        }
    }
}

/// `config: 2 issues · ignored or repaired` then one `key: message` line per
/// issue, at most [`CONFIG_NOTICE_MAX_LINES`]; `None` for a clean report.
pub fn config_notice(report: &pled_harness_config::ConfigReport) -> Option<String> {
    if report.is_empty() {
        return None;
    }
    let count = report.len();
    let mut text = t!("app-onboarding-config-issues", count = count);
    for issue in report.issues.iter().take(CONFIG_NOTICE_MAX_LINES) {
        text.push('\n');
        text.push_str(&issue.to_string());
    }
    let more = count.saturating_sub(CONFIG_NOTICE_MAX_LINES.min(report.issues.len()));
    if more > 0 {
        text.push('\n');
        text.push_str(&t!("app-onboarding-config-more", count = more));
    }
    Some(text)
}

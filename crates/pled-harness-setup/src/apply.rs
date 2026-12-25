//! Applying a bundle: API keys through the running daemon (`Request::SetApiKey`,
//! which validates, stores and rebuilds the provider), the default route/effort into
//! `prefs.toml`, UI settings into `config.toml` via the registry write path. Every
//! item is reported as applied, skipped or failed; one failure does not stop the rest.

use std::fmt::Write as _;

use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{AuthState, Reply, Request};

use crate::bundle::{
    Bundle, Defaults, ModelsPolicy, ProviderExtra, ProviderKey, UiPrefs, on_off, shareable_provider,
};

#[cfg(test)]
#[path = "apply_tests.rs"]
mod apply_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Skipped,
    Failed,
}

impl Outcome {
    fn label(self) -> String {
        match self {
            Self::Applied => t!("cli-setup-outcome-applied"),
            Self::Skipped => t!("cli-setup-outcome-skipped"),
            Self::Failed => t!("cli-setup-outcome-failed"),
        }
    }
}

/// One line of the apply report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemReport {
    pub item: String,
    pub outcome: Outcome,
    pub detail: String,
}

impl ItemReport {
    fn new(item: impl Into<String>, outcome: Outcome, detail: impl Into<String>) -> Self {
        Self {
            item: item.into(),
            outcome,
            detail: detail.into(),
        }
    }
}

/// Answers to the conflict prompts before applying a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplyChoices {
    pub replace_model: bool,
    pub replace_allowlist: bool,
}

impl Default for ApplyChoices {
    fn default() -> Self {
        Self {
            replace_model: true,
            replace_allowlist: true,
        }
    }
}

/// The receiver's current default route when `bundle` would replace it with a
/// different one — the case that needs a "replace?" answer first.
pub fn model_conflict<'a>(bundle: &Bundle, current: Option<&'a str>) -> Option<&'a str> {
    let new = bundle.defaults.as_ref()?.model.as_deref()?;
    current.filter(|current| *current != new)
}

/// The receiver's current non-empty allowlist when `bundle` would replace it with a
/// different one — the case that needs a "replace?" answer first.
pub fn allowlist_conflict<'a>(bundle: &Bundle, current: &'a [String]) -> Option<&'a [String]> {
    let new = bundle.models.as_ref().filter(|m| !m.is_empty())?;
    (!current.is_empty() && current != new.allowed.as_slice()).then_some(current)
}

/// Apply `bundle`. `send` delivers a request to the daemon; `choices` carries the
/// answers to [`model_conflict`] and [`allowlist_conflict`].
pub async fn apply<F, Fut>(
    bundle: &Bundle,
    paths: &Paths,
    choices: ApplyChoices,
    mut send: F,
) -> Vec<ItemReport>
where
    F: FnMut(Request) -> Fut,
    Fut: std::future::Future<Output = Result<Reply, String>>,
{
    let mut reports = Vec::new();
    let mut failed: Vec<&str> = Vec::new();
    for entry in &bundle.providers {
        let report = apply_key(entry, &mut send).await;
        if report.outcome == Outcome::Failed {
            failed.push(&entry.id);
        }
        reports.push(report);
    }
    if let Some(models) = &bundle.models {
        reports.extend(apply_models(paths, models, choices.replace_allowlist));
    }
    if let Some(defaults) = &bundle.defaults {
        reports.extend(apply_defaults(
            paths,
            defaults,
            choices.replace_model,
            &failed,
        ));
    }
    if let Some(ui) = &bundle.ui {
        reports.extend(apply_ui(paths, ui));
    }
    reports
}

/// Store one key (or Devin account) as a new active account of its provider (an
/// account already holding the same credential is reused rather than duplicated).
async fn apply_key<F, Fut>(entry: &ProviderKey, send: &mut F) -> ItemReport
where
    F: FnMut(Request) -> Fut,
    Fut: std::future::Future<Output = Result<Reply, String>>,
{
    let name = shareable_provider(&entry.id).map_or(entry.id.as_str(), |p| p.display_name);
    let request = Request::SetApiKey {
        provider: entry.id.clone(),
        key: entry.api_key.clone(),
        new_account: true,
        extra: entry
            .extra
            .as_ref()
            .map(ProviderExtra::to_map)
            .unwrap_or_default(),
    };
    let (outcome, detail) = match send(request).await {
        Ok(Reply::AuthStatus { providers }) => {
            let info = providers.into_iter().find(|p| p.id == entry.id);
            let active = info.as_ref().and_then(|p| p.active.clone());
            let warning = info.and_then(|p| match p.state {
                AuthState::NeedsAttention { reason } => Some(reason),
                AuthState::Configured | AuthState::NotConfigured => None,
            });
            let detail = match (active, warning) {
                (Some(label), Some(reason)) => {
                    t!(
                        "cli-setup-detail-active-account-reason",
                        label = label,
                        reason = reason
                    )
                }
                (None, Some(reason)) => reason,
                (Some(label), None) => t!("cli-setup-detail-active-account", label = label),
                (None, None) => t!("cli-setup-detail-stored"),
            };
            (Outcome::Applied, detail)
        }
        Ok(Reply::Error { message }) => (Outcome::Failed, message),
        Ok(_) => (Outcome::Failed, t!("cli-setup-detail-unexpected-reply")),
        Err(message) => (Outcome::Failed, message),
    };
    // The daemon redacts keys in its errors; a report never relies on that alone.
    let detail = detail.replace(&entry.api_key, "[redacted]");
    let item = if entry.id == "devin" {
        t!("cli-setup-item-devin-account")
    } else {
        t!("cli-setup-item-api-key", name = name)
    };
    ItemReport::new(item, outcome, detail)
}

fn apply_models(paths: &Paths, models: &ModelsPolicy, replace_allowlist: bool) -> Vec<ItemReport> {
    if models.is_empty() {
        return Vec::new();
    }
    if !replace_allowlist {
        return vec![ItemReport::new(
            t!("cli-setup-item-allowed-models"),
            Outcome::Skipped,
            t!("cli-setup-detail-kept-allowlist"),
        )];
    }
    let array = toml::Value::Array(
        models
            .allowed
            .iter()
            .cloned()
            .map(toml::Value::String)
            .collect(),
    );
    let shown = models.allowed.join(", ");
    vec![
        match pled_harness_config::update_config_value(paths, "provider.allowed_models", array) {
            Ok(()) => ItemReport::new(t!("cli-setup-item-allowed-models"), Outcome::Applied, shown),
            Err(e) => ItemReport::new(
                t!("cli-setup-item-allowed-models"),
                Outcome::Failed,
                e.to_string(),
            ),
        },
    ]
}

/// Route and effort are one choice: declining the route keeps the current effort too.
fn apply_defaults(
    paths: &Paths,
    defaults: &Defaults,
    replace_model: bool,
    failed_providers: &[&str],
) -> Vec<ItemReport> {
    let mut reports = Vec::new();
    let mut model = None;
    let mut keep_effort = false;
    if let Some(route) = &defaults.model {
        let provider = route.split_once('/').map_or(route.as_str(), |(p, _)| p);
        if failed_providers.contains(&provider) {
            reports.push(ItemReport::new(
                t!("cli-setup-item-default-model"),
                Outcome::Skipped,
                t!("cli-setup-detail-key-not-stored", route = route),
            ));
            keep_effort = true;
        } else if !replace_model {
            reports.push(ItemReport::new(
                t!("cli-setup-item-default-model"),
                Outcome::Skipped,
                t!("cli-setup-detail-kept-default"),
            ));
            keep_effort = true;
        } else {
            model = Some(route.clone());
        }
    }
    let effort = match defaults.effort {
        Some(_) if keep_effort => {
            reports.push(ItemReport::new(
                t!("cli-setup-item-default-effort"),
                Outcome::Skipped,
                t!("cli-setup-detail-kept-effort"),
            ));
            None
        }
        effort => effort,
    };
    if model.is_none() && effort.is_none() {
        return reports;
    }

    let mut prefs = pled_harness_config::load_prefs(paths);
    if let Some(route) = &model {
        prefs.model = Some(route.clone());
    }
    if let Some(effort) = effort {
        prefs.effort = Some(effort);
    }
    let saved = pled_harness_config::save_prefs(paths, &prefs).map_err(|e| e.to_string());
    let changes = [
        model.map(|route| (t!("cli-setup-item-default-model"), route)),
        effort.map(|effort| (t!("cli-setup-item-default-effort"), effort.to_string())),
    ];
    for (item, value) in changes.into_iter().flatten() {
        reports.push(match &saved {
            Ok(()) => ItemReport::new(item, Outcome::Applied, value),
            Err(e) => ItemReport::new(
                item,
                Outcome::Failed,
                t!("cli-setup-detail-save-prefs-failed", error = e),
            ),
        });
    }
    reports
}

fn apply_ui(paths: &Paths, ui: &UiPrefs) -> Vec<ItemReport> {
    let mut items: Vec<(String, &str, toml::Value, String)> = Vec::new();
    if let Some(theme) = &ui.theme {
        items.push((
            t!("cli-setup-item-theme"),
            "gui.theme",
            toml::Value::String(theme.clone()),
            theme.clone(),
        ));
    }
    if let Some(on) = ui.show_thinking {
        items.push((
            t!("cli-setup-item-show-thinking"),
            "ui.show_thinking",
            toml::Value::Boolean(on),
            on_off(on).to_owned(),
        ));
    }
    if let Some(on) = ui.beginner_mode {
        items.push((
            t!("cli-setup-item-beginner-mode"),
            "ui.beginner_mode",
            toml::Value::Boolean(on),
            on_off(on).to_owned(),
        ));
    }
    items
        .into_iter()
        .map(|(item, key, value, shown)| {
            match pled_harness_config::update_config_value(paths, key, value) {
                Ok(()) => ItemReport::new(item, Outcome::Applied, shown),
                Err(e) => ItemReport::new(item, Outcome::Failed, e.to_string()),
            }
        })
        .collect()
}

/// The per-item report printed after applying.
pub fn render_report(reports: &[ItemReport]) -> String {
    let mut out = String::new();
    for report in reports {
        let _ = writeln!(
            out,
            "  {:<8} {}: {}",
            report.outcome.label(),
            report.item,
            report.detail
        );
    }
    out
}

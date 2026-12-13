//! Provider/model pins saved independently of credentials and endpoint configuration.

use pled_harness_config::{ConfigError, Paths};
use pled_harness_i18n::t;
use pled_harness_types::{Config, ModelRoute, ModelTier};

use super::provider_auth_logic::CustomProviderDraft;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderOverridesDraft {
    pub provider: String,
    pub model: String,
    pub zdr: Option<bool>,
    pub tier: Option<ModelTier>,
    pub model_zdr: Option<bool>,
}

impl ProviderOverridesDraft {
    pub fn from_config(provider: &str, model: &str, config: &Config) -> Self {
        let entry = config.providers.get(provider);
        let pin = entry.and_then(|p| p.models.iter().find(|m| m.id == model));
        Self {
            provider: provider.to_owned(),
            model: model.to_owned(),
            zdr: entry.and_then(|p| p.zdr),
            tier: pin.and_then(|m| m.tier),
            model_zdr: pin.and_then(|m| m.zdr),
        }
    }
}

pub(crate) fn save_provider_overrides(
    paths: &Paths,
    draft: &ProviderOverridesDraft,
) -> Result<Config, ConfigError> {
    let model =
        (!draft.model.is_empty()).then_some((draft.model.as_str(), draft.tier, draft.model_zdr));
    pled_harness_config::update_provider_overrides(paths, &draft.provider, draft.zdr, model)?;
    pled_harness_config::load(paths)
}

pub(crate) fn save_custom_provider_config(
    paths: &Paths,
    draft: &CustomProviderDraft,
    is_new: bool,
) -> Result<Config, String> {
    let current = pled_harness_config::load(paths)
        .map_err(|err| t!("shell-auth-error-config-write", error = err.to_string()))?;
    if is_new && current.providers.contains_key(&draft.id) {
        return Err(t!("settings-provider-error-existing-id"));
    }
    pled_harness_config::update_custom_provider(
        paths,
        &draft.id,
        &draft.base_url,
        draft.default_model.as_deref(),
        is_new,
    )
    .and_then(|()| pled_harness_config::load(paths))
    .map_err(|err| t!("shell-auth-error-config-write", error = err.to_string()))
}

pub(super) fn model_suggestions<'a>(
    config: &'a Config,
    live: &'a [ModelRoute],
    provider: &str,
    query: &str,
) -> Vec<&'a str> {
    let configured = config
        .providers
        .get(provider)
        .into_iter()
        .flat_map(|p| p.models.iter().map(|m| m.id.as_str()));
    let mut ids: Vec<_> = configured
        .chain(
            live.iter()
                .filter(|route| route.provider == provider)
                .map(|route| route.model.as_str()),
        )
        .filter(|id| id.contains(query))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids.truncate(8);
    ids
}

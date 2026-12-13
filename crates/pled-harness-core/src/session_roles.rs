//! Helper roles on model tiers, and the ZDR test that joins the user's flags with
//! what the catalogs say.
//!
//! An explicit model for a role (`context.compaction_model`, `session.title_model`,
//! a spawn's `model`) is always used as configured. Without one, the role's tier
//! (`[roles]`) is looked up among the models of the provider the session is on:
//! the same credentials, the same privacy terms, no surprise bill elsewhere.

use std::sync::Arc;

use pled_harness_provider::{Provider, ProviderError};
use pled_harness_types::{ModelInfo, ModelRoute, RoleTier};

use crate::session::Session;

#[cfg(test)]
#[path = "session_roles_tests.rs"]
mod session_roles_tests;

impl Session {
    /// Whether `key` (`provider/model`) may carry content under session ZDR.
    /// This is a route key, not picker input: never redirect a missing provider
    /// to the default one. The registry, unlike the session config, reloads.
    pub fn route_zdr_capable(&self, key: &str) -> bool {
        ModelRoute::parse_lossy(key).is_some_and(|route| {
            self.model_flags(key)
                .allows_zdr(self.providers.route_zdr(&route), self.providers.zdr_only())
        })
    }

    /// Resolve a request carrying session content. A fallback is another
    /// route: trust in the requested provider does not transfer to it.
    pub(crate) async fn resolve_model(
        &self,
        route: &ModelRoute,
    ) -> Result<Arc<dyn Provider>, ProviderError> {
        let check = |id: &str| {
            if self.zdr_active() {
                let key = format!("{id}/{}", route.model);
                if !self.route_zdr_capable(&key) {
                    return Err(ProviderError::Config(format!(
                        "zdr_blocked: {key} is not ZDR-capable"
                    )));
                }
            }
            Ok(())
        };
        check(&route.provider)?;
        let provider = self.providers.resolve(route).await?;
        if provider.id() != route.provider {
            check(provider.id())?;
        }
        Ok(provider)
    }

    /// The model that fills `role` on `near`'s provider, `None` when the role stays
    /// on the session's model (tier `session`, nothing of that tier is known, or
    /// nothing of it costs less than `near` where `near` would do). Under session ZDR only a ZDR-capable model qualifies; `accept` adds the
    /// caller's own rules (restricted ids for subagents).
    pub(crate) fn role_route(
        &self,
        role: RoleTier,
        near: &ModelRoute,
        min_window: Option<u32>,
        accept: &dyn Fn(&ModelInfo) -> bool,
    ) -> Option<ModelRoute> {
        let tier = role.tier()?;
        let zdr = self.zdr_active();
        self.providers.role_route(near, tier, min_window, &|model| {
            (!zdr
                || self
                    .model_flags(&model.route.to_string())
                    .allows_zdr(model.privacy.zdr, self.providers.zdr_only()))
                && accept(model)
        })
    }
}

//! Effective zero-data-retention policy for both catalog rows and direct requests.
//! A transport guarantee (or prohibition) is not a user preference. Only ordinary
//! metered APIs take overrides: model pin, then catalog, then provider flag.

use pled_harness_types::{ModelInfo, ProviderDialect};
use serde_json::{Map, Value};

use crate::reference::plan::plan_of;

#[cfg(test)]
#[path = "zdr_tests.rs"]
mod zdr_tests;

/// What the provider entry says about itself.
#[derive(Clone, Copy, Debug)]
pub struct ProviderFacts<'a> {
    pub id: &'a str,
    pub dialect: ProviderDialect,
    pub base_url: &'a str,
    pub manual: Option<bool>,
    pub loop_transport: bool,
    pub zdr_only: bool,
}

/// Classified once per provider when preparing a model list.
#[derive(Clone, Copy)]
pub(crate) enum Policy {
    Fixed(Option<bool>),
    Catalog,
    Api(Option<bool>),
}

impl ProviderFacts<'_> {
    pub(crate) fn policy(&self) -> Policy {
        if self.loop_transport
            || matches!(
                self.dialect,
                ProviderDialect::Codex | ProviderDialect::Devin
            )
            || matches!(
                self.id,
                "claude-sub" | "claude-code" | "antigravity" | "agy" | "devin"
            )
        {
            return Policy::Fixed(Some(false));
        }
        // A builtin id can have a user-supplied endpoint. Don't let an API id
        // disguise a coding-plan URL. Go is a pricing plan but publishes go.zdr.
        let plan = plan_of(self.id, None).or_else(|| {
            if crate::builtin::find_builtin(self.id).is_some_and(|b| b.base_url == self.base_url) {
                return None;
            }
            plan_of("", Some(self.base_url))
        });
        if let Some(plan) = plan {
            return if plan.id == "opencode-go" {
                Policy::Catalog
            } else {
                Policy::Fixed(Some(false))
            };
        }
        let url = reqwest::Url::parse(self.base_url).ok();
        let host = url.as_ref().and_then(reqwest::Url::host_str);
        if matches!(self.id, "ollama" | "lmstudio")
            || matches!(host, Some("localhost" | "127.0.0.1" | "[::1]"))
        {
            return Policy::Fixed(Some(true));
        }
        if self.dialect == ProviderDialect::OpenCodeZen
            || matches!(self.id, "opencode" | "opencode-zen")
            || host == Some("opencode.ai")
        {
            return Policy::Catalog;
        }
        if host == Some("openrouter.ai") {
            return Policy::Fixed(
                (self.zdr_only && self.dialect == ProviderDialect::OpenAiCompatible)
                    .then_some(true),
            );
        }
        Policy::Api(self.manual)
    }
}

impl Policy {
    pub(crate) fn resolve(self, pinned: Option<bool>, catalog: Option<bool>) -> Option<bool> {
        match self {
            Self::Fixed(policy) => policy,
            Self::Catalog => catalog,
            Self::Api(manual) => pinned.or(catalog).or(manual),
        }
    }
}

/// The answer without a model pin or catalog row.
pub fn provider_zdr(facts: &ProviderFacts<'_>) -> Option<bool> {
    facts.policy().resolve(None, None)
}

pub fn apply(info: &mut ModelInfo, facts: &ProviderFacts<'_>, pinned: Option<bool>) {
    info.privacy.zdr = facts.policy().resolve(pinned, info.privacy.zdr);
}

/// Apply last: even an `extra_body` replacing the provider object cannot opt out.
pub fn route_zdr_only(body: &mut Map<String, Value>, base_url: &str, enabled: bool) {
    if !enabled
        || !reqwest::Url::parse(base_url).is_ok_and(|url| url.host_str() == Some("openrouter.ai"))
    {
        return;
    }
    let prefs = body.entry("provider").or_insert(Value::Null);
    if !prefs.is_object() {
        *prefs = Value::Object(Map::new());
    }
    prefs["zdr"] = Value::Bool(true);
}

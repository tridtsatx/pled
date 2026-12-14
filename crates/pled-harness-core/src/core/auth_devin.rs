//! Storing and validating a shared Devin account credential via `Request::SetApiKey`.
//!
//! Devin credentials in `auth.json` are `kind = "oauth"` accounts whose `access`
//! is a Windsurf API key / `devin-session-token$…` string plus non-secret endpoint
//! URLs (`api_server_url`, `devin_webapp_host`, `devin_api_url`). Validation probes
//! `list_models()`, treating 401/unauthenticated as rejected and region blocks or
//! unreachable networks as "stored, but Devin is not reachable from this network
//! — set a proxy".

use std::collections::BTreeMap;

use pled_harness_auth::flows::devin::{DEFAULT_API_SERVER_URL, DEVIN_API_URL, DEVIN_WEBAPP_URL};
use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_provider::ProviderError;
use pled_harness_types::protocol::{AuthState, Event, Reply};
use pled_harness_types::{Config, ProviderConfig, ProviderKind};

use super::Core;

/// Warning attached to `Reply::AuthStatus` (`AuthState::NeedsAttention`) when a
/// Devin credential was stored despite a region block or unreachable network.
pub(crate) const REGION_BLOCK_WARNING: &str =
    "stored, but Devin is not reachable from this network — set a proxy";

const ALLOWED_EXTRA_KEYS: &[&str] = &["api_server_url", "devin_webapp_host", "devin_api_url"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DevinValidation {
    Ok,
    RegionBlocked,
    Rejected(String),
}

pub(crate) fn classify_devin_validation_error(err: &ProviderError) -> DevinValidation {
    match err {
        ProviderError::Auth(msg) => {
            let lower = msg.to_ascii_lowercase();
            if lower.starts_with("401:") || is_explicit_invalid_key(&lower) {
                DevinValidation::Rejected(err.to_string())
            } else if lower.starts_with("403:") || is_region_block_message(&lower) {
                DevinValidation::RegionBlocked
            } else {
                DevinValidation::Rejected(err.to_string())
            }
        }
        ProviderError::Http { status, message } => {
            let lower = message.to_ascii_lowercase();
            match *status {
                401 => DevinValidation::Rejected(err.to_string()),
                451 => DevinValidation::RegionBlocked,
                403 if !is_explicit_invalid_key(&lower) => DevinValidation::RegionBlocked,
                405 | 501 => DevinValidation::Ok,
                _ if is_region_block_message(&lower) => DevinValidation::RegionBlocked,
                _ => DevinValidation::Rejected(err.to_string()),
            }
        }
        ProviderError::RegionBlocked { .. }
        | ProviderError::NoResponse { .. }
        | ProviderError::Transport(_)
        | ProviderError::IdleTimeout(_) => DevinValidation::RegionBlocked,
        ProviderError::RateLimited(_)
        | ProviderError::UsageLimit { .. }
        | ProviderError::Config(_)
        | ProviderError::ContentPolicy(_)
        | ProviderError::ContextLength(_)
        | ProviderError::Rejected(_)
        | ProviderError::Malformed(_)
        | ProviderError::Cancelled => DevinValidation::Rejected(err.to_string()),
    }
}

fn is_explicit_invalid_key(lower: &str) -> bool {
    lower.contains("invalid api key")
        || lower.contains("invalid token")
        || lower.contains("invalid session")
        || lower.contains("unauthenticated")
        || lower.contains("unauthorized")
}

fn is_region_block_message(lower: &str) -> bool {
    lower.contains("region")
        || lower.contains("country")
        || lower.contains("geo")
        || lower.contains("territory")
        || lower.contains("sanction")
        || lower.contains("jurisdiction")
        || lower.contains("cloudflare")
        || lower.contains("not available in")
        || lower.contains("unsupported location")
        || lower.contains("blocked in your")
}

fn validate_url(field: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("invalid Devin {field}: empty or contains spaces"));
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| format!("invalid Devin {field}: must start with https:// or http://"))?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') {
        return Err(format!("invalid Devin {field}: missing or invalid host"));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn build_devin_account(
    store: &AuthStore,
    key: &str,
    extra: &BTreeMap<String, String>,
    pcfg_base_url: &str,
    new_account: bool,
) -> Result<Account, String> {
    for k in extra.keys() {
        if !ALLOWED_EXTRA_KEYS.contains(&k.as_str()) {
            return Err(format!("unknown Devin credential extra field '{k}'"));
        }
    }

    let default_server = if !pcfg_base_url.trim().is_empty() {
        pcfg_base_url.trim()
    } else {
        DEFAULT_API_SERVER_URL
    };
    let mut json_extra = serde_json::Map::new();
    for (field, default_url) in [
        ("api_server_url", default_server),
        ("devin_webapp_host", DEVIN_WEBAPP_URL),
        ("devin_api_url", DEVIN_API_URL),
    ] {
        let raw = extra
            .get(field)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_url);
        let url = validate_url(field, raw)?;
        json_extra.insert(field.to_owned(), serde_json::Value::String(url));
    }

    let label = if new_account {
        store.label_for_new_numbered("devin", "devin", "oauth", key)
    } else {
        "devin-1".to_owned()
    };

    Ok(Account {
        label,
        kind: "oauth".to_owned(),
        access: key.to_owned(),
        refresh: None,
        expires_at: None,
        email: None,
        extra: json_extra,
    })
}

fn provider_config_for_devin(
    current_cfg: &Config,
    disk_cfg: Option<&Config>,
    extra: &BTreeMap<String, String>,
) -> (ProviderConfig, bool) {
    if let Some(disk) = disk_cfg
        && let Some(disk_pcfg) = disk.providers.get("devin")
    {
        let changed = current_cfg.providers.get("devin") != Some(disk_pcfg);
        return (disk_pcfg.clone(), changed);
    }
    if let Some(mem_pcfg) = current_cfg.providers.get("devin") {
        return (mem_pcfg.clone(), false);
    }
    let base_url = extra
        .get("api_server_url")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_API_SERVER_URL.to_owned());
    (
        ProviderConfig {
            kind: ProviderKind::Devin,
            base_url,
            catalog: true,
            ..ProviderConfig::default()
        },
        false,
    )
}

impl Core {
    /// Validate (tolerating region blocks/unreachable networks), store as a proper
    /// Devin `oauth` account (`devin-N`, active), rebuild the provider and reply
    /// with `Reply::AuthStatus`.
    pub(super) async fn handle_set_devin_credential(
        &self,
        trimmed_key: &str,
        new_account: bool,
        extra: BTreeMap<String, String>,
        current_cfg: &Config,
        disk_cfg: Option<Config>,
    ) -> Reply {
        let (pcfg, reload_from_disk) =
            provider_config_for_devin(current_cfg, disk_cfg.as_ref(), &extra);

        let mut store = self.load_auth_store();
        let account =
            match build_devin_account(&store, trimmed_key, &extra, &pcfg.base_url, new_account) {
                Ok(acc) => acc,
                Err(message) => return Reply::Error { message },
            };

        let mut region_blocked = false;
        if let Err(err) = self
            .providers()
            .validate_account("devin", &pcfg, &account)
            .await
        {
            match classify_devin_validation_error(&err) {
                DevinValidation::Ok => {}
                DevinValidation::RegionBlocked => {
                    log::warn!(
                        "Devin credential validation hit region block / network error: {err}"
                    );
                    region_blocked = true;
                }
                DevinValidation::Rejected(msg) => {
                    let safe_msg = msg.replace(trimmed_key, "[redacted]");
                    return Reply::Error {
                        message: format!("Devin credential validation failed: {safe_msg}"),
                    };
                }
            }
        }

        let label = account.label.clone();
        store.upsert("devin", account);
        if let Err(e) = store.set_active("devin", &label) {
            return Reply::Error {
                message: format!("failed to activate account '{label}': {e}"),
            };
        }
        if let Err(e) = store.save() {
            return Reply::Error {
                message: format!("failed to save credentials: {e}"),
            };
        }

        if reload_from_disk && let Some(next_cfg) = disk_cfg {
            let api_keys: BTreeMap<String, Option<String>> = next_cfg
                .providers
                .iter()
                .map(|(id, cfg)| (id.clone(), pled_harness_config::resolve_api_key(cfg)))
                .collect();
            if let Err(e) = self.reload_config(next_cfg, &api_keys) {
                log::warn!("failed to reload config after storing Devin credential: {e}");
            }
        }

        self.refresh_secrets(&self.config(), &store);
        if let Err(e) = self
            .providers()
            .rebuild_provider_from_store("devin", &store)
        {
            return Reply::Error {
                message: format!("failed to rebuild provider 'devin': {e}"),
            };
        }
        if !region_blocked {
            self.announce_catalog("devin");
        }

        let cfg_providers = &self.config().providers;
        if let Some(info) = crate::auth::get_provider_auth_info(&store, cfg_providers, "devin") {
            self.emit_global(Event::AuthUpdated(info));
        }

        let transports = self.cached_transport_statuses();
        let mut providers =
            crate::auth::build_auth_status_with_transports(&store, cfg_providers, &transports);
        if region_blocked && let Some(info) = providers.iter_mut().find(|p| p.id == "devin") {
            info.state = AuthState::NeedsAttention {
                reason: REGION_BLOCK_WARNING.to_owned(),
            };
        }
        Reply::AuthStatus { providers }
    }
}

#[cfg(test)]
#[path = "auth_devin_tests.rs"]
mod auth_devin_tests;

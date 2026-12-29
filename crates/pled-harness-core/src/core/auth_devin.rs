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

#[cfg(test)]
fn validate_url(field: &str, raw: &str) -> Result<String, String> {
    validate_url_inner(field, raw, false)
}

fn validate_url_inner(field: &str, raw: &str, allow_loopback_http: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        || trimmed.contains('\\')
    {
        return Err(format!("invalid Devin {field}: empty or contains spaces"));
    }
    let (is_http, rest) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (false, rest)
    } else if allow_loopback_http && let Some(rest) = trimmed.strip_prefix("http://") {
        (true, rest)
    } else {
        return Err(format!("invalid Devin {field}: must start with https://"));
    };
    if rest.contains(['?', '#']) {
        return Err(format!(
            "invalid Devin {field}: query and fragment are not allowed"
        ));
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(format!("invalid Devin {field}: missing or invalid host"));
    }
    let host = parse_https_host(authority)
        .ok_or_else(|| format!("invalid Devin {field}: malformed host or port"))?;
    let loopback_ok = is_http
        && allow_loopback_http
        && host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !loopback_ok && is_disallowed_ssrf_host(host) {
        return Err(format!(
            "invalid Devin {field}: loopback, private, link-local, or metadata hosts are not allowed"
        ));
    }
    Ok(trimmed.to_owned())
}

fn parse_https_host(authority: &str) -> Option<&str> {
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (inner, tail) = bracketed.split_once(']')?;
        if let Some(port) = tail.strip_prefix(':') {
            valid_port(port).then_some(())?;
        } else if !tail.is_empty() {
            return None;
        }
        inner.parse::<std::net::Ipv6Addr>().ok()?;
        Some(inner)
    } else {
        if authority.contains(['[', ']']) {
            return None;
        }
        let host = match authority.rsplit_once(':') {
            Some((host, port)) => {
                valid_port(port).then_some(())?;
                host
            }
            None => authority,
        };
        if host.is_empty()
            || host.contains(':')
            || host.starts_with('.')
            || host.contains("..")
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        {
            return None;
        }
        Some(host)
    }
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn is_disallowed_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_this_network = octets[0] == 0;
    let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
    let is_benchmark = octets[0] == 198 && matches!(octets[1], 18 | 19);
    let is_doc = (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
        || (octets[0] == 198 && octets[1] == 51 && octets[2] == 100)
        || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113);
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || is_this_network
        || is_cgnat
        || is_benchmark
        || is_doc
}

fn is_disallowed_ipv6(ip: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_disallowed_ipv4(v4);
    }
    let segs = ip.segments();
    let is_ula = (segs[0] & 0xfe00) == 0xfc00;
    let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
    let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8;
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_ula
        || is_link_local
        || is_doc
}

fn is_disallowed_ssrf_host(host: &str) -> bool {
    let bare = host.trim_end_matches('.');
    if let Ok(v6) = bare.parse::<std::net::Ipv6Addr>() {
        return is_disallowed_ipv6(v6);
    }
    if let Ok(v4) = bare.parse::<std::net::Ipv4Addr>() {
        return is_disallowed_ipv4(v4);
    }
    // Reject obfuscated numeric IPv4 spellings (decimal, hex, octal, short dotted forms).
    let looks_numeric = bare.split('.').all(|label| {
        !label.is_empty()
            && (label.bytes().all(|b| b.is_ascii_digit())
                || label.starts_with("0x")
                || label.starts_with("0X"))
    });
    if looks_numeric {
        return true;
    }
    let lower = bare.to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower == "metadata.google.internal"
        || lower == "metadata.internal"
        || lower.ends_with(".internal")
}

#[cfg(test)]
pub(crate) fn build_devin_account(
    store: &AuthStore,
    key: &str,
    extra: &BTreeMap<String, String>,
    pcfg_base_url: &str,
    new_account: bool,
) -> Result<Account, String> {
    build_devin_account_inner(store, key, extra, pcfg_base_url, new_account, false)
}

fn build_devin_account_inner(
    store: &AuthStore,
    key: &str,
    extra: &BTreeMap<String, String>,
    pcfg_base_url: &str,
    new_account: bool,
    allow_loopback_http: bool,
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
        let url = validate_url_inner(field, raw, allow_loopback_http)?;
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
        self.handle_set_devin_credential_inner(
            trimmed_key,
            new_account,
            extra,
            current_cfg,
            disk_cfg,
            false,
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn handle_set_devin_credential_allow_loopback_for_test(
        &self,
        trimmed_key: &str,
        new_account: bool,
        extra: BTreeMap<String, String>,
    ) -> Reply {
        let current_cfg = self.config();
        let disk_cfg = pled_harness_config::load(&self.deps.paths).ok();
        self.handle_set_devin_credential_inner(
            trimmed_key,
            new_account,
            extra,
            &current_cfg,
            disk_cfg,
            true,
        )
        .await
    }

    async fn handle_set_devin_credential_inner(
        &self,
        trimmed_key: &str,
        new_account: bool,
        extra: BTreeMap<String, String>,
        current_cfg: &Config,
        disk_cfg: Option<Config>,
        allow_loopback_http: bool,
    ) -> Reply {
        let (pcfg, reload_from_disk) =
            provider_config_for_devin(current_cfg, disk_cfg.as_ref(), &extra);

        let mut store = match self.try_load_auth_store() {
            Ok(store) => store,
            Err(err) => {
                return Reply::Error {
                    message: format!(
                        "{err} (refusing to overwrite corrupt auth file; fix or remove it to recover)"
                    ),
                };
            }
        };
        let account = match build_devin_account_inner(
            &store,
            trimmed_key,
            &extra,
            &pcfg.base_url,
            new_account,
            allow_loopback_http,
        ) {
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

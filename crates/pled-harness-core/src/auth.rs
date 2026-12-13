//! Authentication seam, credential status inspection, and background login coordinator.

use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_transport::TransportStatus;
use pled_harness_types::protocol::{AuthState, ProviderAuthInfo};
use pled_harness_types::{ProviderConfig, now_ms};

#[cfg(test)]
#[path = "auth_tests.rs"]
mod auth_tests;

/// Stage updates yielded by an in-flight login flow.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    OpenUrl { url: String, opened: bool },
    Waiting,
    Exchanging,
}

/// The successful outcome of a login flow.
#[derive(Clone, Debug, PartialEq)]
pub struct LoginOutcome {
    pub provider: String,
    pub account: Account,
}

pub type ProgressCallback = Arc<dyn Fn(Progress) + Send + Sync>;

/// Abstraction seam for executing login flows and retrieving access tokens.
#[async_trait::async_trait]
pub trait AuthDriver: Send + Sync {
    async fn login(
        &self,
        provider: &str,
        on_progress: ProgressCallback,
    ) -> Result<LoginOutcome, String>;

    async fn access_token(&self, provider: &str) -> Result<String, String>;
}

/// Default driver used in live daemon runtime.
#[derive(Clone, Default)]
pub struct DefaultAuthDriver;

#[async_trait::async_trait]
impl AuthDriver for DefaultAuthDriver {
    async fn login(
        &self,
        provider: &str,
        on_progress: ProgressCallback,
    ) -> Result<LoginOutcome, String> {
        let forward: Arc<dyn Fn(pled_harness_auth::flows::Progress) + Send + Sync> =
            Arc::new(move |stage: pled_harness_auth::flows::Progress| {
                on_progress(match stage {
                    pled_harness_auth::flows::Progress::OpenUrl { url, opened } => {
                        Progress::OpenUrl { url, opened }
                    }
                    pled_harness_auth::flows::Progress::Waiting => Progress::Waiting,
                    pled_harness_auth::flows::Progress::Exchanging => Progress::Exchanging,
                });
            });
        let outcome = pled_harness_auth::flows::login(provider, forward)
            .await
            .map_err(|e| e.to_string())?;
        Ok(LoginOutcome {
            provider: outcome.provider,
            account: outcome.account,
        })
    }

    async fn access_token(&self, provider: &str) -> Result<String, String> {
        pled_harness_auth::flows::access_token(provider)
            .await
            .map_err(|e| e.to_string())
    }
}

/// Probe every registered loop transport's CLI install/auth status without
/// spending any model request.
pub async fn probe_transport_statuses(
    providers: &pled_harness_provider::ProviderRegistry,
) -> BTreeMap<String, TransportStatus> {
    // The CLIs are probed concurrently: each probe spawns a process.
    let probes = providers
        .loop_transports()
        .into_iter()
        .map(|(id, transport)| async move { (id, transport.status().await) });
    futures::future::join_all(probes)
        .await
        .into_iter()
        .collect()
}

/// Human-readable install hint for an external CLI loop transport when missing.
pub fn external_cli_install_hint(provider_id: &str) -> &'static str {
    match provider_id {
        pled_harness_transport::CLAUDE_ID => {
            "Install the Claude Code CLI (`claude`) and run `claude auth login`"
        }
        pled_harness_transport::ANTIGRAVITY_ID => {
            "Install the Antigravity CLI (`agy`) and run `agy acp --login`"
        }
        _ => "Install the external CLI and sign in",
    }
}

/// Default sign-in command hint for an external CLI transport.
pub fn external_cli_login_hint(provider_id: &str) -> &'static str {
    match provider_id {
        pled_harness_transport::CLAUDE_ID => "claude auth login",
        pled_harness_transport::ANTIGRAVITY_ID => "agy acp --login",
        _ => "sign in using the external CLI",
    }
}

/// Build the provider authentication status vector from `LOGIN_PROVIDERS` joined with `AuthStore`.
pub fn build_auth_status(
    store: &AuthStore,
    config_providers: &BTreeMap<String, ProviderConfig>,
) -> Vec<ProviderAuthInfo> {
    build_auth_status_with_transports(store, config_providers, &BTreeMap::new())
}

/// Build the provider authentication status vector from `LOGIN_PROVIDERS` joined
/// with `AuthStore` and probed [`TransportStatus`] snapshots for `ExternalCli` entries.
pub fn build_auth_status_with_transports(
    store: &AuthStore,
    config_providers: &BTreeMap<String, ProviderConfig>,
    transports: &BTreeMap<String, TransportStatus>,
) -> Vec<ProviderAuthInfo> {
    let mut infos = Vec::new();

    for desc in pled_harness_auth::catalog::LOGIN_PROVIDERS {
        let id = desc.id.to_string();
        let display_name = desc.display_name.to_string();
        let auth_kind = match desc.auth_kind {
            pled_harness_auth::catalog::AuthKind::OAuth => "oauth".to_string(),
            pled_harness_auth::catalog::AuthKind::ApiKey => "api_key".to_string(),
            pled_harness_auth::catalog::AuthKind::Local => "local".to_string(),
            pled_harness_auth::catalog::AuthKind::ExternalCli => "external_cli".to_string(),
        };
        let mut detail = desc.detail.to_string();
        let recommended = desc.recommended;

        // Check accounts in store for this provider ID or known aliases
        let mut accounts = store.accounts(desc.id).to_vec();
        let mut active = store.active_label(desc.id).map(String::from);
        if accounts.is_empty() {
            for alias in desc.aliases {
                let alias_accounts = store.accounts(alias);
                if !alias_accounts.is_empty() {
                    accounts = alias_accounts.to_vec();
                    active = store.active_label(alias).map(String::from);
                    break;
                }
            }
        }

        let account_labels: Vec<String> = accounts.iter().map(|a| a.label.clone()).collect();

        // Determine AuthState
        let state = match desc.auth_kind {
            pled_harness_auth::catalog::AuthKind::Local => AuthState::Configured,
            pled_harness_auth::catalog::AuthKind::ExternalCli => match transports.get(desc.id) {
                Some(status) if status.installed => {
                    if !status.detail.trim().is_empty() {
                        detail = status.detail.clone();
                    }
                    match status.signed_in {
                        Some(false) => AuthState::NeedsAttention {
                            reason: status.login_hint.clone(),
                        },
                        Some(true) | None => AuthState::Configured,
                    }
                }
                Some(status) => {
                    let hint = external_cli_install_hint(desc.id);
                    detail = if status.detail.trim().is_empty() {
                        hint.to_string()
                    } else {
                        format!("{} — {hint}", status.detail)
                    };
                    AuthState::NotConfigured
                }
                None => {
                    detail = external_cli_install_hint(desc.id).to_string();
                    AuthState::NotConfigured
                }
            },
            pled_harness_auth::catalog::AuthKind::OAuth
            | pled_harness_auth::catalog::AuthKind::ApiKey => {
                let has_config_key = config_providers
                    .get(desc.id)
                    .is_some_and(|p| p.api_key.is_some() || p.api_key_env.is_some())
                    || desc.aliases.iter().any(|alias| {
                        config_providers
                            .get(*alias)
                            .is_some_and(|p| p.api_key.is_some() || p.api_key_env.is_some())
                    });
                resolve_auth_state(&accounts, active.as_deref(), has_config_key)
            }
        };

        infos.push(ProviderAuthInfo {
            id,
            display_name,
            auth_kind,
            detail,
            recommended,
            state,
            accounts: account_labels,
            active,
        });
    }

    // Include custom `[providers.<id>]` entries not already represented in `LOGIN_PROVIDERS`.
    for (id, pcfg) in config_providers {
        if pled_harness_auth::catalog::LOGIN_PROVIDERS
            .iter()
            .any(|d| d.id == id || d.aliases.contains(&id.as_str()))
        {
            continue;
        }
        let accounts = store.accounts(id).to_vec();
        let active = store.active_label(id).map(String::from);
        let account_labels: Vec<String> = accounts.iter().map(|a| a.label.clone()).collect();
        let has_config_key = pcfg.api_key.is_some() || pcfg.api_key_env.is_some();
        let state = resolve_auth_state(&accounts, active.as_deref(), has_config_key);
        let detail = if pcfg.base_url.trim().is_empty() {
            "OpenAI-compatible endpoint".to_string()
        } else {
            pcfg.base_url.clone()
        };
        infos.push(ProviderAuthInfo {
            id: id.clone(),
            display_name: id.clone(),
            auth_kind: "api_key".to_string(),
            detail,
            recommended: false,
            state,
            accounts: account_labels,
            active,
        });
    }

    infos
}

fn resolve_auth_state(
    accounts: &[Account],
    active: Option<&str>,
    has_config_key: bool,
) -> AuthState {
    if let Some(active_label) = active {
        if let Some(active_acc) = accounts.iter().find(|a| a.label == active_label) {
            if active_acc.access.trim().is_empty() {
                AuthState::NeedsAttention {
                    reason: "empty credentials".to_string(),
                }
            } else if let Some(exp) = active_acc.expires_at {
                let now_secs = (now_ms() / 1000) as i64;
                let exp_secs = if exp > 100_000_000_000 {
                    exp / 1000
                } else {
                    exp
                };
                if exp_secs <= now_secs && active_acc.refresh.is_none() {
                    AuthState::NeedsAttention {
                        reason: "token expired and no refresh token available".to_string(),
                    }
                } else {
                    AuthState::Configured
                }
            } else {
                AuthState::Configured
            }
        } else {
            AuthState::NeedsAttention {
                reason: "active account not found in accounts list".to_string(),
            }
        }
    } else if has_config_key {
        AuthState::Configured
    } else {
        AuthState::NotConfigured
    }
}

/// Retrieve the `ProviderAuthInfo` for a single provider ID.
pub fn get_provider_auth_info(
    store: &AuthStore,
    config_providers: &BTreeMap<String, ProviderConfig>,
    provider: &str,
) -> Option<ProviderAuthInfo> {
    let all = build_auth_status(store, config_providers);
    let matched = pled_harness_auth::catalog::find(provider)
        .map(|d| d.id)
        .unwrap_or(provider);
    all.into_iter()
        .find(|info| info.id == provider || info.id == matched)
}

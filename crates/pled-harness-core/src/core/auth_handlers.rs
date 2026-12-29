//! Authentication request handlers on [`Core`]: OAuth login (single-flight per
//! provider with cancellation), API-key validation & storage, logout, and account switching.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;

use pled_harness_auth::catalog::AuthKind;
use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_types::protocol::{Event, LoginStage, Reply};
use pled_harness_types::{Config, ProviderConfig};

use super::Core;

/// Tracks a single in-flight OAuth login task for one provider.
pub(crate) struct ActiveLogin {
    pub(crate) id: u64,
    pub(crate) handle: tokio::task::JoinHandle<()>,
}

fn resolve_provider_id(config: &Config, provider: &str) -> String {
    let trimmed = provider.trim();
    if config.providers.contains_key(trimmed) {
        return trimmed.to_string();
    }
    pled_harness_auth::catalog::find(trimmed)
        .map(|d| d.id.to_string())
        .unwrap_or_else(|| trimmed.to_string())
}

impl Core {
    pub fn set_auth_driver(&self, driver: Arc<dyn crate::auth::AuthDriver>) {
        if let Ok(mut g) = self.auth_driver.write() {
            *g = driver;
        }
    }

    pub fn try_load_auth_store(&self) -> Result<AuthStore, pled_harness_auth::AuthError> {
        AuthStore::load_from(self.deps.paths.auth_file())
    }

    pub fn load_auth_store(&self) -> AuthStore {
        let path = self.deps.paths.auth_file();
        AuthStore::load_from(&path).unwrap_or_else(|err| {
            log::warn!("failed to load auth store at {}: {err}", path.display());
            AuthStore::new_empty(path)
        })
    }

    pub async fn handle_list_auth(&self) -> Reply {
        let store = match self.try_load_auth_store() {
            Ok(store) => store,
            Err(err) => {
                log::warn!("refusing to treat corrupt auth store as empty: {err}");
                return Reply::Error {
                    message: format!("{err} (fix or remove the file to recover)"),
                };
            }
        };
        // Never wait for the CLI probes here (they take seconds): answer with
        // the last known statuses; a stale cache refreshes in the background
        // and the result arrives as `AuthUpdated` events.
        let transports = self.cached_transport_statuses();
        self.refresh_transport_statuses_if_stale();
        let providers = crate::auth::build_auth_status_with_transports(
            &store,
            &self.config().providers,
            &transports,
        );
        Reply::AuthStatus { providers }
    }

    /// Synchronous snapshot of auth status (without spawning CLI probes), used
    /// by lag-recovery paths that cannot block on subprocesses.
    pub fn handle_list_auth_sync(&self) -> Reply {
        let store = self.load_auth_store();
        let providers = crate::auth::build_auth_status_with_transports(
            &store,
            &self.config().providers,
            &self.cached_transport_statuses(),
        );
        Reply::AuthStatus { providers }
    }

    /// Start an OAuth login flow for `provider`.
    ///
    /// Enforces single-flight per canonical provider: any previous in-flight login
    /// task for the same provider is aborted and awaited to completion (releasing
    /// its callback listener port) before the new login task is spawned.
    pub async fn handle_login(&self, provider: String) -> Reply {
        let trimmed = provider.trim();
        if trimmed.is_empty() {
            return Reply::Error {
                message: "provider cannot be empty".to_string(),
            };
        }

        let current_cfg = self.config();
        let canonical = if let Some(desc) = pled_harness_auth::catalog::find(trimmed) {
            match desc.auth_kind {
                AuthKind::ApiKey => {
                    return Reply::Error {
                        message: format!(
                            "{} uses an API key — paste an API key in Settings → Providers",
                            desc.display_name
                        ),
                    };
                }
                AuthKind::Local => {
                    return Reply::Error {
                        message: format!(
                            "{} is a local endpoint and does not require sign-in",
                            desc.display_name
                        ),
                    };
                }
                AuthKind::ExternalCli => {
                    let hint = match self
                        .providers()
                        .get(desc.id)
                        .and_then(|p| p.loop_transport())
                    {
                        Some(transport) => {
                            let status = transport.status().await;
                            if !status.installed {
                                format!(
                                    "{} CLI is not installed. {}",
                                    desc.display_name,
                                    crate::auth::external_cli_install_hint(desc.id)
                                )
                            } else {
                                format!(
                                    "Sign in to {} using its CLI: {}",
                                    desc.display_name, status.login_hint
                                )
                            }
                        }
                        None => format!(
                            "Sign in to {} using its CLI: {}",
                            desc.display_name,
                            crate::auth::external_cli_login_hint(desc.id)
                        ),
                    };
                    return Reply::Error { message: hint };
                }
                AuthKind::OAuth => desc.id.to_string(),
            }
        } else if current_cfg.providers.contains_key(trimmed) {
            return Reply::Error {
                message: format!(
                    "'{trimmed}' uses an API key — paste an API key in Settings → Providers"
                ),
            };
        } else {
            trimmed.to_ascii_lowercase()
        };

        let driver = self
            .auth_driver
            .read()
            .map(|d| Arc::clone(&*d))
            .unwrap_or_else(|p| Arc::clone(&*p.into_inner()));
        let core_weak = self.self_weak.get().cloned().unwrap_or_default();

        // Single-flight per provider: abort and await the previous task so its
        // callback listener socket is guaranteed dropped before we spawn the next one.
        let mut active = self.active_logins.lock().await;
        if let Some(prev) = active.remove(&canonical) {
            prev.handle.abort();
            let _ = prev.handle.await;
        }

        let login_id = self.next_login_id.fetch_add(1, AtomicOrdering::SeqCst);
        let provider_clone = canonical.clone();

        let handle = tokio::spawn(async move {
            let on_progress_provider = provider_clone.clone();
            let on_progress_weak = core_weak.clone();
            let on_progress: crate::auth::ProgressCallback = Arc::new(move |progress| {
                if let Some(core) = on_progress_weak.upgrade() {
                    let stage = match progress {
                        crate::auth::Progress::OpenUrl { url, opened } => {
                            LoginStage::OpenUrl { url, opened }
                        }
                        crate::auth::Progress::Waiting => LoginStage::Waiting,
                        crate::auth::Progress::Exchanging => LoginStage::Exchanging,
                    };
                    core.emit_global(Event::LoginProgress {
                        provider: on_progress_provider.clone(),
                        stage,
                    });
                }
            });

            match driver.login(&provider_clone, on_progress).await {
                Ok(outcome) => {
                    if let Some(core) = core_weak.upgrade() {
                        let mut store = match core.try_load_auth_store() {
                            Ok(store) => store,
                            Err(err) => {
                                let msg = format!(
                                    "{err} (refusing to overwrite corrupt auth file; fix or remove it to recover)"
                                );
                                log::warn!("{msg}");
                                core.emit_global(Event::LoginProgress {
                                    provider: provider_clone.clone(),
                                    stage: LoginStage::Failed { message: msg },
                                });
                                return;
                            }
                        };
                        store.upsert(&provider_clone, outcome.account.clone());
                        if let Err(e) = store.save() {
                            log::warn!("failed to save auth store after login: {e}");
                        }
                        core.refresh_secrets(&core.config(), &store);

                        let _ = core
                            .providers()
                            .rebuild_provider_from_store(&provider_clone, &store);
                        core.announce_catalog(&provider_clone);

                        if let Some(info) = crate::auth::get_provider_auth_info(
                            &store,
                            &core.config().providers,
                            &provider_clone,
                        ) {
                            core.emit_global(Event::AuthUpdated(info));
                        }

                        core.emit_global(Event::LoginProgress {
                            provider: provider_clone.clone(),
                            stage: LoginStage::Done {
                                label: outcome.account.label,
                            },
                        });
                    }
                }
                Err(err) => {
                    if let Some(core) = core_weak.upgrade() {
                        core.emit_global(Event::LoginProgress {
                            provider: provider_clone.clone(),
                            stage: LoginStage::Failed { message: err },
                        });
                    }
                }
            }

            if let Some(core) = core_weak.upgrade() {
                let mut map = core.active_logins.lock().await;
                if map.get(&provider_clone).is_some_and(|e| e.id == login_id) {
                    map.remove(&provider_clone);
                }
            }
        });

        active.insert(
            canonical,
            ActiveLogin {
                id: login_id,
                handle,
            },
        );

        Reply::Ok
    }

    /// Abort any in-flight OAuth login task for `provider`, waiting until its task
    /// (and callback listener) has dropped before replying `Reply::Ok`.
    pub async fn handle_cancel_login(&self, provider: String) -> Reply {
        let canonical = resolve_provider_id(&self.config(), &provider);
        let removed = {
            let mut active = self.active_logins.lock().await;
            active.remove(&canonical)
        };
        if let Some(prev) = removed {
            prev.handle.abort();
            let _ = prev.handle.await;
            self.emit_global(Event::LoginProgress {
                provider: canonical,
                stage: LoginStage::Failed {
                    message: "Sign-in cancelled".to_string(),
                },
            });
        }
        Reply::Ok
    }

    /// Validate (when the provider can list models) and store an API key in the
    /// credential store as the active account, then rebuild the provider, announce
    /// its catalog, emit `Event::AuthUpdated`, and return `Reply::AuthStatus`.
    /// `new_account` adds the key beside the existing accounts instead of replacing
    /// the provider's `<id>-api-key` account.
    pub async fn handle_set_api_key(
        &self,
        provider: String,
        key: String,
        new_account: bool,
        extra: BTreeMap<String, String>,
    ) -> Reply {
        let trimmed_provider = provider.trim();
        if trimmed_provider.is_empty() {
            return Reply::Error {
                message: "provider cannot be empty".to_string(),
            };
        }
        let trimmed_key = key.trim();
        if trimmed_key.is_empty() {
            return Reply::Error {
                message: "API key cannot be empty".to_string(),
            };
        }
        if trimmed_key.contains('\n') || trimmed_key.contains('\r') {
            return Reply::Error {
                message: "API key must be a single line".to_string(),
            };
        }

        let current_cfg = self.config();
        let disk_cfg = pled_harness_config::load(&self.deps.paths).ok();

        if pled_harness_auth::catalog::find(trimmed_provider).is_some_and(|d| d.id == "devin") {
            return self
                .handle_set_devin_credential(
                    trimmed_key,
                    new_account,
                    extra,
                    &current_cfg,
                    disk_cfg,
                )
                .await;
        }
        if !extra.is_empty() {
            return Reply::Error {
                message: format!(
                    "extra credential fields are only supported for 'devin', not '{trimmed_provider}'"
                ),
            };
        }

        let (canonical, pcfg, reload_from_disk) =
            match resolve_api_key_target(trimmed_provider, &current_cfg, disk_cfg.as_ref()) {
                Ok(target) => target,
                Err(message) => return Reply::Error { message },
            };

        if let Err(err) = self
            .providers()
            .validate_api_key(&canonical, &pcfg, trimmed_key)
            .await
        {
            let safe_msg = err.to_string().replace(trimmed_key, "[redacted]");
            return Reply::Error {
                message: format!("API key validation failed for '{canonical}': {safe_msg}"),
            };
        }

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
        let base_label = format!("{canonical}-api-key");
        let label = if new_account {
            store.label_for_new_api_key(&canonical, &base_label, trimmed_key)
        } else {
            base_label
        };
        store.upsert(
            &canonical,
            Account {
                label: label.clone(),
                kind: "api_key".to_string(),
                access: trimmed_key.to_string(),
                refresh: None,
                expires_at: None,
                email: None,
                extra: serde_json::Map::new(),
            },
        );
        if let Err(e) = store.set_active(&canonical, &label) {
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
                log::warn!("failed to reload config after storing API key for '{canonical}': {e}");
            }
        }

        self.refresh_secrets(&self.config(), &store);
        if let Err(e) = self
            .providers()
            .rebuild_provider_from_store(&canonical, &store)
        {
            return Reply::Error {
                message: format!("failed to rebuild provider '{canonical}': {e}"),
            };
        }
        self.announce_catalog(&canonical);

        let cfg_providers = &self.config().providers;
        if let Some(info) = crate::auth::get_provider_auth_info(&store, cfg_providers, &canonical) {
            self.emit_global(Event::AuthUpdated(info));
        }

        let transports = self.cached_transport_statuses();
        let providers =
            crate::auth::build_auth_status_with_transports(&store, cfg_providers, &transports);
        Reply::AuthStatus { providers }
    }

    pub async fn handle_logout(&self, provider: String, label: Option<String>) -> Reply {
        let canonical = resolve_provider_id(&self.config(), &provider);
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
        if let Some(lbl) = &label {
            store.remove(&canonical, lbl);
        } else {
            let accounts = store.accounts(&canonical).to_vec();
            for acc in accounts {
                store.remove(&canonical, &acc.label);
            }
        }
        if let Err(e) = store.save() {
            log::warn!("failed to save auth store after logout: {e}");
        }
        self.refresh_secrets(&self.config(), &store);

        let _ = self
            .providers()
            .rebuild_provider_from_store(&canonical, &store);
        // The signed-out account's models must not outlive it, neither in memory
        // nor in the disk copy a restart would serve first.
        self.providers().catalog_cache().invalidate(&canonical);
        self.announce_catalog(&canonical);

        if let Some(info) =
            crate::auth::get_provider_auth_info(&store, &self.config().providers, &canonical)
        {
            self.emit_global(Event::AuthUpdated(info));
        }

        let transports = self.cached_transport_statuses();
        let providers = crate::auth::build_auth_status_with_transports(
            &store,
            &self.config().providers,
            &transports,
        );
        Reply::AuthStatus { providers }
    }

    pub async fn handle_set_auth_account(&self, provider: String, label: String) -> Reply {
        let canonical = resolve_provider_id(&self.config(), &provider);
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
        if let Err(e) = store.set_active(&canonical, &label) {
            return Reply::Error {
                message: e.to_string(),
            };
        }
        if let Err(e) = store.save() {
            log::warn!("failed to save auth store after set_auth_account: {e}");
        }
        self.refresh_secrets(&self.config(), &store);

        let _ = self
            .providers()
            .rebuild_provider_from_store(&canonical, &store);
        self.announce_catalog(&canonical);

        if let Some(info) =
            crate::auth::get_provider_auth_info(&store, &self.config().providers, &canonical)
        {
            self.emit_global(Event::AuthUpdated(info));
        }

        let transports = self.cached_transport_statuses();
        let providers = crate::auth::build_auth_status_with_transports(
            &store,
            &self.config().providers,
            &transports,
        );
        Reply::AuthStatus { providers }
    }

    /// Start interactive OAuth login for an HTTP MCP server (single-flight per server).
    /// Progress streams on `Event::LoginProgress` with `provider = "mcp:<server>"`.
    pub async fn handle_mcp_auth(&self, server: String) -> Reply {
        let trimmed = server.trim();
        if trimmed.is_empty() {
            return Reply::Error {
                message: "MCP server name cannot be empty".to_string(),
            };
        }
        if !self.deps.mcp.server_names().iter().any(|n| n == trimmed) {
            return Reply::Error {
                message: format!("unknown MCP server '{trimmed}'"),
            };
        }

        let server_name = trimmed.to_string();
        let core_weak = self.self_weak.get().cloned().unwrap_or_default();

        let mut active = self.active_mcp_auths.lock().await;
        if let Some(prev) = active.remove(&server_name) {
            let _ = self.deps.mcp.cancel_oauth(&server_name);
            prev.handle.abort();
            let _ = prev.handle.await;
        }

        let login_id = self.next_login_id.fetch_add(1, AtomicOrdering::SeqCst);
        let server_clone = server_name.clone();
        let handle = tokio::spawn(async move {
            let progress_provider = format!("mcp:{server_clone}");
            let progress_weak = core_weak.clone();
            let on_progress: Arc<dyn Fn(pled_harness_mcp::oauth::OAuthProgress) + Send + Sync> =
                Arc::new(move |progress| {
                    if let Some(core) = progress_weak.upgrade() {
                        let stage = match progress {
                            pled_harness_mcp::oauth::OAuthProgress::OpenUrl { url, opened } => {
                                LoginStage::OpenUrl { url, opened }
                            }
                            pled_harness_mcp::oauth::OAuthProgress::Waiting => LoginStage::Waiting,
                            pled_harness_mcp::oauth::OAuthProgress::Exchanging => {
                                LoginStage::Exchanging
                            }
                        };
                        core.emit_global(Event::LoginProgress {
                            provider: progress_provider.clone(),
                            stage,
                        });
                    }
                });

            let result = match core_weak.upgrade() {
                Some(core) => core.deps.mcp.start_oauth(&server_clone, on_progress).await,
                None => return,
            };
            if let Some(core) = core_weak.upgrade() {
                let provider = format!("mcp:{server_clone}");
                match result {
                    Ok(()) => {
                        core.refresh_secrets(&core.config(), &core.load_auth_store());
                        core.emit_global(Event::LoginProgress {
                            provider,
                            stage: LoginStage::Done {
                                label: pled_harness_mcp::oauth::DEFAULT_ACCOUNT_LABEL.to_string(),
                            },
                        });
                    }
                    Err(err) => {
                        core.emit_global(Event::LoginProgress {
                            provider,
                            stage: LoginStage::Failed {
                                message: err.to_string(),
                            },
                        });
                    }
                }
                let mut map = core.active_mcp_auths.lock().await;
                if map.get(&server_clone).is_some_and(|e| e.id == login_id) {
                    map.remove(&server_clone);
                }
            }
        });

        active.insert(
            server_name,
            ActiveLogin {
                id: login_id,
                handle,
            },
        );
        Reply::Ok
    }

    /// Cancel an in-progress MCP OAuth flow for `server`.
    pub async fn handle_cancel_mcp_auth(&self, server: String) -> Reply {
        let trimmed = server.trim();
        if trimmed.is_empty() {
            return Reply::Error {
                message: "MCP server name cannot be empty".to_string(),
            };
        }
        let cancelled_pool = self.deps.mcp.cancel_oauth(trimmed);
        let removed = {
            let mut active = self.active_mcp_auths.lock().await;
            active.remove(trimmed)
        };
        let had_task = removed.is_some();
        if let Some(prev) = removed {
            prev.handle.abort();
            let _ = prev.handle.await;
        }
        if cancelled_pool || had_task {
            self.emit_global(Event::LoginProgress {
                provider: format!("mcp:{trimmed}"),
                stage: LoginStage::Failed {
                    message: "Sign-in cancelled".to_string(),
                },
            });
        }
        Reply::Ok
    }

    /// Clear stored OAuth tokens for an MCP server and refresh secret redaction.
    pub async fn handle_mcp_logout(&self, server: String) -> Reply {
        let trimmed = server.trim();
        if trimmed.is_empty() {
            return Reply::Error {
                message: "MCP server name cannot be empty".to_string(),
            };
        }
        let removed = {
            let mut active = self.active_mcp_auths.lock().await;
            active.remove(trimmed)
        };
        if let Some(prev) = removed {
            let _ = self.deps.mcp.cancel_oauth(trimmed);
            prev.handle.abort();
            let _ = prev.handle.await;
        }
        match self.deps.mcp.logout_oauth(trimmed).await {
            Ok(()) => {
                self.refresh_secrets(&self.config(), &self.load_auth_store());
                Reply::Ok
            }
            Err(err) => Reply::Error {
                message: err.to_string(),
            },
        }
    }
}

/// Resolve the canonical provider ID and effective [`ProviderConfig`] for `SetApiKey`.
///
/// Checks freshly loaded disk config (in case the GUI just wrote `[providers.<id>]`
/// and the file watcher has not fired yet), then in-memory config, then builtins.
fn resolve_api_key_target(
    provider: &str,
    current_cfg: &Config,
    disk_cfg: Option<&Config>,
) -> Result<(String, ProviderConfig, bool), String> {
    // 1. Explicit custom/configured entry on disk (handles newly written `[providers.<id>]`)
    if let Some(disk) = disk_cfg
        && let Some(disk_pcfg) = disk.providers.get(provider)
    {
        let changed = current_cfg.providers.get(provider) != Some(disk_pcfg);
        return Ok((provider.to_string(), disk_pcfg.clone(), changed));
    }

    // 2. Explicit entry already in memory
    if let Some(mem_pcfg) = current_cfg.providers.get(provider) {
        return Ok((provider.to_string(), mem_pcfg.clone(), false));
    }

    // 3. Catalog provider (canonical ID or alias)
    if let Some(desc) = pled_harness_auth::catalog::find(provider) {
        match desc.auth_kind {
            AuthKind::OAuth => {
                return Err(format!(
                    "{} uses browser OAuth sign-in, not an API key",
                    desc.display_name
                ));
            }
            AuthKind::Local => {
                return Err(format!(
                    "{} is a local endpoint and does not require an API key",
                    desc.display_name
                ));
            }
            AuthKind::ExternalCli => {
                return Err(format!(
                    "{} authenticates through its external CLI, not an API key",
                    desc.display_name
                ));
            }
            AuthKind::ApiKey => {}
        }
        let canonical = desc.id.to_string();
        if let Some(disk) = disk_cfg
            && let Some(disk_pcfg) = disk.providers.get(&canonical)
        {
            let changed = current_cfg.providers.get(&canonical) != Some(disk_pcfg);
            return Ok((canonical, disk_pcfg.clone(), changed));
        }
        if let Some(mem_pcfg) = current_cfg.providers.get(&canonical) {
            return Ok((canonical, mem_pcfg.clone(), false));
        }
        if let Some(builtin) = pled_harness_provider::find_builtin(&canonical) {
            return Ok((canonical, builtin.to_config(), false));
        }
        if canonical == "custom" {
            return Err("configure a custom provider ID and base URL first".to_string());
        }
    }

    Err(format!("unknown provider '{provider}'"))
}

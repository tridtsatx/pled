//! Provider sign-in, API-key storage, custom OpenAI-compatible provider persistence,
//! and OAuth login cancellation commands on [`AppModel`].

use gpui::Context;
use pled_harness_app::action::Action;
use pled_harness_i18n::t;
use pled_harness_types::Request;

use crate::views::provider_overrides_logic::{
    ProviderOverridesDraft, save_custom_provider_config, save_provider_overrides,
};
use crate::views::{CustomProviderDraft, SecretKey};

use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate};

impl AppModel {
    /// Cancels an in-flight OAuth login for `provider`, releasing the daemon's callback port.
    pub fn cancel_login(&mut self, provider: String, cx: &mut Context<Self>) {
        self.dispatch_ui_action(Action::Send(Request::CancelLogin { provider }), cx);
    }

    /// Validates and saves an API key for `provider` through `Request::SetApiKey`.
    /// Never logs or echoes `key`.
    pub fn save_provider_api_key(
        &mut self,
        provider: String,
        key: SecretKey,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            self.emit_auth_save_error(provider, t!("shell-auth-error-not-connected"), cx);
            return;
        };
        let Some(bridge) = &self.bridge else {
            self.emit_auth_save_error(provider, t!("shell-auth-error-bridge-unavailable"), cx);
            return;
        };
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client
                .request(Request::SetApiKey {
                    provider: provider.clone(),
                    key: key.into_inner(),
                    new_account: false,
                    extra: std::collections::BTreeMap::new(),
                })
                .await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ApiKeySaved {
                provider,
                config: None,
                result,
            }));
        });
    }

    /// Patches endpoint fields without replacing credentials, model pins or other configuration.
    pub fn save_custom_provider(
        &mut self,
        draft: CustomProviderDraft,
        is_new: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.remote() {
            self.emit_auth_save_error(
                draft.id,
                t!(
                    "shell-auth-error-custom-provider-remote",
                    host = host.name()
                ),
                cx,
            );
            return;
        }
        let client = self.client.clone();
        if draft.api_key.is_some() && client.is_none() {
            self.emit_auth_save_error(draft.id, t!("shell-auth-error-not-connected"), cx);
            return;
        }
        let paths = self.core.paths.clone();
        let tx = self.bg_tx.clone();
        let rt = self.rt_handle.clone();
        self.rt_handle.spawn(async move {
            let provider = draft.id.clone();
            let mut draft = draft;
            let key = draft.api_key.take();
            let write_paths = paths.clone();
            let saved = rt
                .spawn_blocking(move || {
                    save_custom_provider_config(&write_paths, &draft, is_new)
                        .map(|config| (Box::new(config), draft))
                })
                .await
                .unwrap_or_else(|err| {
                    Err(t!("shell-auth-error-config-task", error = err.to_string()))
                });
            let (mut config, draft) = match saved {
                Ok(saved) => saved,
                Err(message) => {
                    let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ProviderConfigSaved {
                        provider,
                        result: Err(message),
                    }));
                    return;
                }
            };
            if let (Some(key), Some(client)) = (key, client) {
                let mut result = client
                    .request(Request::SetApiKey {
                        provider: provider.clone(),
                        key: key.into_inner(),
                        new_account: false,
                        extra: std::collections::BTreeMap::new(),
                    })
                    .await;
                if is_new && !matches!(&result, Ok(pled_harness_types::Reply::AuthStatus { .. })) {
                    let rollback = rt
                        .spawn_blocking(move || {
                            pled_harness_config::rollback_custom_provider(
                                &paths,
                                &draft.id,
                                &draft.base_url,
                                draft.default_model.as_deref(),
                            )
                            .and_then(|()| pled_harness_config::load(&paths))
                            .map(Box::new)
                            .map_err(|err| {
                                t!("shell-auth-error-config-write", error = err.to_string())
                            })
                        })
                        .await
                        .unwrap_or_else(|err| {
                            Err(t!("shell-auth-error-config-task", error = err.to_string()))
                        });
                    match rollback {
                        Ok(reloaded) => config = reloaded,
                        Err(message) => result = Ok(pled_harness_types::Reply::Error { message }),
                    }
                }
                let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ApiKeySaved {
                    provider,
                    config: Some(config),
                    result,
                }));
            } else {
                let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ProviderConfigSaved {
                    provider,
                    result: Ok(config),
                }));
            }
        });
    }

    /// Saves only manual pins, with no credential validation or replacement.
    pub(crate) fn save_provider_overrides(
        &mut self,
        draft: ProviderOverridesDraft,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.remote() {
            self.emit_auth_save_error(
                draft.provider,
                t!(
                    "shell-auth-error-custom-provider-remote",
                    host = host.name()
                ),
                cx,
            );
            return;
        }
        let paths = self.core.paths.clone();
        let tx = self.bg_tx.clone();
        self.rt_handle.spawn_blocking(move || {
            let result = save_provider_overrides(&paths, &draft)
                .map(Box::new)
                .map_err(|err| t!("shell-auth-error-config-write", error = err.to_string()));
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::ProviderConfigSaved {
                provider: draft.provider,
                result,
            }));
        });
    }

    fn emit_auth_save_error(&mut self, provider: String, message: String, cx: &mut Context<Self>) {
        let mut update = AppUpdate::default();
        update
            .auth_save_outcomes
            .push(crate::views::AuthSaveOutcome::Failed { provider, message });
        cx.emit(update);
        cx.notify();
    }
}

//! Pure state machine, validation, and config-building helpers for inline API-key
//! sign-in and custom OpenAI-compatible provider forms in `SettingsView` and `FirstRunView`.

use std::fmt;

pub use super::provider_form_error::ProviderFormError;
use pled_harness_types::protocol::PROVIDER_MAX_CHARS;
use pled_harness_types::{Config, ModelInfo, ModelKind, ModelRoute};

use crate::app::provider_matches_id;

/// Wrapper for secret API keys that never prints the underlying value in `Debug` output.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKey(String);

impl SecretKey {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([redacted])")
    }
}

/// Built-in free provider offering zero-config chat models during onboarding.
pub const FREE_PROVIDER_ID: &str = "opencode";
/// Display name for [`FREE_PROVIDER_ID`].
pub const FREE_PROVIDER_NAME: &str = "OpenCode Free";

/// How clicking "Sign in" on a provider row should behave in the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInMode {
    /// Browser OAuth flow via `Request::Login`.
    OAuth,
    /// Inline masked API-key input via `Request::SetApiKey`.
    ApiKeyInline,
    /// Small custom OpenAI-compatible provider form (`[providers.<id>]` + `Request::SetApiKey`).
    CustomForm,
    /// Free zero-key provider (e.g. `opencode`).
    FreeProvider,
    /// External CLI loop transport (`claude-sub`, `antigravity`): never calls `Request::Login`.
    ExternalCli,
    /// Local unauthenticated endpoint: no sign-in action.
    None,
}

/// A built-in provider id (any sign-in catalog entry except the generic `custom` one, plus
/// the free `opencode` tier, which has no sign-in). Read from the catalog itself so new
/// built-ins can't drift from a hand-kept copy.
fn is_builtin_provider_id(id: &str) -> bool {
    id.eq_ignore_ascii_case("opencode")
        || pled_harness_auth::LOGIN_PROVIDERS
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(id) && p.id != "custom")
}

/// Returns `true` when `id` is a user-defined custom provider entry in `config.providers`.
pub fn is_custom_config_provider(
    id: &str,
    config_providers: &std::collections::BTreeMap<String, pled_harness_types::ProviderConfig>,
) -> bool {
    config_providers.contains_key(id) && !is_builtin_provider_id(id)
}

/// Classifies the sign-in interaction mode for a provider row.
pub fn classify_sign_in_mode(auth_kind: &str, provider_id: &str) -> SignInMode {
    if provider_id.eq_ignore_ascii_case("custom") {
        return SignInMode::CustomForm;
    }
    if provider_id.eq_ignore_ascii_case(FREE_PROVIDER_ID) || auth_kind == "free" {
        return SignInMode::FreeProvider;
    }
    match auth_kind {
        "oauth" => SignInMode::OAuth,
        "api_key" => SignInMode::ApiKeyInline,
        "external_cli" => SignInMode::ExternalCli,
        "local" => SignInMode::None,
        _ => SignInMode::ApiKeyInline,
    }
}

/// Outcome of an asynchronous API-key or custom-provider save sent to the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthSaveOutcome {
    Saved { provider: String },
    Failed { provider: String, message: String },
}

/// Validated custom OpenAI-compatible provider payload ready for config persistence + auth store.
#[derive(Clone, PartialEq, Eq)]
pub struct CustomProviderDraft {
    pub id: String,
    pub base_url: String,
    pub api_key: Option<SecretKey>,
    pub default_model: Option<String>,
}

impl fmt::Debug for CustomProviderDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomProviderDraft")
            .field("id", &self.id)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key)
            .field("default_model", &self.default_model)
            .finish()
    }
}

/// Inline masked API-key entry state for one provider row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiKeyFormState {
    pub provider_id: String,
    pub provider_name: String,
    pub submitting: bool,
    pub error: Option<String>,
}

/// State of the small custom OpenAI-compatible provider form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomProviderFormState {
    /// Original provider ID when editing an existing entry (`None` when creating a new one).
    pub editing_id: Option<String>,
    /// Provider ID currently being saved, so async daemon replies match the open form.
    pub pending_provider_id: Option<String>,
    pub submitting: bool,
    pub error: Option<String>,
}

/// At most one inline provider-auth form is open at a time inside a view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProviderAuthFormState {
    #[default]
    Closed,
    ApiKey(ApiKeyFormState),
    Custom(CustomProviderFormState),
}

impl ProviderAuthFormState {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn is_api_key_open_for(&self, provider_id: &str) -> bool {
        matches!(self, Self::ApiKey(form) if form.provider_id == provider_id)
    }

    pub fn is_custom_open(&self) -> bool {
        matches!(self, Self::Custom(_))
    }

    pub fn is_submitting(&self) -> bool {
        match self {
            Self::Closed => false,
            Self::ApiKey(form) => form.submitting,
            Self::Custom(form) => form.submitting,
        }
    }

    pub fn open_api_key(
        &mut self,
        provider_id: impl Into<String>,
        provider_name: impl Into<String>,
    ) {
        *self = Self::ApiKey(ApiKeyFormState {
            provider_id: provider_id.into(),
            provider_name: provider_name.into(),
            submitting: false,
            error: None,
        });
    }

    pub fn open_custom(&mut self, editing_id: Option<String>) {
        *self = Self::Custom(CustomProviderFormState {
            editing_id,
            pending_provider_id: None,
            submitting: false,
            error: None,
        });
    }

    pub fn close(&mut self) {
        *self = Self::Closed;
    }

    pub fn clear_error(&mut self) -> bool {
        match self {
            Self::Closed => false,
            Self::ApiKey(form) => form.error.take().is_some(),
            Self::Custom(form) => form.error.take().is_some(),
        }
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        let msg = message.into();
        match self {
            Self::Closed => {}
            Self::ApiKey(form) => {
                form.submitting = false;
                form.error = Some(msg);
            }
            Self::Custom(form) => {
                form.submitting = false;
                form.error = Some(msg);
            }
        }
    }

    /// Marks the active form as submitting. Returns `false` if closed or already submitting.
    pub fn begin_submit(&mut self, pending_custom_id: Option<String>) -> bool {
        match self {
            Self::Closed => false,
            Self::ApiKey(form) => {
                if form.submitting {
                    return false;
                }
                form.submitting = true;
                form.error = None;
                true
            }
            Self::Custom(form) => {
                if form.submitting {
                    return false;
                }
                form.submitting = true;
                form.error = None;
                form.pending_provider_id = pending_custom_id;
                true
            }
        }
    }

    /// Applies an [`AuthSaveOutcome`] from the daemon. Returns `true` when the form state changed.
    pub fn apply_save_outcome(&mut self, outcome: &AuthSaveOutcome) -> bool {
        match outcome {
            AuthSaveOutcome::Saved { provider } => {
                let matches_open = match self {
                    Self::Closed => false,
                    Self::ApiKey(form) => form.provider_id == *provider,
                    Self::Custom(form) => {
                        form.pending_provider_id.as_deref() == Some(provider.as_str())
                            || form.editing_id.as_deref() == Some(provider.as_str())
                    }
                };
                if matches_open {
                    self.close();
                    true
                } else {
                    false
                }
            }
            AuthSaveOutcome::Failed { provider, message } => match self {
                Self::Closed => false,
                Self::ApiKey(form) if form.provider_id == *provider => {
                    form.submitting = false;
                    form.error = Some(message.clone());
                    true
                }
                Self::Custom(form)
                    if form.pending_provider_id.as_deref() == Some(provider.as_str())
                        || form.editing_id.as_deref() == Some(provider.as_str()) =>
                {
                    form.submitting = false;
                    form.error = Some(message.clone());
                    true
                }
                Self::ApiKey(_) | Self::Custom(_) => false,
            },
        }
    }
}

/// Validates a user-entered API key without echoing it in any error message.
pub fn validate_api_key_input(raw_key: &str) -> Result<SecretKey, ProviderFormError> {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        return Err(ProviderFormError::EmptyKey);
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(ProviderFormError::MultilineKey);
    }
    Ok(SecretKey::new(trimmed))
}

/// Validates the custom OpenAI-compatible provider form fields.
pub fn validate_custom_provider_form(
    raw_id: &str,
    raw_base_url: &str,
    raw_api_key: &str,
    raw_default_model: &str,
) -> Result<CustomProviderDraft, ProviderFormError> {
    validate_custom_provider_edit(None, raw_id, raw_base_url, raw_api_key, raw_default_model)
}

/// Edits keep the original ID and may leave the stored credential unchanged.
pub fn validate_custom_provider_edit(
    editing_id: Option<&str>,
    raw_id: &str,
    raw_base_url: &str,
    raw_api_key: &str,
    raw_default_model: &str,
) -> Result<CustomProviderDraft, ProviderFormError> {
    let id = raw_id.trim();
    if editing_id.is_some_and(|original| original != id) {
        return Err(ProviderFormError::ChangedId);
    }
    if id.is_empty() {
        return Err(ProviderFormError::MissingId);
    }
    if id.chars().count() > PROVIDER_MAX_CHARS {
        return Err(ProviderFormError::LongId);
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ProviderFormError::InvalidId);
    }
    if is_builtin_provider_id(id) {
        return Err(ProviderFormError::ReservedId);
    }

    let base_url = raw_base_url.trim();
    if base_url.is_empty() {
        return Err(ProviderFormError::MissingUrl);
    }
    let after_scheme = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .ok_or(ProviderFormError::UrlScheme)?;
    let host_part = after_scheme.split('/').next().unwrap_or("");
    if host_part.is_empty() || base_url.chars().any(char::is_whitespace) {
        return Err(ProviderFormError::UrlHost);
    }

    let api_key = if editing_id.is_some() && raw_api_key.trim().is_empty() {
        None
    } else {
        Some(validate_api_key_input(raw_api_key)?)
    };
    let default_model = {
        let trimmed = raw_default_model.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };

    Ok(CustomProviderDraft {
        id: id.to_owned(),
        base_url: base_url.to_owned(),
        api_key,
        default_model,
    })
}

/// Heuristic check for embedding model IDs that might arrive without [`ModelKind::Embedding`].
pub fn is_embedding_model_id(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    lower.contains("embedding")
        || lower.contains("-embed")
        || lower.contains("/embed")
        || lower.contains("_embed")
        || lower.starts_with("embed")
}

/// Returns `true` when `model` is a live chat model suitable for session onboarding.
pub fn is_first_run_chat_model(model: &ModelInfo) -> bool {
    model.kind == ModelKind::Chat && !is_embedding_model_id(&model.route.model)
}

/// Live chat models belonging to `provider_id` (preferring exact provider match over aliases).
pub fn first_run_provider_chat_models<'a>(
    models: &'a [ModelInfo],
    provider_id: &str,
) -> Vec<&'a ModelInfo> {
    let exact: Vec<&ModelInfo> = models
        .iter()
        .filter(|m| {
            is_first_run_chat_model(m) && m.route.provider.eq_ignore_ascii_case(provider_id)
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    models
        .iter()
        .filter(|m| {
            is_first_run_chat_model(m) && provider_matches_id(&m.route.provider, provider_id)
        })
        .collect()
}

/// Number of live chat models available for `provider_id`.
pub fn count_first_run_chat_models(models: &[ModelInfo], provider_id: &str) -> usize {
    first_run_provider_chat_models(models, provider_id).len()
}

/// Chooses the session model after onboarding provider selection strictly from live chat models.
/// Never falls back to static defaults or models absent from the live catalog.
pub fn pick_first_run_chat_model(
    models: &[ModelInfo],
    provider_id: &str,
    config: &Config,
) -> Option<ModelRoute> {
    let live = first_run_provider_chat_models(models, provider_id);
    if live.is_empty() {
        return None;
    }
    if let Some(default_route) = config.default_route()
        && let Some(matched) = live.iter().find(|m| m.route == default_route)
    {
        return Some(matched.route.clone());
    }
    if let Some(prov_default) = config
        .providers
        .get(provider_id)
        .and_then(|p| p.default_model.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Some(matched) = live
            .iter()
            .find(|m| m.route.model.eq_ignore_ascii_case(prov_default))
    {
        return Some(matched.route.clone());
    }
    live.first().map(|m| m.route.clone())
}

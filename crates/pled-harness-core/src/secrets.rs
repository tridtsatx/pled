//! Pled Harness's own secrets — provider API keys, stored logins, MCP auth — kept out
//! of every tool result and process output in any permission mode.
//!
//! The values live in the daemon-wide [`pled_harness_exec::Redactor`] (owned by the
//! task manager, which redacts process output as it is read). The core fills it
//! at start and whenever provider config or credentials (re)load —
//! [`crate::core::Core::refresh_secrets`] — and [`redact_tool_result`] is the one
//! place every `Tool::call` result passes (`turn::tools::call_bounded`) before it
//! reaches history, the store, the clients, the hooks or the model.

use std::borrow::Cow;
use std::collections::BTreeMap;

use pled_harness_auth::store::AuthStore;
use pled_harness_exec::SecretSet;
use pled_harness_tools::{ToolError, ToolOutput};
use pled_harness_types::Config;

/// The values the daemon holds while `config` and `auth` are current.
pub(crate) fn secret_set(config: &Config, auth: &AuthStore) -> SecretSet {
    let mut found: Vec<(String, String)> = Vec::new();
    for (id, provider) in &config.providers {
        if let Some(key) = &provider.api_key {
            found.push((format!("{id} api key"), key.clone()));
        }
        if let Some(var) = &provider.api_key_env
            && let Ok(key) = std::env::var(var.trim())
        {
            found.push((format!("{id} api key"), key));
        }
        push_headers(&mut found, id, &provider.headers);
    }
    // A builtin provider is live on its environment variable alone.
    for builtin in pled_harness_provider::builtin_providers() {
        if let Some(key) = builtin.env_key() {
            found.push((format!("{} api key", builtin.id), key));
        }
    }
    for (provider, account) in auth.all_accounts() {
        found.push((format!("{provider} access token"), account.access.clone()));
        if let Some(refresh) = &account.refresh {
            found.push((format!("{provider} refresh token"), refresh.clone()));
        }
    }
    for (name, server) in &config.mcp.servers {
        let owner = format!("mcp {name}");
        push_headers(&mut found, &owner, &server.headers);
        for (var, value) in &server.env {
            if names_a_secret(var) {
                found.push((format!("{owner} {var}"), value.clone()));
            }
        }
    }
    SecretSet::new(found)
}

/// Whether a header or environment variable name says its value is a secret
/// (`Authorization`, `X-Api-Key`, `GITHUB_TOKEN`). Only named secrets count:
/// redacting `NODE_ENV=production` would cut the word out of every output.
fn names_a_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "auth",
        "key",
        "token",
        "secret",
        "passw",
        "credential",
        "cookie",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// Secret headers, whole and without their scheme (`Bearer <token>` prints
/// as the bare token as often as not).
fn push_headers(
    found: &mut Vec<(String, String)>,
    owner: &str,
    headers: &BTreeMap<String, String>,
) {
    for (name, value) in headers {
        if !names_a_secret(name) {
            continue;
        }
        let what = format!("{owner} {name} header");
        if let Some((_, credential)) = value.trim().rsplit_once(' ') {
            found.push((what.clone(), credential.to_string()));
        }
        found.push((what, value.clone()));
    }
}

/// A tool's result with every known secret replaced by its label: the text the
/// model, the transcript and the hooks get, and the messages of its errors.
pub(crate) fn redact_tool_result(
    secrets: &SecretSet,
    result: Result<ToolOutput, ToolError>,
) -> Result<ToolOutput, ToolError> {
    if secrets.is_empty() {
        return result;
    }
    match result {
        Ok(mut output) => {
            if let Cow::Owned(redacted) = secrets.redact(&output.content) {
                // A replacement may span lines and changes their byte positions.
                // Never acknowledge the original contents of a redacted result.
                output.reads = Default::default();
                output.content = redacted;
            }
            output.preview = secrets.redact_owned(output.preview);
            output.title = secrets.redact_owned(output.title);
            Ok(output)
        }
        Err(ToolError::InvalidInput(message)) => {
            Err(ToolError::InvalidInput(secrets.redact_owned(message)))
        }
        Err(ToolError::Denied(message)) => Err(ToolError::Denied(secrets.redact_owned(message))),
        Err(ToolError::Failed(message)) => Err(ToolError::Failed(secrets.redact_owned(message))),
        Err(ToolError::Cancelled) => Err(ToolError::Cancelled),
        // An io error usually carries the OS's own text; one built from a
        // message that holds a secret is reported as that message, redacted.
        Err(ToolError::Io(error)) => match secrets.redact(&error.to_string()) {
            Cow::Borrowed(_) => Err(ToolError::Io(error)),
            Cow::Owned(message) => Err(ToolError::Failed(format!("io: {message}"))),
        },
    }
}

/// Refuse a call whose input quotes a redaction label. The model only ever
/// saw the label, so writing it anywhere — `write` over `providers.toml`, a
/// heredoc in `bash` — would replace the secret with the label.
pub(crate) fn refuse_labelled_input(
    secrets: &SecretSet,
    input: &serde_json::Value,
) -> Result<(), ToolError> {
    match label_in_value(secrets, input) {
        None => Ok(()),
        Some(label) => Err(ToolError::invalid(format!(
            "{label} stands in for a secret Pled Harness holds; the value itself is not available \
             to you, and writing the label would replace the secret. Leave that value as it \
             is, or ask the user to change it."
        ))),
    }
}

fn label_in_value<'a>(secrets: &'a SecretSet, value: &serde_json::Value) -> Option<&'a str> {
    match value {
        serde_json::Value::String(text) => secrets.label_in(text),
        serde_json::Value::Array(items) => items.iter().find_map(|v| label_in_value(secrets, v)),
        serde_json::Value::Object(fields) => {
            fields.values().find_map(|v| label_in_value(secrets, v))
        }
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => None,
    }
}

impl crate::core::Core {
    /// Rebuild the redacted set from `config` and `auth`, as they are on disk
    /// now — also when the providers fail to load from them: the file still
    /// holds the keys.
    pub(crate) fn refresh_secrets(&self, config: &Config, auth: &AuthStore) {
        let set = secret_set(config, auth);
        log::debug!("secret redaction: {} value(s)", set.len());
        self.deps.tasks.redactor().set(set);
    }

    /// Fill the set and keep it current while the provider registry rotates
    /// stored logins on its own (an OAuth refresh writes a new token).
    pub(crate) fn watch_secrets(self: &std::sync::Arc<Self>) {
        // The files these values come from are secret reads (Build and Auto
        // ask, Plan denies) wherever this daemon keeps them.
        pled_harness_risk::own_secrets::register([
            self.deps.paths.providers_file(),
            self.deps.paths.auth_file(),
            self.deps.paths.state_dir.join("remote").join("host.key"),
            self.deps
                .paths
                .state_dir
                .join("remote")
                .join("devices.json"),
        ]);
        pled_harness_risk::own_secrets::register_remotes_dir(
            self.deps.paths.state_dir.join("remotes"),
        );
        self.refresh_secrets(&self.config(), &self.load_auth_store());
        let weak = std::sync::Arc::downgrade(self);
        self.deps
            .providers
            .on_credentials_saved(std::sync::Arc::new(move |auth: &AuthStore| {
                if let Some(core) = weak.upgrade() {
                    core.refresh_secrets(&core.config(), auth);
                }
            }));
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod secrets_tests;

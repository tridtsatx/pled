//! The `pled-setup.toml` format: strict parsing, validation, masking and the
//! human summary shown before anything is applied.
//!
//! ```toml
//! version = 1
//!
//! [[providers]]
//! id = "opencode-go"
//! api_key = "sk-..."
//!
//! [defaults]
//! model = "opencode-go/kimi-k2.5"
//! effort = "high"
//!
//! [ui]
//! theme = "graphite"
//! show_thinking = true
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::fs;
use std::path::Path;

use pled_harness_auth::catalog::{self, AuthKind, LoginProvider};
use pled_harness_i18n::t;
use pled_harness_types::config::allowlist;
use pled_harness_types::{
    DEFAULT_GUI_THEME, Effort, LIGHT_GUI_THEME, ModelRoute, PROVIDER_MAX_CHARS,
};
use serde::{Deserialize, Serialize};

use crate::SetupError;

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod bundle_tests;

/// The one format version this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
/// Cap on a setup file, armored or not, on disk or downloaded.
pub const MAX_BUNDLE_BYTES: usize = 64 * 1024;
/// More than the catalog has API-key providers; a longer list is not a real setup.
const MAX_PROVIDERS: usize = 16;
const MAX_KEY_CHARS: usize = 1024;
const MAX_URL_CHARS: usize = 512;
const MAX_MODEL_CHARS: usize = 200;
const MAX_ALLOWED_MODELS: usize = 64;
const MAX_THEME_CHARS: usize = 64;

/// A whole setup file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<ProviderKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Defaults>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelsPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiPrefs>,
}

/// Non-secret endpoint URLs carried alongside a `devin` account entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderExtra {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_server_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devin_webapp_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devin_api_url: Option<String>,
}

impl ProviderExtra {
    pub fn is_empty(&self) -> bool {
        self.api_server_url.is_none()
            && self.devin_webapp_host.is_none()
            && self.devin_api_url.is_none()
    }

    pub fn to_map(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        if let Some(url) = &self.api_server_url {
            map.insert("api_server_url".to_owned(), url.clone());
        }
        if let Some(url) = &self.devin_webapp_host {
            map.insert("devin_webapp_host".to_owned(), url.clone());
        }
        if let Some(url) = &self.devin_api_url {
            map.insert("devin_api_url".to_owned(), url.clone());
        }
        map
    }
}

/// One API key (or Devin session credential) for one catalog provider.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderKey {
    pub id: String,
    pub api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<ProviderExtra>,
}

/// `Debug` masks the key, so a bundle can be logged or asserted on safely.
impl fmt::Debug for ProviderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderKey")
            .field("id", &self.id)
            .field("api_key", &mask_key(&self.api_key))
            .field("extra", &self.extra)
            .finish()
    }
}

/// Model restrictions (`config.toml`: `[provider] allowed_models`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelsPolicy {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
}

impl ModelsPolicy {
    pub fn is_empty(&self) -> bool {
        self.allowed.is_empty()
    }
}

/// Default model route and reasoning effort for new sessions (`prefs.toml`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

impl Defaults {
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }
}

/// Share only built-in themes: a user theme file does not exist on the other side.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_thinking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beginner_mode: Option<bool>,
}

impl UiPrefs {
    pub fn is_empty(&self) -> bool {
        self.theme.is_none() && self.show_thinking.is_none() && self.beginner_mode.is_none()
    }
}

pub(crate) fn is_builtin_theme(name: &str) -> bool {
    matches!(name, DEFAULT_GUI_THEME | LIGHT_GUI_THEME | "pled-dark")
}

/// The catalog provider `id` (canonical id or alias) names, when its credential can
/// travel in a setup file: API-key providers (except `custom`, which needs a local
/// base URL) plus `devin` as an explicit exception. Other OAuth and CLI sign-ins
/// remain personal and cannot be exported.
pub fn shareable_provider(id: &str) -> Option<&'static LoginProvider> {
    catalog::find(id)
        .filter(|p| (p.auth_kind == AuthKind::ApiKey && p.id != "custom") || p.id == "devin")
}

const HEADER: &str = "\
# pled setup file. It contains live API keys: send it privately, delete it after use.
# Drag and drop this .toml file into Pled Harness, or run:  pled setup <this file or its https:// URL>
";

/// What [`detect_setup_file`] found at a dropped or chosen `.toml` path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetectedSetup {
    /// Valid plaintext setup bundle ready to apply.
    Plain(Bundle),
    /// Age-encrypted armor text (leading comments stripped) needing a passphrase.
    Encrypted(String),
}

const SETUP_HEADER_MARKERS: &[&str] = &[
    "pled setup",
    "pled-setup",
    "pled harness setup",
    "сетап для пледа",
];

fn has_toml_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
}

fn has_setup_header(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(comment) = trimmed.strip_prefix('#') else {
            break;
        };
        let lower = comment.to_lowercase();
        if SETUP_HEADER_MARKERS.iter().any(|m| lower.contains(m)) {
            return true;
        }
    }
    false
}

fn strip_leading_comments(text: &str) -> &str {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    loop {
        let line_end = rest.find('\n').map_or(rest.len(), |i| i + 1);
        let line = rest[..line_end].trim();
        if line.is_empty() || line.starts_with('#') {
            if line_end == 0 {
                break;
            }
            rest = &rest[line_end..];
        } else {
            break;
        }
    }
    rest
}

fn read_small_toml_utf8(path: &Path) -> Option<String> {
    if !has_toml_extension(path) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BUNDLE_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() > MAX_BUNDLE_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Fast synchronous sniff for drag-and-drop: returns `true` when `path` is a small `.toml`
/// file carrying a Pled setup header comment or an age-encrypted setup payload.
pub fn is_setup_file_candidate(path: &Path) -> bool {
    let Some(text) = read_small_toml_utf8(path) else {
        return false;
    };
    has_setup_header(&text) || crate::crypto::is_encrypted(strip_leading_comments(&text))
}

/// Inspects `path` as a potential Pled setup `.toml` file.
///
/// - Returns `Ok(None)` for non-`.toml` files, directories, oversized files, or normal `.toml`
///   files without a Pled setup header comment (so e.g. `Cargo.toml` passes through untouched).
/// - Returns `Ok(Some(DetectedSetup::Encrypted(armor)))` when the body (after optional leading
///   comments) is age-encrypted armor.
/// - Returns `Ok(Some(DetectedSetup::Plain(bundle)))` when the setup header is present and the
///   bundle parses cleanly, or `Err(SetupError)` if a file *with* the setup header is invalid
///   (so a broken setup file containing API keys is never attached to chat).
pub fn detect_setup_file(path: &Path) -> Result<Option<DetectedSetup>, SetupError> {
    if !has_toml_extension(path) {
        return Ok(None);
    }
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(_) => return Ok(None),
    };
    if !meta.is_file() || meta.len() > MAX_BUNDLE_BYTES as u64 {
        return Ok(None);
    }
    let text = crate::source::read_path(path)?;
    let body = strip_leading_comments(&text);
    if crate::crypto::is_encrypted(body) {
        return Ok(Some(DetectedSetup::Encrypted(body.to_owned())));
    }
    if !has_setup_header(&text) {
        return Ok(None);
    }
    let bundle = Bundle::parse(&text)?;
    Ok(Some(DetectedSetup::Plain(bundle)))
}

impl Bundle {
    /// Parse and validate a plaintext setup file. Unknown keys anywhere are errors,
    /// and provider ids are normalized to their canonical form.
    pub fn parse(text: &str) -> Result<Self, SetupError> {
        if text.len() > MAX_BUNDLE_BYTES {
            return Err(SetupError::TooLarge {
                max: MAX_BUNDLE_BYTES,
            });
        }
        // `message()` and not `to_string()`: the latter quotes the offending source
        // line, which may be the one holding a key.
        let mut table: toml::Table =
            toml::from_str(text).map_err(|e| SetupError::Invalid(e.message().to_owned()))?;
        // Version first, so a newer file asks for an update instead of failing on a
        // key this build does not know yet.
        match table.get("version") {
            Some(toml::Value::Integer(v)) if *v == i64::from(SCHEMA_VERSION) => {}
            Some(toml::Value::Integer(v)) => return Err(SetupError::Version { found: *v }),
            Some(_) | None => {
                return Err(SetupError::Invalid(format!(
                    "missing `version = {SCHEMA_VERSION}`"
                )));
            }
        }
        // Previous v1 exports included these preferences. Ignore only values
        // the old schema accepted; all other unknown or malformed fields fail.
        if let Some(ui) = table.get_mut("ui").and_then(toml::Value::as_table_mut) {
            if matches!(ui.get("vim"), Some(toml::Value::Boolean(_))) {
                ui.remove("vim");
            }
            if ui
                .get("theme")
                .and_then(toml::Value::as_str)
                .is_some_and(pled_harness_config::theme::is_retired_palette)
            {
                ui.remove("theme");
            }
        }
        let mut bundle: Bundle = table
            .try_into()
            .map_err(|e: toml::de::Error| SetupError::Invalid(e.message().to_owned()))?;
        bundle.validate()?;
        Ok(bundle)
    }

    /// The file text: a warning header plus the TOML.
    pub fn to_toml(&self) -> Result<String, SetupError> {
        let body = toml::to_string(self).map_err(|e| SetupError::Invalid(e.to_string()))?;
        Ok(format!("{HEADER}\n{body}"))
    }

    /// Check every field and normalize provider ids. Error messages echo a value
    /// only after it passed the character check, so a hostile file cannot put
    /// terminal escapes on the screen.
    pub fn validate(&mut self) -> Result<(), SetupError> {
        let invalid = |msg: String| Err(SetupError::Invalid(msg));
        if self.version != SCHEMA_VERSION {
            return Err(SetupError::Version {
                found: i64::from(self.version),
            });
        }
        let defaults_empty = self.defaults.as_ref().is_none_or(Defaults::is_empty);
        let models_empty = self.models.as_ref().is_none_or(ModelsPolicy::is_empty);
        let ui_empty = self.ui.as_ref().is_none_or(UiPrefs::is_empty);
        if self.providers.is_empty() && defaults_empty && models_empty && ui_empty {
            return invalid("it sets nothing (no providers, defaults, models or ui)".to_owned());
        }
        if self.providers.len() > MAX_PROVIDERS {
            return invalid(format!("more than {MAX_PROVIDERS} providers"));
        }

        let mut seen = BTreeSet::new();
        for entry in &mut self.providers {
            if !is_plain(&entry.id, PROVIDER_MAX_CHARS) {
                return invalid(
                    "a provider id is empty, too long or has invalid characters".into(),
                );
            }
            let Some(desc) = shareable_provider(&entry.id) else {
                return invalid(format!(
                    "'{}' cannot be shared in a setup file (only API-key providers and devin are supported)",
                    entry.id
                ));
            };
            if !seen.insert(desc.id) {
                return invalid(format!("provider '{}' is listed twice", desc.id));
            }
            entry.id = desc.id.to_owned();
            let key = entry.api_key.trim();
            if !is_plain(key, MAX_KEY_CHARS) {
                return invalid(format!(
                    "the API key for '{}' is empty, longer than {MAX_KEY_CHARS} characters or contains spaces",
                    desc.id
                ));
            }
            entry.api_key = key.to_owned();
            validate_provider_extra(desc.id, &mut entry.extra)?;
        }

        if let Some(models) = &mut self.models {
            validate_models_policy(models)?;
        }
        if let Some(model) = self.defaults.as_ref().and_then(|d| d.model.as_deref()) {
            validate_model(model)?;
            if let Some(models) = &self.models
                && !models.is_empty()
                && let Some(route) = ModelRoute::parse_lossy(model)
                && !allowlist::is_model_allowed(&models.allowed, &route)
            {
                return invalid(format!(
                    "default model '{model}' is not included in [models].allowed"
                ));
            }
        }
        if let Some(theme) = self.ui.as_ref().and_then(|u| u.theme.as_deref()) {
            if !is_plain(theme, MAX_THEME_CHARS) {
                return invalid(
                    "the theme name is empty, too long or has invalid characters".into(),
                );
            }
            if !is_builtin_theme(theme) {
                return invalid(format!("'{theme}' is not a built-in theme"));
            }
        }
        Ok(())
    }
}

/// Validate `[[providers]]` `extra`: allowed only on `devin`, every URL must be `https://`.
fn validate_provider_extra(
    provider_id: &str,
    extra: &mut Option<ProviderExtra>,
) -> Result<(), SetupError> {
    let Some(fields) = extra.as_mut() else {
        return Ok(());
    };
    if fields.is_empty() {
        *extra = None;
        return Ok(());
    }
    if provider_id != "devin" {
        return Err(SetupError::Invalid(format!(
            "extra fields are only allowed for 'devin', not '{provider_id}'"
        )));
    }
    for (name, slot) in [
        ("api_server_url", &mut fields.api_server_url),
        ("devin_webapp_host", &mut fields.devin_webapp_host),
        ("devin_api_url", &mut fields.devin_api_url),
    ] {
        if let Some(raw) = slot.as_deref() {
            let trimmed = raw.trim();
            if !is_plain(trimmed, MAX_URL_CHARS) {
                return Err(SetupError::Invalid(format!(
                    "devin extra '{name}' is empty, too long or has invalid characters"
                )));
            }
            let parsed = url::Url::parse(trimmed).map_err(|_| {
                SetupError::Invalid(format!("devin extra '{name}' is not a valid URL"))
            })?;
            if parsed.scheme() != "https" || parsed.host_str().is_none() {
                return Err(SetupError::Invalid(format!(
                    "devin extra '{name}' must be an https:// URL"
                )));
            }
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return Err(SetupError::Invalid(format!(
                    "devin extra '{name}' must not contain credentials"
                )));
            }
            *slot = Some(trimmed.to_owned());
        }
    }
    Ok(())
}

/// Validate `[models] allowed`: each entry must be `provider/model` or `provider/*`
/// with a canonical catalog provider id.
fn validate_models_policy(models: &mut ModelsPolicy) -> Result<(), SetupError> {
    if models.allowed.len() > MAX_ALLOWED_MODELS {
        return Err(SetupError::Invalid(format!(
            "more than {MAX_ALLOWED_MODELS} entries in [models].allowed"
        )));
    }
    for entry in &mut models.allowed {
        let trimmed = entry.trim();
        if !is_plain(trimmed, MAX_MODEL_CHARS) {
            return Err(SetupError::Invalid(format!(
                "an entry in [models].allowed is empty, longer than {MAX_MODEL_CHARS} characters or contains spaces"
            )));
        }
        let clean = allowlist::validate_entry(trimmed).map_err(SetupError::Invalid)?;
        let Some((provider, _)) = clean.split_once('/') else {
            return Err(SetupError::Invalid(format!(
                "allowed model '{clean}' must look like provider/model or provider/*"
            )));
        };
        match catalog::find(provider) {
            Some(desc) if desc.id == provider => {}
            Some(desc) => {
                return Err(SetupError::Invalid(format!(
                    "allowed model '{clean}': write the provider as '{}'",
                    desc.id
                )));
            }
            None => {
                return Err(SetupError::Invalid(format!(
                    "allowed model '{clean}': unknown provider '{provider}'"
                )));
            }
        }
        *entry = clean;
    }
    Ok(())
}

/// `provider/model` with a catalog provider id; the model part is free-form.
fn validate_model(model: &str) -> Result<(), SetupError> {
    if !is_plain(model, MAX_MODEL_CHARS) {
        return Err(SetupError::Invalid(format!(
            "the default model is empty, longer than {MAX_MODEL_CHARS} characters or contains spaces"
        )));
    }
    let Some(route) = ModelRoute::parse_lossy(model) else {
        return Err(SetupError::Invalid(format!(
            "default model '{model}' must look like provider/model"
        )));
    };
    match catalog::find(&route.provider) {
        Some(desc) if desc.id == route.provider => Ok(()),
        Some(desc) => Err(SetupError::Invalid(format!(
            "default model '{model}': write the provider as '{}'",
            desc.id
        ))),
        None => Err(SetupError::Invalid(format!(
            "default model '{model}': unknown provider '{}'",
            route.provider
        ))),
    }
}

/// Non-empty, at most `max` chars, no whitespace or control characters.
fn is_plain(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.chars().count() <= max
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `sk-…abcd`: a short vendor prefix (letters then `-`/`_`) and the last four
/// characters, only for keys long enough that this leaves most of them hidden.
pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() < 12 {
        return "…".to_owned();
    }
    let prefix_len = chars
        .iter()
        .take(7)
        .position(|c| *c == '-' || *c == '_')
        .filter(|&sep| sep > 0 && chars[..sep].iter().all(char::is_ascii_alphabetic))
        .map_or(0, |sep| sep + 1);
    let prefix: String = chars[..prefix_len].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}…{tail}")
}

/// What applying `bundle` will change, as shown before the `Apply?` question.
/// `current_model` is the receiver's default route, if any.
pub fn render_summary(bundle: &Bundle, current_model: Option<&str>) -> String {
    render_summary_with_context(bundle, current_model, &[])
}

/// Like [`render_summary`], also showing whether `[models] allowed` replaces an
/// existing non-empty allowlist on the receiving machine.
pub fn render_summary_with_context(
    bundle: &Bundle,
    current_model: Option<&str>,
    current_allowed: &[String],
) -> String {
    let mut out = format!("{}\n", t!("cli-setup-summary-heading"));
    for entry in &bundle.providers {
        let name = shareable_provider(&entry.id).map_or(entry.id.as_str(), |p| p.display_name);
        let action = if entry.id == "devin" {
            t!("cli-setup-summary-add-account")
        } else {
            t!("cli-setup-summary-add-key")
        };
        let _ = writeln!(
            out,
            "  {}",
            t!(
                "cli-setup-summary-provider",
                action = action,
                name = name,
                id = &entry.id,
                masked = mask_key(&entry.api_key)
            )
        );
    }
    if let Some(defaults) = &bundle.defaults {
        if let Some(model) = &defaults.model {
            let line = match current_model {
                Some(current) if current != model => t!(
                    "cli-setup-summary-default-model-replaces",
                    model = model,
                    current = current
                ),
                Some(_) | None => t!("cli-setup-summary-default-model", model = model),
            };
            let _ = writeln!(out, "  {line}");
        }
        if let Some(effort) = defaults.effort {
            let _ = writeln!(
                out,
                "  {}",
                t!(
                    "cli-setup-summary-default-effort",
                    effort = effort.to_string()
                )
            );
        }
    }
    if let Some(models) = &bundle.models
        && !models.is_empty()
    {
        let allowed = models.allowed.join(", ");
        let line = if !current_allowed.is_empty() && current_allowed != models.allowed.as_slice() {
            t!(
                "cli-setup-summary-allowed-models-replaces",
                models = &allowed,
                current = current_allowed.join(", ")
            )
        } else {
            t!("cli-setup-summary-allowed-models", models = &allowed)
        };
        let _ = writeln!(out, "  {line}");
    }
    if let Some(ui) = &bundle.ui {
        if let Some(theme) = &ui.theme {
            let _ = writeln!(out, "  {}", t!("cli-setup-summary-theme", theme = theme));
        }
        if let Some(on) = ui.show_thinking {
            let _ = writeln!(
                out,
                "  {}",
                t!("cli-setup-summary-show-thinking", value = on_off(on))
            );
        }
    }
    out
}

pub(crate) fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

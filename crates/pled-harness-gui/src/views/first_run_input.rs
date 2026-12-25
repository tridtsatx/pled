//! Data types and input builders for [`super::FirstRunView`].

use std::path::{Path, PathBuf};

use gpui::SharedString;
use pled_harness_i18n::t;
use pled_harness_types::{AuthState, ProviderAuthInfo, TelemetryStatus};

use super::provider_auth_logic::{FREE_PROVIDER_ID, FREE_PROVIDER_NAME};

/// Providers visible before "More providers" is expanded (the free tier is always among them).
pub const VISIBLE_PROVIDERS: usize = 4;

/// Provider sign-in option shown in Step 1 when no provider is configured yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstRunProviderOption {
    pub id: String,
    pub display_name: SharedString,
    pub label: SharedString,
    pub auth_kind: String,
    pub is_custom_endpoint: bool,
}

impl FirstRunProviderOption {
    fn free_tier() -> Self {
        Self {
            id: FREE_PROVIDER_ID.to_owned(),
            display_name: FREE_PROVIDER_NAME.into(),
            label: t!("settings-first-run-input-provider-free-button").into(),
            auth_kind: "free".to_owned(),
            is_custom_endpoint: false,
        }
    }

    fn label_for(id: &str, display_name: &str, auth_kind: &str) -> SharedString {
        if id.eq_ignore_ascii_case(FREE_PROVIDER_ID) || auth_kind == "free" {
            SharedString::from(t!("settings-first-run-input-provider-free-button"))
        } else if auth_kind == "api_key" {
            SharedString::from(t!(
                "settings-first-run-input-provider-api-key-button",
                provider = display_name
            ))
        } else {
            SharedString::from(t!(
                "settings-first-run-input-provider-sign-in-button",
                provider = display_name
            ))
        }
    }

    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                id: "openai".to_owned(),
                display_name: "OpenAI".into(),
                label: t!(
                    "settings-first-run-input-provider-sign-in-button",
                    provider = "OpenAI"
                )
                .into(),
                auth_kind: "oauth".to_owned(),
                is_custom_endpoint: false,
            },
            Self {
                id: "openrouter".to_owned(),
                display_name: "OpenRouter".into(),
                label: t!(
                    "settings-first-run-input-provider-api-key-button",
                    provider = "OpenRouter"
                )
                .into(),
                auth_kind: "api_key".to_owned(),
                is_custom_endpoint: false,
            },
            Self::free_tier(),
            Self {
                id: "custom".to_owned(),
                display_name: "Custom".into(),
                label: t!("settings-first-run-input-provider-custom-endpoint-button").into(),
                auth_kind: "api_key".to_owned(),
                is_custom_endpoint: true,
            },
        ]
    }
}

/// Connected provider summary shown when Step 1 is complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstRunSelectedProvider {
    pub id: String,
    pub name: SharedString,
    pub available_models: Option<usize>,
}

/// Suggested project folder entry shown in Step 2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstRunFolderOption {
    pub path: PathBuf,
    pub display_path: SharedString,
    pub is_git_repo: bool,
    pub branch: Option<SharedString>,
}

impl FirstRunFolderOption {
    pub fn new(path: impl Into<PathBuf>, is_git_repo: bool) -> Self {
        let path = path.into();
        let display_path = SharedString::from(compact_home_path(&path));
        Self {
            path,
            display_path,
            is_git_repo,
            branch: None,
        }
    }

    pub fn branch(mut self, branch: impl Into<SharedString>) -> Self {
        self.branch = Some(branch.into());
        self
    }
}

/// Detected third-party agent config offered in optional Step 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstRunImportSource {
    pub id: String,
    pub name: SharedString,
    pub summary: SharedString,
    pub imported: bool,
}

/// Caller-supplied state snapshot for [`super::FirstRunView`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirstRunInput {
    /// Always-visible options: the top providers, the free tier, and the custom endpoint last.
    pub provider_options: Vec<FirstRunProviderOption>,
    /// Every other provider the daemon reports (sorted by name), behind "More providers".
    pub more_provider_options: Vec<FirstRunProviderOption>,
    pub external_cli_providers: Vec<ProviderAuthInfo>,
    pub selected_provider: Option<FirstRunSelectedProvider>,
    pub folder_options: Vec<FirstRunFolderOption>,
    pub selected_folder: Option<PathBuf>,
    pub import_sources: Vec<FirstRunImportSource>,
    /// Whether this window drives a remote host; its telemetry controls are not shown.
    pub remote: bool,
    /// The local daemon's current status; never populated for a remote window.
    pub telemetry_status: Option<Box<TelemetryStatus>>,
    /// `[telemetry] enabled`: the optional "Help improve Pled Harness" switch.
    pub telemetry_enabled: bool,
    /// `[telemetry] heartbeat`: the "active installs" count, on unless the user turned it off.
    pub heartbeat_enabled: bool,
    /// `[ui] beginner_mode`: simplified interface offered on first run.
    pub beginner_mode: bool,
    pub config_notice: Option<String>,
}

impl FirstRunInput {
    /// Only the current local status supplies a report URL; opt-out hides it immediately.
    pub(crate) fn telemetry_page_url(&self) -> Option<&str> {
        if self.remote || !self.telemetry_enabled {
            return None;
        }
        self.telemetry_status
            .as_deref()
            .filter(|status| status.enabled)
            .and_then(|status| status.page_url.as_deref())
            .filter(|url| !url.trim().is_empty())
    }

    pub(crate) fn update_snapshot(&mut self, mut input: Self) {
        // Unrelated snapshots can predate a switch click; a new daemon status is authoritative.
        if !input.remote && input.telemetry_status == self.telemetry_status {
            input.telemetry_enabled = self.telemetry_enabled;
        }
        input.heartbeat_enabled = self.heartbeat_enabled;
        input.beginner_mode = self.beginner_mode;
        *self = input;
    }

    /// Builds an input snapshot seeded from runtime provider auth entries.
    pub fn from_auth_providers(
        auth_providers: &[ProviderAuthInfo],
        folder_options: Vec<FirstRunFolderOption>,
        import_sources: Vec<FirstRunImportSource>,
    ) -> Self {
        // Unauthenticated local endpoints (e.g. Ollama / LM Studio) report `AuthState::Configured`
        // unconditionally; only count authenticated/keyed providers or the free `opencode` tier.
        let selected_provider = auth_providers
            .iter()
            .find(|p| {
                matches!(p.state, AuthState::Configured)
                    && (p.auth_kind != "local" || p.id.eq_ignore_ascii_case(FREE_PROVIDER_ID))
            })
            .map(|p| FirstRunSelectedProvider {
                id: p.id.clone(),
                name: SharedString::from(p.display_name.clone()),
                available_models: None,
            });

        let external_cli_providers: Vec<ProviderAuthInfo> = auth_providers
            .iter()
            .filter(|p| p.auth_kind == "external_cli")
            .cloned()
            .collect();

        let mut unconfigured: Vec<&ProviderAuthInfo> = auth_providers
            .iter()
            .filter(|p| {
                !matches!(p.state, AuthState::Configured)
                    && p.auth_kind != "local"
                    && p.auth_kind != "external_cli"
                    && p.id != "custom"
            })
            .collect();
        unconfigured.sort_by_key(|p| !p.recommended);

        let mut provider_options: Vec<FirstRunProviderOption> = unconfigured
            .into_iter()
            .map(|p| FirstRunProviderOption {
                id: p.id.clone(),
                display_name: SharedString::from(p.display_name.clone()),
                label: FirstRunProviderOption::label_for(&p.id, &p.display_name, &p.auth_kind),
                auth_kind: p.auth_kind.clone(),
                is_custom_endpoint: false,
            })
            .collect();
        let mut more_provider_options =
            provider_options.split_off(VISIBLE_PROVIDERS.min(provider_options.len()));
        let is_free = |p: &FirstRunProviderOption| p.id.eq_ignore_ascii_case(FREE_PROVIDER_ID);
        if !provider_options.iter().any(is_free) {
            // The free tier stays one click away: pull it out of the hidden list (or add it).
            let free = more_provider_options
                .iter()
                .position(is_free)
                .map(|ix| more_provider_options.remove(ix))
                .unwrap_or_else(FirstRunProviderOption::free_tier);
            provider_options.push(free);
        }
        more_provider_options.sort_by_cached_key(|p| p.display_name.to_lowercase());
        provider_options.push(FirstRunProviderOption {
            id: "custom".to_owned(),
            display_name: "Custom".into(),
            label: t!("settings-first-run-input-provider-custom-endpoint-button").into(),
            auth_kind: "api_key".to_owned(),
            is_custom_endpoint: true,
        });

        Self {
            provider_options,
            more_provider_options,
            external_cli_providers,
            selected_provider,
            folder_options,
            selected_folder: None,
            import_sources,
            remote: false,
            telemetry_status: None,
            telemetry_enabled: false,
            heartbeat_enabled: true,
            beginner_mode: false,
            config_notice: None,
        }
    }
}

/// Returns `true` when onboarding can finish: a folder is chosen. The provider is optional (the
/// start button then says it continues without one, and Settings → Providers connects one later).
pub fn is_first_run_ready(input: &FirstRunInput) -> bool {
    input.selected_folder.is_some()
}

/// Replaces `$HOME` prefix with `~` for clean path display.
pub fn compact_home_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rel) = raw.strip_prefix(&home)
    {
        if rel.is_empty() {
            return "~".to_owned();
        }
        if let Some(sub) = rel.strip_prefix('/') {
            return format!("~/{sub}");
        }
    }
    raw.into_owned()
}

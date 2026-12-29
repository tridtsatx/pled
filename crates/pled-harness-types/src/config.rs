//! Configuration structures (`~/.config/pled/config.toml`). Loading lives in
//! `pled-harness-config`; this module only defines the shape and defaults.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::ModelRoute;
use crate::pricing::Pricing;

pub mod allowlist;
mod compat;
mod context;
mod economy;
mod idle;
mod mcp_mode;
mod media;
mod network;
mod profiles;
mod provider;
mod remote;
mod roles;
mod runtime;
mod telemetry;
mod tools;
mod ui;
mod update;
mod voice;

pub use compat::*;
pub use context::*;
pub use economy::{DEFAULT_ECONOMY_QUOTA_WEIGHT, DEFAULT_ECONOMY_TIME_WEIGHT, EconomyConfig};
pub use idle::{DEFAULT_IDLE_WARM_FOR_SECS, IdleCacheConfig, IdleCacheMode, MIN_IDLE_TTL_SECS};
pub use mcp_mode::{DEFAULT_MCP_CLI_THRESHOLD_TOKENS, McpMode};
pub use media::{DEFAULT_VIDEO_DURATION_SECS, MediaConfig};
pub use network::*;
pub use profiles::{
    DEFAULT_KEEP_TURNS, DEFAULT_WHOLE_FILE_LINES, EditKind, ProfileOverride, ProfilesConfig,
    PruningKind,
};
pub use provider::*;
pub use remote::{DEFAULT_REMOTE_RELAY_URL, RemoteConfig};
pub use roles::{
    DEFAULT_GUI_THEME, GuiConfig, LIGHT_GUI_THEME, PrivacyConfig, RoleTier, RolesConfig,
};
pub use runtime::*;
pub use telemetry::{DEFAULT_TELEMETRY_URL, TelemetryConfig};
pub use tools::*;
pub use ui::*;
pub use update::{DEFAULT_UPDATE_BASE_URL, UpdateChannel, UpdateConfig};
pub use voice::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub provider: ProviderDefaults,
    pub providers: BTreeMap<String, ProviderConfig>,
    pub transports: TransportsConfig,
    /// Keyed by model id (without provider prefix).
    pub pricing: BTreeMap<String, Pricing>,
    pub ui: UiConfig,
    pub exec: ExecConfig,
    pub resources: ResourcesConfig,
    pub agents: AgentsConfig,
    pub limits: LimitsConfig,
    pub daemon: DaemonConfig,
    pub context: ContextConfig,
    pub permissions: PermissionsConfig,
    pub mcp: McpConfig,
    pub session: SessionConfig,
    pub plugins: PluginsConfig,
    pub skills: SkillsConfig,
    pub gui: GuiConfig,
    pub keys: KeysConfig,
    pub web: WebConfig,
    pub read: ReadConfig,
    pub hooks: HooksConfig,
    pub rules: RulesConfig,
    pub memory: MemoryConfig,
    /// `[network]`: DNS, address family and connection autotune of Pled Harness's own clients.
    pub network: NetworkConfig,
    /// `[remote]`: the relay link that lets paired devices control this daemon.
    pub remote: RemoteConfig,
    /// `[telemetry]`: opt-in anonymous usage statistics.
    pub telemetry: TelemetryConfig,
    /// `[update]`: release detection and automatic updating.
    pub update: UpdateConfig,
    /// `[voice]`: voice input capture and speech-to-text preferences.
    pub voice: VoiceConfig,
    /// `[media]`: image and video generation preferences.
    pub media: MediaConfig,
    /// Zero-data-retention routing (`zdr = "always" | "session" | "off"`).
    pub zdr: ZdrMode,
    /// `[privacy]`: the global ZDR-only switch.
    pub privacy: PrivacyConfig,
    /// `[roles]`: default model tier per helper role.
    pub roles: RolesConfig,
    /// `[profiles.<tier>]`: overrides of the harness profile per model tier.
    pub profiles: ProfilesConfig,
    /// `[tools.<name>]`: per-tool toggles. `enabled = false` removes the tool
    /// from the schema sent to the model — built-in names as well as plugin,
    /// skill and MCP `<server>__<tool>` names. Applied when the daemon wires
    /// its registries, so changes need a restart.
    pub tools: BTreeMap<String, ToolToggle>,
}

/// Canonical builtin provider IDs recognized by [`Config::default_route`],
/// including synthesized/external-CLI providers that require no `[providers.<id>]`
/// table in `config.toml`. Kept in 1:1 parity with `pled-harness-provider` by test.
pub const BUILTIN_PROVIDER_IDS: &[&str] = &[
    "alibaba",
    "alibaba-cn",
    "alibaba-coding-plan",
    "alibaba-coding-plan-cn",
    "alibaba-token-plan",
    "alibaba-token-plan-cn",
    "anthropic",
    "antigravity",
    "cerebras",
    "chutes",
    "claude-sub",
    "deepgram",
    "deepinfra",
    "deepseek",
    "devin",
    "elevenlabs",
    "fireworks-ai",
    "gemini",
    "groq",
    "huggingface",
    "kimi-code",
    "kimi-code-global",
    "lmstudio",
    "minimax",
    "minimax-cn",
    "minimax-coding-plan",
    "minimax-coding-plan-cn",
    "mistral",
    "moonshot",
    "nebius",
    "nvidia",
    "ollama",
    "ollama-cloud",
    "openai",
    "openai-api",
    "opencode",
    "opencode-go",
    "opencode-zen",
    "openrouter",
    "siliconflow",
    "siliconflow-cn",
    "stepfun-step-plan",
    "synthetic",
    "tencent-token-plan",
    "tencent-token-plan-intl",
    "togetherai",
    "volcengine-coding-plan",
    "xai",
    "zai",
    "zai-coding",
    "zhipuai",
    "zhipuai-coding-plan",
];

impl Config {
    /// Default route from `[provider].default`, parsed against configured and
    /// canonical builtin providers (so providers authenticated via `auth.json`
    /// or external CLIs resolve without requiring a `[providers.<id>]` section).
    pub fn default_route(&self) -> Option<ModelRoute> {
        self.default_route_with(BUILTIN_PROVIDER_IDS.iter().copied())
    }

    /// Default route from `[provider].default`, parsed against configured providers
    /// plus `extra_known`.
    pub fn default_route_with<'a>(
        &self,
        extra_known: impl IntoIterator<Item = &'a str>,
    ) -> Option<ModelRoute> {
        let raw = self.provider.default.as_deref()?;
        let fallback = self.default_provider();
        if let Some((prefix, _)) = raw.trim().split_once('/')
            && self.providers.contains_key(prefix)
        {
            return ModelRoute::parse(raw, self.providers.keys().map(String::as_str), fallback);
        }
        ModelRoute::parse(raw, extra_known, fallback)
    }

    /// Provider ids in the order a bare model name should try them: highest
    /// `priority` first, then the alphabetically first id.
    ///
    /// A single source of truth for provider ordering, so the CLI, the daemon
    /// and the registry cannot disagree about which provider a bare model id
    /// lands on. `BTreeMap` iteration is already alphabetical, so only the
    /// priority needs reordering — and only when it is actually set.
    pub fn provider_order(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.providers.keys().map(String::as_str).collect();
        if ids.iter().any(|id| self.providers[*id].priority != 0) {
            ids.sort_by(|a, b| {
                self.providers[*b]
                    .priority
                    .cmp(&self.providers[*a].priority)
                    .then_with(|| a.cmp(b))
            });
        }
        ids
    }

    /// The provider a bare model id belongs to: the highest-priority entry that
    /// names one in `default_model`.
    pub fn default_provider(&self) -> Option<&str> {
        self.provider_order()
            .into_iter()
            .find(|id| has_default_model(&self.providers[*id]))
    }

    pub fn pricing_for(&self, model: &str) -> Option<Pricing> {
        self.pricing.get(model).copied()
    }

    /// Whether `route` is allowed by `[provider] allowed_models`.
    pub fn is_model_allowed(&self, route: &ModelRoute) -> bool {
        self.provider.is_model_allowed(route)
    }

    /// Whether `name` is exposed to the model; tools without an entry are enabled.
    pub fn tool_enabled(&self, name: &str) -> bool {
        self.tools.get(name).map(|t| t.enabled).unwrap_or(true)
    }

    /// Names disabled via `[tools.<name>] enabled = false`.
    pub fn disabled_tool_names(&self) -> impl Iterator<Item = &str> {
        self.tools
            .iter()
            .filter(|(_, toggle)| !toggle.enabled)
            .map(|(name, _)| name.as_str())
    }
}

/// Whether `pcfg` names a usable `default_model`.
fn has_default_model(pcfg: &ProviderConfig) -> bool {
    pcfg.default_model().is_some()
}

/// Zero-data-retention mode (spec §3). `always` hard-locks the session to
/// ZDR-capable models; `session` lets each session choose; `off` disables it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZdrMode {
    Always,
    #[default]
    Session,
    Off,
}

impl ZdrMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Session => "session",
            Self::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "always" => Some(Self::Always),
            "session" => Some(Self::Session),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod config_tests;

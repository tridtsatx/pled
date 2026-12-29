//! `[roles]`, `[privacy]` and `[gui]`: which tier of model each helper role runs
//! on, the zero-data-retention switch, and the GUI's own settings.

use serde::{Deserialize, Serialize};

use crate::model::ModelTier;

/// The model a helper role runs on when no explicit model is configured for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleTier {
    /// The session's own model (what the role did before tiers existed).
    Session,
    Frontier,
    Standard,
    Flash,
    Nano,
}

impl RoleTier {
    pub const OPTIONS: &'static [&'static str] =
        &["session", "frontier", "standard", "flash", "nano"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Frontier => ModelTier::Frontier.as_str(),
            Self::Standard => ModelTier::Standard.as_str(),
            Self::Flash => ModelTier::Flash.as_str(),
            Self::Nano => ModelTier::Nano.as_str(),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        Self::OPTIONS
            .iter()
            .position(|name| name.eq_ignore_ascii_case(raw))
            .map(|at| match at {
                0 => Self::Session,
                1 => Self::Frontier,
                2 => Self::Standard,
                3 => Self::Flash,
                _ => Self::Nano,
            })
    }

    /// The tier to look for; `None` keeps the session's model.
    pub fn tier(self) -> Option<ModelTier> {
        match self {
            Self::Session => None,
            Self::Frontier => Some(ModelTier::Frontier),
            Self::Standard => Some(ModelTier::Standard),
            Self::Flash => Some(ModelTier::Flash),
            Self::Nano => Some(ModelTier::Nano),
        }
    }
}

/// Default tier per role. An explicit model for the role
/// (`context.compaction_model`, `session.title_model`, a spawn's `model`) wins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RolesConfig {
    /// Subagents that name no model.
    pub subagent: RoleTier,
    /// Session titles and other small service calls.
    pub title: RoleTier,
    /// The compaction summary; one tier up when the model's window cannot hold the input.
    pub compaction: RoleTier,
    /// Fusion's sidekick model.
    pub sidekick: RoleTier,
    /// Fast model that selects reasoning effort before each turn in `decider` auto-effort mode.
    pub effort_decider: RoleTier,
}

impl Default for RolesConfig {
    fn default() -> Self {
        Self {
            subagent: RoleTier::Flash,
            title: RoleTier::Nano,
            compaction: RoleTier::Flash,
            sidekick: RoleTier::Standard,
            effort_decider: RoleTier::Nano,
        }
    }
}

/// `[privacy]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    /// Hide models that are not zero-data-retention (unknown policy included) and
    /// refuse requests to them. Local providers always count as ZDR.
    pub zdr_only: bool,
}

/// `[gui]`: desktop appearance.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiConfig {
    /// GUI theme id (a builtin or a theme file); `None` is the default dark theme.
    pub theme: Option<String>,
}

/// The dark built-in theme the GUI starts on.
pub const DEFAULT_GUI_THEME: &str = "graphite";
/// The built-in light theme.
pub const LIGHT_GUI_THEME: &str = "pled-light";

impl GuiConfig {
    /// The theme the GUI shows.
    pub fn theme_name(&self) -> &str {
        self.theme.as_deref().unwrap_or(DEFAULT_GUI_THEME)
    }
}

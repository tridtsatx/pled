//! What a model can be used for: this session, and the model slots Pled Harness's
//! config has. The picker's Roles scope lists them with what holds each; Enter
//! on a model offers them in its strip. A config role is written to the config
//! file the way the settings page writes it, so the daemon picks it up.

use pled_harness_i18n::t;
use pled_harness_types::{ModelInfo, ModelKind, ModelRoute, ToastLevel};

use crate::keys::Action;
use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// This session's model (not persisted; the thinking level goes with it).
    Session,
    /// `provider.default`: the route new sessions start on.
    Default,
    Compaction,
    Title,
    Explain,
    /// The two halves of `ui.fusion`.
    Planner,
    Implementer,
}

impl Role {
    pub const ALL: [Role; 7] = [
        Role::Session,
        Role::Default,
        Role::Compaction,
        Role::Title,
        Role::Explain,
        Role::Planner,
        Role::Implementer,
    ];

    pub fn label(self) -> String {
        match self {
            Role::Session => t!("tui-models-role-session"),
            Role::Default => t!("tui-models-role-default"),
            Role::Compaction => t!("tui-models-role-compaction"),
            Role::Title => t!("tui-models-role-title"),
            Role::Explain => t!("tui-models-role-explain"),
            Role::Planner => t!("tui-models-role-planner"),
            Role::Implementer => t!("tui-models-role-implementer"),
        }
    }

    /// The config key that holds it; `None` for the session.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Role::Session => None,
            Role::Default => Some("provider.default"),
            Role::Compaction => Some("context.compaction_model"),
            Role::Title => Some("session.title_model"),
            Role::Explain => Some("permissions.explain_model"),
            Role::Planner | Role::Implementer => Some("ui.fusion"),
        }
    }

    /// What it is for, in the Roles list.
    pub fn purpose(self) -> String {
        match self {
            Role::Session => t!("tui-models-role-session-purpose"),
            Role::Default => t!("tui-models-role-default-purpose"),
            Role::Compaction => t!("tui-models-role-compaction-purpose"),
            Role::Title => t!("tui-models-role-title-purpose"),
            Role::Explain => t!("tui-models-role-explain-purpose"),
            Role::Planner => t!("tui-models-role-planner-purpose"),
            Role::Implementer => t!("tui-models-role-implementer-purpose"),
        }
    }

    /// What stands in while it holds nothing.
    pub fn unset(self) -> String {
        match self {
            Role::Session => t!("tui-models-role-session-unset"),
            Role::Default => t!("tui-models-role-default-unset"),
            Role::Compaction | Role::Title | Role::Explain => t!("tui-models-role-fallback-unset"),
            Role::Planner | Role::Implementer => t!("tui-models-role-fusion-unset"),
        }
    }
}

/// The route `role` holds now; `None` when it holds nothing (an empty config
/// value included).
pub fn current(state: &AppState, role: Role) -> Option<String> {
    let config = &state.config;
    let value = match role {
        Role::Session => state.meta.as_ref().map(|meta| meta.model.to_string()),
        Role::Default => config.provider.default.clone(),
        Role::Compaction => config.context.compaction_model.clone(),
        Role::Title => config.session.title_model.clone(),
        Role::Explain => config.permissions.explain_model.clone(),
        Role::Planner => config.ui.fusion.as_ref().map(|f| f.planner.clone()),
        Role::Implementer => config.ui.fusion.as_ref().map(|f| f.implementer.clone()),
    };
    value.filter(|route| !route.trim().is_empty())
}

/// The roles that hold `route`, the session first.
pub fn held_by(state: &AppState, route: &ModelRoute) -> Vec<Role> {
    let route = route.to_string();
    Role::ALL
        .into_iter()
        .filter(|role| current(state, *role).as_deref() == Some(route.as_str()))
        .collect()
}

/// Roles holding something, and how many there are — the sidebar's `n/m`.
pub fn assigned_count(state: &AppState) -> (usize, usize) {
    let held = Role::ALL
        .into_iter()
        .filter(|role| current(state, *role).is_some())
        .count();
    (held, Role::ALL.len())
}

/// The roles `model` can take: none for what is not a chat model (an image
/// or embedding model cannot hold a conversation), and the fusion halves only
/// while a fusion pair is set — half a pair is no pipeline, and guessing the
/// other half would bill the wrong model.
pub fn offered(state: &AppState, model: &ModelInfo) -> Vec<Role> {
    if model.kind != ModelKind::Chat {
        return Vec::new();
    }
    let fusion = state.config.ui.fusion.is_some();
    Role::ALL
        .into_iter()
        .filter(|role| fusion || !matches!(role, Role::Planner | Role::Implementer))
        .collect()
}

/// Put `route` in the config role `role`, or take it out when it already holds
/// it — the toggle the compaction chord always was. The session is switched
/// by the caller, not here.
pub fn toggle(state: &mut AppState, role: Role, route: &ModelRoute) -> Vec<Action> {
    let value = route.to_string();
    if current(state, role).as_deref() == Some(value.as_str()) {
        return clear(state, role);
    }
    let (key, toml_value) = match role {
        Role::Session => return Vec::new(),
        Role::Planner | Role::Implementer => {
            let Some(fusion) = state.config.ui.fusion.clone() else {
                state
                    .push_notice_with_level(ToastLevel::Warn, t!("tui-models-fusion-unset-notice"));
                return Vec::new();
            };
            let (planner, implementer) = match role {
                Role::Planner => (value.clone(), fusion.implementer),
                _ => (fusion.planner, value.clone()),
            };
            let mut table = pled_harness_config::toml::Table::new();
            table.insert("planner".to_string(), planner.into());
            table.insert("implementer".to_string(), implementer.into());
            ("ui.fusion", pled_harness_config::toml::Value::Table(table))
        }
        Role::Default | Role::Compaction | Role::Title | Role::Explain => (
            role.key().unwrap_or_default(),
            pled_harness_config::toml::Value::String(value),
        ),
    };
    let actions = crate::ui::settings_ui::apply_value(state, key, toml_value);
    state.push_notice_with_level(ToastLevel::Info, format!("{}: {route}", role.label()));
    actions
}

/// Empty a config role, back to what stands in for it. Fusion has no half
/// without the other, so clearing either half turns fusion off.
pub fn clear(state: &mut AppState, role: Role) -> Vec<Action> {
    let Some(key) = role.key() else {
        return Vec::new();
    };
    if current(state, role).is_none() {
        return Vec::new();
    }
    let actions = crate::ui::settings_ui::reset_value(state, key);
    let now = match role {
        Role::Planner | Role::Implementer => t!("tui-models-fusion-off"),
        _ => t!(
            "tui-models-role-cleared",
            role = role.label(),
            fallback = role.unset()
        ),
    };
    state.push_notice_with_level(ToastLevel::Info, now);
    actions
}

#[cfg(test)]
#[path = "model_palette_roles_tests.rs"]
mod model_palette_roles_tests;

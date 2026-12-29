//! Visibility rules for Beginner Mode (`ui.beginner_mode`) inside Settings and the palette.

use pled_harness_config::registry::SettingsTab;

use super::settings_dynamic::DynamicRowTarget;

/// Whether a settings tab is shown when Beginner Mode is active.
pub fn settings_tab_shown(tab: SettingsTab, beginner: bool) -> bool {
    !beginner
        || matches!(
            tab,
            SettingsTab::Appearance
                | SettingsTab::Providers
                | SettingsTab::Input
                | SettingsTab::Updates
        )
}

/// Whether a static registry setting row is shown when Beginner Mode is active.
pub fn setting_shown(key: &str, beginner: bool) -> bool {
    !beginner
        || matches!(
            key,
            "ui.beginner_mode"
                | "ui.language"
                | "voice.model"
                | "voice.language"
                | "voice.input_mode"
                | "voice.auto_send"
                | "voice.device"
                | "voice.noise_suppression"
                | "voice.live_mode"
                | "voice.silence_timeout_ms"
                | "update.check"
                | "update.auto"
        )
}

/// Whether a dynamic (non-registry) settings row is shown when Beginner Mode is active.
pub fn dynamic_row_shown(target: &DynamicRowTarget, beginner: bool) -> bool {
    !beginner
        || matches!(
            target,
            DynamicRowTarget::Theme | DynamicRowTarget::Provider(_)
        )
}

#[cfg(test)]
#[path = "beginner_gate_tests.rs"]
mod beginner_gate_tests;

use pled_harness_config::registry::SettingsTab;

use super::{dynamic_row_shown, setting_shown, settings_tab_shown};
use crate::views::DynamicRowTarget;

#[test]
fn full_mode_shows_everything() {
    for tab in SettingsTab::ALL {
        assert!(settings_tab_shown(tab, false));
    }
    assert!(setting_shown("context.compaction_threshold", false));
    assert!(dynamic_row_shown(&DynamicRowTarget::Daemon, false));
}

#[test]
fn beginner_mode_keeps_only_essential_tabs_and_rows() {
    let shown: Vec<SettingsTab> = SettingsTab::ALL
        .into_iter()
        .filter(|tab| settings_tab_shown(*tab, true))
        .collect();
    assert_eq!(
        shown,
        vec![
            SettingsTab::Appearance,
            SettingsTab::Input,
            SettingsTab::Providers,
            SettingsTab::Updates,
        ]
    );
    assert!(setting_shown("ui.beginner_mode", true));
    assert!(setting_shown("ui.language", true));
    assert!(setting_shown("voice.model", true));
    assert!(setting_shown("update.auto", true));
    assert!(!setting_shown("ui.transcript_cells", true));
    assert!(!setting_shown("provider.effort", true));
    assert!(!setting_shown("keys.double_shift", true));
    assert!(dynamic_row_shown(&DynamicRowTarget::Theme, true));
    assert!(dynamic_row_shown(
        &DynamicRowTarget::Provider("openai".into()),
        true
    ));
    assert!(!dynamic_row_shown(&DynamicRowTarget::ModelPickerView, true));
    assert!(!dynamic_row_shown(&DynamicRowTarget::Daemon, true));
}

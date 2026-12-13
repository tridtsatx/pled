use pled_harness_config::registry::SettingsTab;

use super::*;

#[test]
fn a_local_window_shows_everything() {
    for tab in SettingsTab::ALL {
        assert!(settings_tab_shown(tab, false), "{tab:?}");
    }
    assert!(setting_shown("provider.default", false));
    assert!(setting_shown("telemetry.enabled", false));
}

#[test]
fn a_remote_window_shows_this_computers_pages_and_the_hosts_disk() {
    let shown: Vec<SettingsTab> = SettingsTab::ALL
        .into_iter()
        .filter(|tab| settings_tab_shown(*tab, true))
        .collect();
    assert_eq!(
        shown,
        [
            SettingsTab::Appearance,
            SettingsTab::Input,
            SettingsTab::Disk
        ]
    );
}

#[test]
fn only_this_computers_keys_are_written_from_a_remote_window() {
    for local in [
        "gui.theme",
        "theme.name",
        "font.size",
        "ui.show_thinking",
        "ui.vim",
        "keys.double_shift",
    ] {
        assert!(is_local_setting(local), "{local}");
        assert!(setting_shown(local, true), "{local}");
    }
    // Read by the host's daemon, or refused from a paired device.
    for host in [
        "provider.default",
        "agents.default_model",
        "context.compaction_model",
        "telemetry.enabled",
        "update.auto",
        "remote.enabled",
        "resources.min_free_disk_mb",
        "ui.fusion",
        "ui.analyze_checkpoint_every",
        "ui.folder_picker",
        "no.such.key",
    ] {
        assert!(!is_local_setting(host), "{host}");
        assert!(!setting_shown(host, true), "{host}");
    }
}

#[test]
fn only_web_and_mail_links_open_here() {
    for here in [
        "https://example.com/x",
        "HTTP://example.com",
        " mailto:a@b.c",
    ] {
        assert!(opens_here(here), "{here}");
    }
    for host in [
        "file:///etc/hosts",
        "src/main.rs:12",
        "/home/u/x.rs",
        "#anchor",
        "ftp://x",
        "",
    ] {
        assert!(!opens_here(host), "{host}");
    }
}

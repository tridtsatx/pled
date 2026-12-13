use super::*;

#[test]
fn non_mac_labels_are_unchanged() {
    assert_eq!(platform_label("Ctrl+Shift+C", false), "Ctrl+Shift+C");
    assert_eq!(key_token("Ctrl", false), "Ctrl");
}

#[test]
fn mac_labels_use_glyphs() {
    assert_eq!(platform_label("Ctrl+Shift+C", true), "⌘⇧C");
    assert_eq!(platform_label("Ctrl+,", true), "⌘,");
    assert_eq!(platform_label("Ctrl+Alt+B", true), "⌘⌥B");
    assert_eq!(platform_label("Esc", true), "Esc");
    assert_eq!(platform_label("+", true), "+");
    assert_eq!(key_token("Tab", true), "Tab");
}

#[test]
fn secondary_resolves_to_cmd_on_mac_and_ctrl_elsewhere() {
    use gpui::{Keystroke, OperatingSystem};
    let mac = Keystroke::parse_with_os("secondary-q", OperatingSystem::Mac).expect("parses");
    assert!(mac.modifiers.platform && !mac.modifiers.control);
    let linux = Keystroke::parse_with_os("secondary-q", OperatingSystem::Linux).expect("parses");
    assert!(linux.modifiers.control && !linux.modifiers.platform);
}

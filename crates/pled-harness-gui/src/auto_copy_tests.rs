use super::*;

#[test]
fn copies_only_non_empty_selections_when_enabled() {
    assert_eq!(
        text_to_copy(true, Some("hello".to_owned())),
        Some("hello".to_owned())
    );
    assert_eq!(text_to_copy(true, Some(String::new())), None);
    assert_eq!(text_to_copy(true, None), None);
    assert_eq!(text_to_copy(false, Some("hello".to_owned())), None);
}

#[test]
fn auto_copy_defaults_on_for_the_gui_and_the_tui_alike() {
    let config = pled_harness_types::Config::default();
    assert!(config.ui.auto_copy, "default ON, one key for both clients");
    let entry = pled_harness_config::registry::find_entry("ui.auto_copy").expect("registered");
    assert!(entry.is_for_gui() && entry.is_for_tui());
}

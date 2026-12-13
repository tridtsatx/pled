use super::*;

#[test]
fn choices_start_with_auto_then_the_built_in_languages() {
    let values: Vec<String> = choices().into_iter().map(|c| c.value).collect();
    assert_eq!(values.first().map(String::as_str), Some("auto"));
    assert!(values.iter().any(|v| v == "en"));
    assert!(values.iter().any(|v| v == "ru"));
}

#[test]
fn only_the_language_key_has_dynamic_choices() {
    assert!(crate::settings_catalog::dynamic_choices("ui.language").is_some());
    assert!(crate::settings_catalog::dynamic_choices("ui.show_thinking").is_none());
}

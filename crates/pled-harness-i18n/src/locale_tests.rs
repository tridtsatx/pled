use super::*;

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn posix_locale_names_become_language_tags() {
    assert_eq!(normalize("ru_RU.UTF-8").as_deref(), Some("ru-RU"));
    assert_eq!(normalize("de_DE@euro").as_deref(), Some("de-DE"));
    assert_eq!(normalize("en-US").as_deref(), Some("en-US"));
    assert_eq!(normalize("C"), None);
    assert_eq!(normalize("POSIX"), None);
    assert_eq!(normalize(""), None);
}

#[test]
fn a_region_is_served_by_its_language() {
    let available = list(&["en", "ru"]);
    assert_eq!(negotiate(&list(&["ru-RU"]), &available), "ru");
    assert_eq!(negotiate(&list(&["ru"]), &available), "ru");
    assert_eq!(negotiate(&list(&["en-GB"]), &available), "en");
}

#[test]
fn the_first_satisfiable_request_wins_and_english_is_the_floor() {
    let available = list(&["en", "ru"]);
    assert_eq!(negotiate(&list(&["fr", "ru"]), &available), "ru");
    assert_eq!(negotiate(&list(&["fr", "de"]), &available), "en");
    assert_eq!(negotiate(&[], &available), "en");
}

#[test]
fn a_bare_language_finds_a_regional_user_file() {
    let available = list(&["en", "ru", "pt-BR"]);
    assert_eq!(negotiate(&list(&["pt"]), &available), "pt-BR");
    assert_eq!(negotiate(&list(&["PT-br"]), &available), "pt-BR");
}

#[test]
fn auto_and_blank_follow_the_system_anything_else_is_literal() {
    assert_eq!(requested("fr"), list(&["fr"]));
    // The system list is whatever the machine says; only its shape is fixed.
    assert_eq!(requested("auto"), system_languages());
    assert_eq!(requested("  "), system_languages());
}

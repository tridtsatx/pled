use gpui::Modifiers;

use super::is_focus_search_shortcut;

fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::default()
    }
}

#[test]
fn bare_slash_focuses_search_only_outside_text_inputs() {
    let none = Modifiers::default();
    assert!(is_focus_search_shortcut("/", &none, false));
    assert!(!is_focus_search_shortcut("/", &none, true));
}

#[test]
fn modified_slash_is_not_the_search_shortcut() {
    assert!(!is_focus_search_shortcut("/", &ctrl(), false));
}

#[test]
fn ctrl_f_focuses_search_even_from_a_text_input() {
    assert!(is_focus_search_shortcut("f", &ctrl(), true));
    assert!(is_focus_search_shortcut("f", &ctrl(), false));
    assert!(!is_focus_search_shortcut("f", &Modifiers::default(), false));
}

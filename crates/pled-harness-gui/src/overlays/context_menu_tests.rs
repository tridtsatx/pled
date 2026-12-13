use gpui::{Keystroke, Modifiers};

use super::*;

fn key(name: &str, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        modifiers,
        key: name.to_owned(),
        key_char: None,
    }
}

#[test]
fn selection_context_builds_items_and_disables_markdown_when_absent() {
    let rich = SelectionContext::new("hello\nworld", "**hello**\nworld");
    let items = build_selection_menu_items(&rich);
    assert_eq!(items.len(), 6);
    assert!(items.iter().all(|item| item.enabled));
    assert!(items[2].separator_before); // Quote
    assert!(items[5].separator_before); // SearchProject

    let plain = SelectionContext::plain("hello");
    let plain_items = build_selection_menu_items(&plain);
    assert!(plain_items[0].enabled); // Copy
    assert!(!plain_items[1].enabled); // CopyMarkdown disabled
    assert!(plain_items[2].enabled); // Quote

    assert_eq!(rich.format_quote(), "> hello\n> world");
    assert_eq!(rich.format_ask_prompt(), "> hello\n> world\n\n");
    assert_eq!(
        rich.format_explain_prompt(),
        "Explain this:\n> hello\n> world"
    );
    assert_eq!(rich.search_query(), "hello world");
}

#[test]
fn menu_navigation_wraps_and_skips_disabled_items() {
    let ctx = SelectionContext::plain("snippet");
    let mut nav = MenuNavState::new(build_selection_menu_items(&ctx));
    assert_eq!(nav.active_action(), Some(SelectionAction::Copy));

    // Down skips disabled CopyMarkdown (index 1) and lands on Quote (index 2).
    assert!(nav.move_next());
    assert_eq!(nav.active_action(), Some(SelectionAction::Quote));

    // Up skips disabled CopyMarkdown and lands back on Copy (index 0).
    assert!(nav.move_prev());
    assert_eq!(nav.active_action(), Some(SelectionAction::Copy));

    // Up from first wraps to last enabled item (SearchProject).
    assert!(nav.move_prev());
    assert_eq!(nav.active_action(), Some(SelectionAction::SearchProject));

    // Down from last wraps to first enabled item (Copy).
    assert!(nav.move_next());
    assert_eq!(nav.active_action(), Some(SelectionAction::Copy));

    // End / Home jump cleanly.
    assert!(nav.move_last());
    assert_eq!(nav.active_action(), Some(SelectionAction::SearchProject));
    assert!(nav.move_first());
    assert_eq!(nav.active_action(), Some(SelectionAction::Copy));

    // Hovering disabled item does not move selection.
    assert!(!nav.set_active(1));
    assert_eq!(nav.active_action(), Some(SelectionAction::Copy));
}

#[test]
fn keyboard_menu_triggers_and_commands_match_expected_keys() {
    assert!(is_context_menu_trigger(&key("menu", Modifiers::none())));
    assert!(!is_context_menu_trigger(&key("menu", Modifiers::control())));
    assert!(is_context_menu_trigger(&key("f10", Modifiers::shift())));
    assert!(!is_context_menu_trigger(&key("f10", Modifiers::none())));
    assert!(!is_context_menu_trigger(&key(
        "f10",
        Modifiers {
            shift: true,
            control: true,
            ..Default::default()
        }
    )));

    assert_eq!(
        map_menu_key(&key("up", Modifiers::none()), false),
        MenuKeyCommand::MovePrev
    );
    assert_eq!(
        map_menu_key(&key("down", Modifiers::none()), false),
        MenuKeyCommand::MoveNext
    );
    assert_eq!(
        map_menu_key(&key("enter", Modifiers::none()), false),
        MenuKeyCommand::Activate
    );
    assert_eq!(
        map_menu_key(&key("escape", Modifiers::none()), false),
        MenuKeyCommand::Close
    );
    assert_eq!(
        map_menu_key(&key("tab", Modifiers::none()), false),
        MenuKeyCommand::Close
    );
    assert_eq!(
        map_menu_key(&key("c", Modifiers::control()), false),
        MenuKeyCommand::Copy
    );
    assert_eq!(
        map_menu_key(
            &key(
                "c",
                Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                }
            ),
            false
        ),
        MenuKeyCommand::CopyMarkdown
    );
}

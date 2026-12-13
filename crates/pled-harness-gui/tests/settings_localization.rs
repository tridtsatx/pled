use gpui::{AppContext, EntityInputHandler, Render, TestAppContext};
use pled_harness_app::settings_catalog;
use pled_harness_config::registry;
use pled_harness_gui::prompts::InlineInput;
use pled_harness_gui::theme::{Theme, ThemeMode};
use pled_harness_gui::views::{SettingsInput, SettingsView, rank_settings_search};
use pled_harness_gui::widgets::TextInputHost;

// A separate integration-test process keeps language changes out of parallel unit tests.
#[gpui::test]
fn localized_settings_search_and_retained_input_follow_language_changes(cx: &mut TestAppContext) {
    pled_harness_i18n::set_language("en");
    let window = cx.add_empty_window();
    let (input, empty, settings, selection, cursor) = window.update(|window, cx| {
        Theme::init(ThemeMode::Dark, cx);
        let settings = cx.new(|cx| {
            SettingsView::new(
                SettingsInput {
                    initial_query: Some("Show Thinking".to_owned()),
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        let input = cx.new(|cx| InlineInput::localized("settings-search-placeholder", cx));
        let (selection, cursor) = input.update(cx, |input, cx| {
            input.set_text("typed query", window, cx);
            input.set_selected_text_range(1..4, window, cx);
            assert_eq!(input.text_input().placeholder().as_ref(), "Search settings");
            (
                input.text_input().selected_range(),
                input.text_input().cursor_offset(),
            )
        });
        let empty = cx.new(|cx| InlineInput::localized("tui-settings-unset", cx));
        (input, empty, settings, selection, cursor)
    });

    pled_harness_i18n::set_language("ru");
    let entry = registry::find_entry("ui.show_thinking").expect("setting");
    let label = settings_catalog::entry_label(entry);
    let result = rank_settings_search(&label.to_uppercase());
    let hit = result.hits.first().expect("localized GUI search result");
    assert_eq!(hit.item.key(), entry.dotted_key);
    assert!(!hit.label_highlights.is_empty());
    for range in &hit.label_highlights {
        assert!(label.is_char_boundary(range.start) && label.is_char_boundary(range.end));
    }
    let group = registry::placement(entry.dotted_key).expect("placed setting");
    for query in [
        label.to_uppercase(),
        settings_catalog::entry_description(entry).to_uppercase(),
        settings_catalog::group_name(group.name).to_uppercase(),
        entry.label.to_owned(),
        entry.dotted_key.to_owned(),
    ] {
        assert!(
            settings_catalog::search(&query)
                .iter()
                .any(|row| row.entry.dotted_key == entry.dotted_key),
            "shared GUI/TUI search: {query}"
        );
    }
    let english = rank_settings_search(entry.label);
    let hit = english
        .hits
        .iter()
        .find(|hit| hit.item.key() == entry.dotted_key)
        .expect("English search alias");
    assert!(
        hit.label_highlights.is_empty(),
        "English offsets must not highlight Russian text"
    );

    window.update(|window, cx| {
        empty.update(cx, |field, cx| {
            let _ = field.render(window, cx);
            assert_eq!(field.text_input().placeholder().as_ref(), "не задано");
            assert!(field.text().is_empty());
        });
        settings.update(cx, |settings, cx| {
            let _ = settings.render(window, cx);
            let hit = settings
                .search_hits()
                .iter()
                .find(|hit| hit.item.key() == entry.dotted_key)
                .expect("retained settings search");
            assert!(hit.label_highlights.is_empty());
            assert_eq!(settings.query(), "Show Thinking");
        });
        input.update(cx, |input, cx| {
            let _ = input.render(window, cx);
            assert_eq!(
                input.text_input().placeholder().as_ref(),
                "Поиск по настройкам"
            );
            assert_eq!(input.text(), "typed query");
            assert_eq!(input.text_input().selected_range(), selection);
            assert_eq!(input.text_input().cursor_offset(), cursor);
        });
    });
    pled_harness_i18n::set_language("en");
    window.update(|window, cx| {
        input.update(cx, |input, cx| {
            let _ = input.render(window, cx);
            assert_eq!(input.text_input().placeholder().as_ref(), "Search settings");
            assert_eq!(input.text(), "typed query");
            assert_eq!(input.text_input().selected_range(), selection);
        });
    });
}

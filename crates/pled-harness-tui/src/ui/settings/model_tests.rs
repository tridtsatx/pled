//! Navigation, search and the outcomes a key asks the host for.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pled_harness_config::registry::{self, SettingsTab};
use pled_harness_config::toml;
use pled_harness_types::Config;

use super::*;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn press(state: &mut SettingsState, config: &Config, code: KeyCode) -> SettingsOutcome {
    on_key(state, key(code), config, 14)
}

fn type_str(state: &mut SettingsState, config: &Config, text: &str) {
    for c in text.chars() {
        press(state, config, KeyCode::Char(c));
    }
}

fn selected_key(state: &SettingsState) -> Option<&'static str> {
    state.selected().map(|row| row.entry.dotted_key)
}

#[test]
fn opens_on_the_first_tab_and_its_first_row() {
    let state = SettingsState::new();
    assert_eq!(state.shown_tab(), SettingsTab::Appearance);
    assert_eq!(selected_key(&state), Some("theme.name"));
    assert_eq!(state.tab_count(SettingsTab::Appearance), None);
}

#[test]
fn every_tab_lists_exactly_its_layout_rows() {
    let total: usize = SettingsTab::ALL.iter().map(|t| tab_rows(*t).len()).sum();
    let placed: usize = registry::LAYOUT.iter().map(|g| g.keys.len()).sum();
    assert_eq!(total, placed);
    assert_eq!(total, registry::SETTINGS.len());
}

#[test]
fn arrows_switch_tabs_and_wrap() {
    let config = Config::default();
    let mut state = SettingsState::new();
    press(&mut state, &config, KeyCode::Right);
    assert_eq!(state.shown_tab(), SettingsTab::Model);
    assert_eq!(selected_key(&state), Some("provider.default"));
    press(&mut state, &config, KeyCode::Left);
    press(&mut state, &config, KeyCode::Left);
    assert_eq!(state.shown_tab(), SettingsTab::Plugins);
}

#[test]
fn tab_walks_the_groups_of_the_open_tab() {
    let config = Config::default();
    let mut state = SettingsState::new();
    let names: Vec<&str> = registry::tab_groups(SettingsTab::Appearance)
        .map(|g| g.name)
        .collect();
    for name in names.iter().skip(1) {
        press(&mut state, &config, KeyCode::Tab);
        assert_eq!(state.selected().map(|r| r.group), Some(*name));
    }
    press(&mut state, &config, KeyCode::Tab);
    assert_eq!(state.selected().map(|r| r.group), Some(names[0]));
    press(&mut state, &config, KeyCode::BackTab);
    assert_eq!(state.selected().map(|r| r.group), names.last().copied());
}

#[test]
fn down_crosses_into_the_next_group_and_stops_at_the_end() {
    let config = Config::default();
    let mut state = SettingsState::focused("font.weight");
    assert_eq!(state.selected().map(|r| r.group), Some("Theme"));
    press(&mut state, &config, KeyCode::Down);
    assert_eq!(state.selected().map(|r| r.group), Some("Transcript"));
    press(&mut state, &config, KeyCode::End);
    let last = state.rows().len() - 1;
    assert_eq!(state.cursor(), last);
    press(&mut state, &config, KeyCode::Down);
    assert_eq!(state.cursor(), last);
}

#[test]
fn focused_opens_on_the_key_tab_group_and_row() {
    let state = SettingsState::focused("ui.images");
    assert_eq!(state.shown_tab(), SettingsTab::Appearance);
    assert_eq!(selected_key(&state), Some("ui.images"));
    assert_eq!(state.selected().map(|r| r.group), Some("Images"));

    let state = SettingsState::focused("mcp.sampling");
    assert_eq!(state.shown_tab(), SettingsTab::Tools);
    assert_eq!(selected_key(&state), Some("mcp.sampling"));

    // A key the layout does not place opens the default view.
    let state = SettingsState::focused("tools.github__get_pr.enabled");
    assert_eq!(selected_key(&state), Some("theme.name"));
}

#[test]
fn typing_searches_every_tab_and_counts_hits_per_tab() {
    let config = Config::default();
    let mut state = SettingsState::new();
    type_str(&mut state, &config, "timeout");
    assert!(state.searching());
    let hits = search("timeout");
    assert_eq!(state.rows().len(), hits.len());
    for tab in SettingsTab::ALL {
        let want = hits.iter().filter(|r| r.tab == tab).count();
        assert_eq!(state.tab_count(tab), Some(want), "{tab:?}");
    }
    // Shell (exec, daemon), Tools (web, mcp) and Plugins (hooks) all match.
    assert!(state.tab_count(SettingsTab::Shell) > Some(0));
    assert!(state.tab_count(SettingsTab::Tools) > Some(0));
    assert_eq!(state.tab_count(SettingsTab::Appearance), Some(0));
    // The shown tab follows the selected hit.
    assert_eq!(Some(state.shown_tab()), hits.first().map(|r| r.tab));
}

#[test]
fn search_is_case_insensitive_and_needs_every_word() {
    let upper = search("VIM");
    assert_eq!(
        upper.first().map(|r| r.entry.dotted_key),
        Some("ui.vim"),
        "{upper:?}"
    );
    let both = search("idle timeout");
    assert!(
        both.iter()
            .any(|r| r.entry.dotted_key == "daemon.idle_timeout_secs")
    );
    assert!(
        both.iter()
            .all(|r| r.entry.dotted_key != "exec.default_timeout_secs")
    );
    assert!(search("   ").is_empty());
}

#[test]
fn arrows_during_a_search_jump_between_tabs_with_hits() {
    let config = Config::default();
    let mut state = SettingsState::new();
    type_str(&mut state, &config, "timeout");
    let first = state.shown_tab();
    press(&mut state, &config, KeyCode::Right);
    let second = state.shown_tab();
    assert_ne!(first, second);
    assert!(state.tab_count(second) > Some(0));
    assert_eq!(state.selected().map(|r| r.tab), Some(second));
}

#[test]
fn esc_ends_the_search_on_the_selected_hit_then_closes() {
    let config = Config::default();
    let mut state = SettingsState::new();
    type_str(&mut state, &config, "vim");
    assert_eq!(selected_key(&state), Some("ui.vim"));
    assert_eq!(
        press(&mut state, &config, KeyCode::Esc),
        SettingsOutcome::Consumed
    );
    assert!(!state.searching());
    assert_eq!(state.shown_tab(), SettingsTab::Input);
    assert_eq!(selected_key(&state), Some("ui.vim"));
    assert_eq!(
        press(&mut state, &config, KeyCode::Esc),
        SettingsOutcome::Close
    );
}

#[test]
fn backspace_to_empty_leaves_the_search_on_the_last_hit() {
    let config = Config::default();
    let mut state = SettingsState::new();
    type_str(&mut state, &config, "sh");
    let landing = search("s").first().map(|r| r.entry.dotted_key);
    press(&mut state, &config, KeyCode::Backspace);
    press(&mut state, &config, KeyCode::Backspace);
    assert!(!state.searching());
    assert_eq!(selected_key(&state), landing);
}

#[test]
fn a_search_ended_without_a_hit_returns_to_its_tab() {
    let config = Config::default();
    let mut state = SettingsState::focused("keys.double_shift");
    type_str(&mut state, &config, "zzqx");
    assert!(state.rows().is_empty(), "nothing matches zzqx");
    assert_eq!(state.shown_tab(), SettingsTab::Input);
    press(&mut state, &config, KeyCode::Esc);
    assert!(!state.searching());
    assert_eq!(state.shown_tab(), SettingsTab::Input);
    assert_eq!(selected_key(&state), Some("keys"));
}

#[test]
fn space_changes_the_row_but_joins_a_search() {
    let config = Config::default();
    let mut state = SettingsState::focused("ui.vim");
    assert_eq!(
        press(&mut state, &config, KeyCode::Char(' ')),
        SettingsOutcome::Commit {
            key: "ui.vim",
            value: toml::Value::Boolean(true),
        }
    );
    type_str(&mut state, &config, "idle");
    press(&mut state, &config, KeyCode::Char(' '));
    assert_eq!(state.query(), "idle ");
}

#[test]
fn enter_cycles_an_enum_and_wraps() {
    let mut config = Config::default();
    let mut state = SettingsState::focused("ui.color");
    let Some(SettingKind::Enum { options }) = registry::find_entry("ui.color").map(|e| e.kind)
    else {
        panic!("ui.color is an enum");
    };
    for i in 0..options.len() {
        let next = options[(i + 1) % options.len()];
        let outcome = press(&mut state, &config, KeyCode::Enter);
        assert_eq!(
            outcome,
            SettingsOutcome::Commit {
                key: "ui.color",
                value: toml::Value::String(next.to_string()),
            }
        );
        registry::apply_to_config(
            &mut config,
            "ui.color",
            &toml::Value::String(next.to_string()),
        );
    }
}

#[test]
fn a_number_opens_the_input_and_commits_through_the_registry() {
    let config = Config::default();
    let mut state = SettingsState::focused("agents.max_turns");
    assert_eq!(
        press(&mut state, &config, KeyCode::Enter),
        SettingsOutcome::Consumed
    );
    assert_eq!(state.editing(), Some(("200", 3)));
    on_key(
        &mut state,
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        &config,
        14,
    );
    type_str(&mut state, &config, "42");
    assert_eq!(
        press(&mut state, &config, KeyCode::Enter),
        SettingsOutcome::Commit {
            key: "agents.max_turns",
            value: toml::Value::Integer(42),
        }
    );
    assert!(state.editing().is_none());
}

#[test]
fn a_refused_value_keeps_the_input_open_and_says_why() {
    let config = Config::default();
    let mut state = SettingsState::focused("agents.max_turns");
    press(&mut state, &config, KeyCode::Enter);
    type_str(&mut state, &config, "0000");
    assert_eq!(
        press(&mut state, &config, KeyCode::Enter),
        SettingsOutcome::Consumed
    );
    assert_eq!(state.editing(), Some(("2000000", 7)));
    assert!(state.error().is_some_and(|e| e.contains("out of range")));
    // Esc abandons the input; the next Esc closes.
    press(&mut state, &config, KeyCode::Esc);
    assert!(state.editing().is_none() && state.error().is_none());
    assert_eq!(
        press(&mut state, &config, KeyCode::Esc),
        SettingsOutcome::Close
    );
}

#[test]
fn clearing_a_value_whose_default_is_empty_resets_it() {
    let config = Config::default();
    let mut state = SettingsState::focused("provider.default");
    press(&mut state, &config, KeyCode::Enter);
    type_str(&mut state, &config, "  ");
    assert_eq!(
        press(&mut state, &config, KeyCode::Enter),
        SettingsOutcome::Reset {
            key: "provider.default"
        }
    );
    assert!(state.editing().is_none());
}

#[test]
fn the_input_owns_the_keyboard() {
    let config = Config::default();
    let mut state = SettingsState::focused("provider.default");
    press(&mut state, &config, KeyCode::Enter);
    press(&mut state, &config, KeyCode::Right);
    press(&mut state, &config, KeyCode::Tab);
    type_str(&mut state, &config, "a/b");
    assert_eq!(state.shown_tab(), SettingsTab::Model);
    assert_eq!(state.editing(), Some(("a/b", 3)));
    assert!(!state.searching());
}

#[test]
fn an_action_row_runs_its_command_and_refuses_a_reset() {
    let config = Config::default();
    let mut state = SettingsState::focused("mcp.servers");
    assert_eq!(
        press(&mut state, &config, KeyCode::Enter),
        SettingsOutcome::Run { command: "/mcp" }
    );
    let ctrl_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert_eq!(
        on_key(&mut state, ctrl_r, &config, 14),
        SettingsOutcome::Consumed
    );
}

#[test]
fn ctrl_r_resets_a_value_row() {
    let config = Config::default();
    let mut state = SettingsState::focused("ui.vim");
    let ctrl_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert_eq!(
        on_key(&mut state, ctrl_r, &config, 14),
        SettingsOutcome::Reset { key: "ui.vim" }
    );
}

#[test]
fn paste_goes_to_the_input_or_the_search() {
    let config = Config::default();
    let mut state = SettingsState::new();
    state.paste("vim");
    assert_eq!(state.query(), "vim");
    assert_eq!(selected_key(&state), Some("ui.vim"));
    let mut state = SettingsState::focused("provider.default");
    press(&mut state, &config, KeyCode::Enter);
    state.paste("openai/gpt-5.5");
    assert_eq!(state.editing(), Some(("openai/gpt-5.5", 14)));
}

#[test]
fn the_window_scrolls_inside_a_long_group_and_sticks() {
    let config = Config::default();
    let mut state = SettingsState::focused("tools.read.enabled");
    let group = state.group_rows();
    assert!(group.len() > 5, "the built-in tools group is long");
    for _ in 0..7 {
        on_key(&mut state, key(KeyCode::Down), &config, 5);
    }
    let window = state.window(5);
    assert!(window.contains(&state.cursor()));
    assert_eq!(window.len(), 5);
    // One step back up stays inside the same window: the scroll is sticky.
    on_key(&mut state, key(KeyCode::Up), &config, 5);
    assert_eq!(state.window(5), window);
}

#[test]
fn visible_range_keeps_the_cursor_in_view() {
    assert_eq!(visible_range(0, 0, 0, 5), 0..0);
    assert_eq!(visible_range(0, 9, 10, 4), 6..10);
    assert_eq!(visible_range(8, 2, 10, 4), 2..6);
    assert_eq!(visible_range(3, 4, 10, 4), 3..7);
    assert_eq!(visible_range(0, 1, 3, 10), 0..3);
}

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use pled_harness_config::Paths;
use pled_harness_render::Theme;
use pled_harness_types::Config;

use crate::keys_picker::handle_picker_key;
use crate::state::{AppState, Focus, Overlay, ThemePickerStep};

fn make_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::empty())
}

fn setup_state_with_picker() -> (AppState, TempDir) {
    let tmp = TempDir::new().unwrap();
    let paths = Paths::under(tmp.path());
    let mut config = Config::default();
    config.theme.name = "graphite".to_string();
    // Pinned: under ANSI-16 the dark and light palettes resolve to the same
    // named colours, so a preview could not be told from the original.
    config.ui.color = "truecolor".to_string();

    let mut state = AppState::new(config, "0.1.0-dev".into(), 80, 24);
    state.paths = paths;

    let original_theme = state.theme.clone();
    let original_name = state.config.theme.name.clone();
    let user_themes = pled_harness_config::user_theme_names(&state.paths);

    state.focus = Focus::Overlay(Overlay::ThemePicker {
        index: 0,
        original_theme: Box::new(original_theme),
        original_name,
        step: ThemePickerStep::SelectTheme,
        user_themes,
    });

    (state, tmp)
}

/// `AppState::new` resolves truecolor from the ambient terminal and builds the
/// theme with whatever it decided, so the picker previews that same theme.
/// Hardcoding `true` made these assertions depend on the terminal the suite
/// happened to run in: they passed under a colour-capable `TERM` and failed
/// under `TERM=dumb`, with the product behaving correctly either way.
fn expected_palette_theme(state: &AppState, index: usize) -> Theme {
    Theme::from_palette(
        &pled_harness_render::builtin_palettes()[index],
        state.color_mode == pled_harness_render::ColorMode::Truecolor,
    )
}

#[test]
fn test_theme_picker_move_previews() {
    let (mut state, _tmp) = setup_state_with_picker();
    let dark_theme = expected_palette_theme(&state, 0); // graphite
    let light_theme = expected_palette_theme(&state, 1); // titanium

    assert_eq!(state.theme, dark_theme);

    // Press Down -> index becomes 1 (titanium)
    handle_picker_key(&mut state, make_key(KeyCode::Down));

    if let Focus::Overlay(Overlay::ThemePicker { index, .. }) = &state.focus {
        assert_eq!(*index, 1);
    } else {
        panic!("unexpected focus");
    }

    // Theme should now be titanium
    assert_eq!(state.theme, light_theme);
}

#[test]
fn test_theme_picker_esc_restores() {
    let (mut state, _tmp) = setup_state_with_picker();
    let dark_theme = expected_palette_theme(&state, 0);

    // Move to index 1 (titanium)
    handle_picker_key(&mut state, make_key(KeyCode::Down));
    assert_ne!(state.theme, dark_theme);

    // Press Esc -> should restore dark theme and Normal focus
    handle_picker_key(&mut state, make_key(KeyCode::Esc));

    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.theme, dark_theme);
    assert_eq!(state.config.theme.name, "graphite");
}

#[test]
fn test_theme_picker_enter_normal_row_persists() {
    let (mut state, _tmp) = setup_state_with_picker();
    let light_theme = expected_palette_theme(&state, 1);

    // Move to index 1 (titanium)
    handle_picker_key(&mut state, make_key(KeyCode::Down));
    // Press Enter
    handle_picker_key(&mut state, make_key(KeyCode::Enter));

    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.config.theme.name, "titanium");
    assert_eq!(state.theme, light_theme);
}

#[test]
fn test_theme_picker_create_new_flow() {
    let (mut state, _tmp) = setup_state_with_picker();

    // 5 built-ins + 0 user themes + 1 create = 6 rows (indices 0..=5)
    // Move to index 5 ("Create new one…")
    for _ in 0..5 {
        handle_picker_key(&mut state, make_key(KeyCode::Down));
    }

    if let Focus::Overlay(Overlay::ThemePicker { index, step, .. }) = &state.focus {
        assert_eq!(*index, 5);
        assert_eq!(*step, ThemePickerStep::SelectTheme);
    } else {
        panic!("unexpected focus");
    }

    // Press Enter to open Step 2 (SelectBase)
    handle_picker_key(&mut state, make_key(KeyCode::Enter));

    if let Focus::Overlay(Overlay::ThemePicker { index, step, .. }) = &state.focus {
        assert_eq!(*index, 0);
        assert_eq!(*step, ThemePickerStep::SelectBase);
    } else {
        panic!("unexpected focus");
    }

    // Press Enter on base 0 (graphite) -> creates custom.toml
    handle_picker_key(&mut state, make_key(KeyCode::Enter));

    assert_eq!(state.focus, Focus::Normal);
    assert_eq!(state.config.theme.name, "custom");

    // Check custom.toml was written
    let theme_file = state
        .paths
        .config_file
        .parent()
        .unwrap()
        .join("themes/custom.toml");
    assert!(theme_file.exists());

    // Check toast was pushed
    assert!(!state.toasts.is_empty());
    let toast = &state.toasts[0];
    assert!(toast.title.contains("custom"));
}

#[test]
fn test_theme_picker_create_new_increments_filename() {
    let (mut state, _tmp) = setup_state_with_picker();

    // Seed custom.toml
    let themes_dir = state.paths.config_file.parent().unwrap().join("themes");
    std::fs::create_dir_all(&themes_dir).unwrap();
    std::fs::write(themes_dir.join("custom.toml"), "name = 'custom'\n").unwrap();

    // Open Create new one (row index 5)
    for _ in 0..5 {
        handle_picker_key(&mut state, make_key(KeyCode::Down));
    }
    // Enter Step 2
    handle_picker_key(&mut state, make_key(KeyCode::Enter));
    // Pick base -> creates custom-2.toml
    handle_picker_key(&mut state, make_key(KeyCode::Enter));

    assert_eq!(state.config.theme.name, "custom-2");
    assert!(themes_dir.join("custom-2.toml").exists());
}

/// `pled-dark` is an alias: the picker lists graphite once,
/// never the alias beside it, and opens on graphite for a config naming it.
#[test]
fn the_picker_lists_each_palette_once_and_resolves_the_alias() {
    let tmp = TempDir::new().unwrap();
    let mut config = Config::default();
    config.theme.name = "pled-dark".to_string();
    let mut state = AppState::new(config, "0.1.0-dev".into(), 80, 24);
    state.paths = Paths::under(tmp.path());
    crate::commands::open_theme_picker(&mut state);
    let Focus::Overlay(Overlay::ThemePicker { index, .. }) = &state.focus else {
        panic!("the picker opens");
    };
    let names: Vec<&str> = pled_harness_render::builtin_palettes()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names[*index], "graphite");
    assert_eq!(
        names,
        ["graphite", "titanium", "pled-light", "gruvbox-dark", "nord"]
    );
}

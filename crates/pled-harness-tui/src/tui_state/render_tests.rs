use pled_harness_types::Config;

use super::*;

/// Toggling `ui.ascii_only` at runtime takes effect on the next draw: the
/// render context rebuilds and the epoch moves.
#[test]
fn toggling_ascii_only_takes_effect_without_restart() {
    let mut state = AppState::new(Config::default(), "0.1.0".into(), 80, 24);
    state.sync_render_context();
    let epoch = state.render_epoch;
    assert!(!state.render_options(80).glyphs.ascii);

    state.config.ui.ascii_only = true;
    state.sync_render_context();
    assert_ne!(state.render_epoch, epoch);
    assert!(state.render_options(80).glyphs.ascii);
    assert_eq!(glyphs_for(&state.config), Glyphs::new(true));
}

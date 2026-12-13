use super::*;

fn glyphs() -> Glyphs {
    Glyphs::new(false)
}

#[test]
fn the_trailing_dots_cycle_with_the_frame_at_a_fixed_width() {
    // One dot step every DOT_DIVIDER frames; the suffix holds still between
    // steps so the ~15 fps tick does not strobe it (the `connecting` row).
    assert_eq!(trailing_dots(0, &glyphs()), ".  ");
    assert_eq!(trailing_dots(DOT_DIVIDER - 1, &glyphs()), ".  ");
    assert_eq!(trailing_dots(DOT_DIVIDER, &glyphs()), ".. ");
    assert_eq!(trailing_dots(2 * DOT_DIVIDER, &glyphs()), "...");
    assert_eq!(trailing_dots(3 * DOT_DIVIDER, &glyphs()), ".  ");
    let ascii = Glyphs::new(true);
    for frame in 0..9 * DOT_DIVIDER {
        assert_eq!(
            crate::state::input::display_width(trailing_dots(frame, &ascii)),
            3
        );
        assert!(!trailing_dots(frame, &glyphs()).contains('…'));
    }
}

#[test]
fn the_thinking_glyph_changes_shape_calmly_and_stays_one_cell() {
    // Redesign §9: no colour animation, at most the star changes shape, and
    // only once per dot step, never per frame.
    assert_eq!(thinking_glyph(0, &glyphs()), "✻");
    assert_eq!(thinking_glyph(DOT_DIVIDER - 1, &glyphs()), "✻");
    assert_eq!(thinking_glyph(DOT_DIVIDER, &glyphs()), "✽");
    assert_eq!(thinking_glyph(3 * DOT_DIVIDER, &glyphs()), "✶");
    for frame in 0..20 * DOT_DIVIDER {
        assert_eq!(
            crate::state::input::display_width(thinking_glyph(frame, &glyphs())),
            1
        );
        assert_eq!(thinking_glyph(frame, &Glyphs::new(true)), "*");
    }
}

#[test]
fn the_thinking_meta_reads_like_claude_code() {
    let g = glyphs();
    assert_eq!(thinking_meta(Some("14s"), 1_234, &g), "14s · ↓ 1.2k tokens");
    assert_eq!(thinking_meta(Some("3s"), 0, &g), "3s");
    assert_eq!(thinking_meta(None, 812, &g), "↓ 812 tokens");
    assert_eq!(thinking_meta(None, 0, &g), "");
    assert_eq!(
        thinking_meta(Some("14s"), 1_234, &Glyphs::new(true)),
        "14s . v 1.2k tokens"
    );
}

#[test]
fn each_phase_words_itself() {
    let g = glyphs();
    assert_eq!(Phase::Thinking.label(0, &g), "Thinking…");
    assert_eq!(Phase::Thinking.label(0, &Glyphs::new(true)), "Thinking...");
    assert_eq!(Phase::Responding.label(0, &g), "responding…");
    assert_eq!(
        Phase::Responding.label(0, &Glyphs::new(true)),
        "responding..."
    );
    assert_eq!(
        Phase::Tool("write src/foo.rs".to_string()).label(0, &g),
        "write src/foo.rs"
    );
}

#[test]
fn the_displayed_duration_is_floored_so_redraws_do_not_change_it() {
    assert_eq!(displayed_secs(0), 0);
    assert_eq!(displayed_secs(400), 0);
    assert_eq!(displayed_secs(999), 0);
    assert_eq!(displayed_secs(1_000), 1);
    assert_eq!(displayed_secs(1_999), 1);
    assert_eq!(displayed_secs(54_321), 54);
}

#[test]
fn the_tick_is_armed_to_the_next_boundary_not_a_full_second() {
    assert_eq!(ms_to_next_second(0), 1000);
    assert_eq!(ms_to_next_second(400), 600);
    assert_eq!(ms_to_next_second(999), 1);
    assert_eq!(ms_to_next_second(1_000), 1000);
    assert_eq!(ms_to_next_second(54_321), 679);
}

#[test]
fn the_duration_text_is_whole_seconds_then_minutes() {
    assert_eq!(format_activity_secs(0), "0s");
    assert_eq!(format_activity_secs(9), "9s");
    assert_eq!(format_activity_secs(59), "59s");
    assert_eq!(format_activity_secs(60), "1m00s");
    assert_eq!(format_activity_secs(125), "2m05s");
}

#[test]
fn only_long_or_failed_background_jobs_earn_a_transcript_line() {
    use crate::state::{BackgroundOutcome, background_worth_reporting};

    assert!(!background_worth_reporting(BackgroundOutcome::Completed, 0));
    assert!(!background_worth_reporting(
        BackgroundOutcome::Completed,
        29_999
    ));
    assert!(background_worth_reporting(
        BackgroundOutcome::Completed,
        30_000
    ));
    // A job that failed is reported however briefly it ran.
    assert!(background_worth_reporting(BackgroundOutcome::Failed, 5));
    assert!(background_worth_reporting(BackgroundOutcome::Killed, 5));
}

#[test]
fn a_selected_subagent_replaces_the_chat_by_default_and_splits_when_configured() {
    use crate::state::{ClientState, PanelTarget};
    use pled_harness_types::config::AgentView;
    use pled_harness_types::{AgentId, Config};

    let mut state: ClientState = ClientState::new(Config::default(), "0.0.0".into());
    assert_eq!(state.config.ui.agent_view, AgentView::Replace);
    // Nothing selected: the main chat owns the column.
    assert!(!state.agent_replaces_dialog_with(None));

    let focused = Some(PanelTarget::Agent(AgentId::new("agt_1")));
    assert!(state.agent_replaces_dialog_with(focused.clone()));

    state.config.ui.agent_view = AgentView::Panel;
    assert!(!state.agent_replaces_dialog_with(focused));
}

#[test]
fn the_thinking_line_reads_the_whole_turn_not_the_phase() {
    use crate::state::ClientState;
    use pled_harness_types::Config;
    use std::time::{Duration, Instant};

    let mut state: ClientState = ClientState::new(Config::default(), "0.0.0".into());
    let now = Instant::now();
    state.turn_active = true;
    state.turn_started_at = Some(now - Duration::from_millis(14_400));
    // The thinking phase starts now: its own age is zero, the turn's is 14 s.
    assert_eq!(state.tick_phase(now).map(|(p, _)| p), Some(Phase::Thinking));
    assert_eq!(state.phase_elapsed_ms, 0);
    assert_eq!(state.turn_elapsed_ms, 14_400);
    // Turn start unknown: the phase's age stands in.
    state.turn_started_at = None;
    state.tick_phase(now + Duration::from_millis(2_000));
    assert_eq!(state.turn_elapsed_ms, 2_000);
}

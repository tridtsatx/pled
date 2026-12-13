use super::*;

/// Braille cell → dot mask, the inverse of how `DOT_FRAMES` was written.
fn mask_of(glyph: char) -> u8 {
    (glyph as u32 - 0x2800) as u8
}

#[test]
fn dot_frames_match_zed_dots_spinner() {
    let zed: Vec<u8> = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().map(mask_of).collect();
    assert_eq!(DOT_FRAMES.to_vec(), zed);
}

#[test]
fn frame_index_covers_the_cycle_and_clamps() {
    assert_eq!(dot_frame_at(0.0), 0);
    assert_eq!(dot_frame_at(0.15), 1);
    assert_eq!(dot_frame_at(0.999), 9);
    assert_eq!(dot_frame_at(1.0), 9);
    assert_eq!(dot_frame_at(-1.0), 0);
    assert_eq!(dot_frame_at(7.0), 9);
}

#[test]
fn lit_dots_maps_braille_bits_to_grid() {
    // ⠋ = dots 1, 2, 4 → left column rows 0-1, right column row 0.
    let lit: Vec<_> = lit_dots(0x0B).collect();
    assert_eq!(lit, vec![(0, 0), (0, 1), (1, 0)]);
    // ⠸ = dots 4, 5, 6 → the whole right column.
    let lit: Vec<_> = lit_dots(0x38).collect();
    assert_eq!(lit, vec![(1, 0), (1, 1), (1, 2)]);
}

#[test]
fn elapsed_is_compact() {
    assert_eq!(format_elapsed(Duration::from_secs(8)), "8s");
    assert_eq!(format_elapsed(Duration::from_secs(65)), "1m 05s");
    assert_eq!(format_elapsed(Duration::from_secs(3720)), "1h 02m");
}

#[test]
fn skeleton_wave_stays_in_range_and_staggers() {
    for step in 0..=100 {
        let delta = step as f32 / 100.0;
        for index in 0..5 {
            let o = skeleton_opacity(delta, index);
            assert!((0.1..=1.0).contains(&o), "opacity {o} at {delta}/{index}");
        }
    }
    assert!((skeleton_opacity(0.0, 0) - skeleton_opacity(0.0, 1)).abs() > 0.01);
}

#[test]
fn elapsed_text_waits_for_its_threshold() {
    let after = Duration::from_secs(30);
    assert_eq!(elapsed_text(Duration::from_secs(29), after), None);
    assert_eq!(
        elapsed_text(Duration::from_secs(30), after).as_deref(),
        Some("30s")
    );
    assert_eq!(
        elapsed_text(Duration::ZERO, Duration::ZERO).as_deref(),
        Some("0s")
    );
}

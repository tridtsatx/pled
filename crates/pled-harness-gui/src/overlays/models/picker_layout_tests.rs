use super::*;

#[test]
fn modal_never_exceeds_the_window_share() {
    assert_eq!(modal_height(1400.0, 700.0), 700.0);
    assert!((modal_height(610.0, 700.0) - 549.0).abs() < 0.01);
    assert!((modal_height(800.0, 700.0) - 672.0).abs() < 0.01);
}

#[test]
fn small_windows_are_compact_and_narrow_windows_single_pane() {
    assert!(is_compact(modal_height(610.0, 700.0)));
    assert!(!is_compact(modal_height(900.0, 700.0)));
    assert!(is_single_pane(640.0));
    assert!(!is_single_pane(820.0));
}

#[test]
fn layout_budgets_at_common_viewport_sizes() {
    // 640x600: single-pane, short viewport, compact chrome.
    assert!(is_single_pane(640.0));
    assert!((modal_max_h_frac(600.0) - MODAL_MAX_H_FRAC_SHORT).abs() < 0.001);
    assert!((modal_height(600.0, 700.0) - 540.0).abs() < 0.01);
    assert!(is_compact(modal_height(600.0, 700.0)));

    // 820x700: dual-pane (list + detail, narrow scopes), short viewport, roomy-ish modal height.
    assert!(!is_single_pane(820.0));
    assert!((modal_max_h_frac(700.0) - MODAL_MAX_H_FRAC_SHORT).abs() < 0.001);
    assert!((modal_height(700.0, 700.0) - 630.0).abs() < 0.01);
    assert!(!is_compact(modal_height(700.0, 700.0)));

    // 1280x800: wide three-column layout, standard viewport fraction.
    assert!(!is_single_pane(1280.0));
    assert!((modal_max_h_frac(800.0) - MODAL_MAX_H_FRAC).abs() < 0.001);
    assert!((modal_height(800.0, 700.0) - 672.0).abs() < 0.01);
    assert!(!is_compact(modal_height(800.0, 700.0)));
}

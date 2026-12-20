use super::*;

#[test]
fn modal_never_exceeds_the_window_share() {
    assert_eq!(modal_height(1400.0, 700.0), 700.0);
    assert!((modal_height(610.0, 700.0) - 512.4).abs() < 0.01);
}

#[test]
fn small_windows_are_compact() {
    assert!(is_compact(modal_height(610.0, 700.0)));
    assert!(!is_compact(modal_height(900.0, 700.0)));
}

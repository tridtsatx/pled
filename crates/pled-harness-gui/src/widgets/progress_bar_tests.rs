use super::fill_share;

#[test]
fn no_fill_until_something_is_done() {
    assert_eq!(fill_share(0.0), None);
    assert_eq!(fill_share(-0.5), None);
    assert_eq!(fill_share(f32::NAN), None);
    assert_eq!(fill_share(f32::INFINITY), None);
}

#[test]
fn a_started_bar_stays_visible_and_never_overflows() {
    assert_eq!(fill_share(0.001), Some(0.02));
    assert_eq!(fill_share(0.45), Some(0.45));
    assert_eq!(fill_share(1.0), Some(1.0));
    assert_eq!(fill_share(3.0), Some(1.0));
}

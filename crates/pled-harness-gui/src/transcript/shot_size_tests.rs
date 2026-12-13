use super::*;

#[test]
fn frame_keeps_the_browser_aspect_ratio() {
    assert_eq!(shot_size(480.0), (480.0, 300.0));
    assert_eq!(shot_size(960.0), (960.0, 600.0));
    assert_eq!(shot_size(301.0), (301.0, 188.0));
}

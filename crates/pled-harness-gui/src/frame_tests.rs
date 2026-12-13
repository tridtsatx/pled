use gpui::TestAppContext;

use super::*;

#[gpui::test]
fn the_frame_is_the_window_until_a_panel_measures_itself(cx: &mut TestAppContext) {
    let window = cx.add_empty_window();
    window.update(|window, cx| {
        let id = window.window_handle().window_id();
        assert!(!is_measured(id, cx));
        assert_eq!(
            bounds(window, cx),
            Bounds::new(point(px(0.0), px(0.0)), window.viewport_size())
        );

        let panel = Bounds::new(point(px(360.0), px(0.0)), Size::new(px(500.0), px(400.0)));
        assert!(set(id, panel, cx), "first measurement is a change");
        assert!(!set(id, panel, cx), "the same bounds are not");
        assert!(is_measured(id, cx));
        assert_eq!(bounds(window, cx), panel);
        assert_eq!(size(window, cx), panel.size);

        clear(id, cx);
        assert!(!is_measured(id, cx));
        assert_eq!(size(window, cx), window.viewport_size());
    });
}

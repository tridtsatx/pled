use gpui::{Bounds, point, px, size};

use super::*;

fn sample_metrics(gutter_width: f32) -> CodeBlockMetrics {
    CodeBlockMetrics {
        border: px(1.0),
        header_height: px(32.0),
        body_pad_x: px(12.0),
        body_pad_y: px(10.0),
        row_height: px(20.0),
        gutter_width: px(gutter_width),
    }
}

#[test]
fn hit_test_accounts_for_gutter_and_horizontal_scroll() {
    let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(300.0), px(120.0)));
    let metrics = sample_metrics(36.0);
    let char_w = px(8.0);
    let text = "0123456789abcdef\nsecond line";

    // Without scroll: origin.x = 10 + 1 + 36 + 12 = 59, origin.y = 20 + 1 + 10 = 31.
    assert_eq!(
        hit_test_code_block(
            bounds,
            false,
            metrics,
            char_w,
            px(0.0),
            text,
            point(px(59.0 + 3.0 * 8.0), px(35.0))
        ),
        3
    );
    // Inside gutter (left of origin.x) snaps to line start.
    assert_eq!(
        hit_test_code_block(
            bounds,
            false,
            metrics,
            char_w,
            px(0.0),
            text,
            point(px(20.0), px(55.0))
        ),
        17
    );
    // Scrolled right by 4 chars (-32px): origin.x shifts left to 27px, so x=59 hits col 4.
    assert_eq!(
        hit_test_code_block(
            bounds,
            false,
            metrics,
            char_w,
            px(-32.0),
            text,
            point(px(59.0), px(35.0))
        ),
        4
    );
    // Scrolled right by 4 chars (-32px), clicking inside the gutter (x=40 < viewport_left=47)
    // must still snap to column 0 rather than selecting scrolled characters under the gutter.
    assert_eq!(
        hit_test_code_block(
            bounds,
            false,
            metrics,
            char_w,
            px(-32.0),
            text,
            point(px(40.0), px(35.0))
        ),
        0
    );
}

#[test]
fn selection_rects_clamp_to_viewport_when_horizontally_scrolled() {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(160.0), px(80.0)));
    let metrics = sample_metrics(36.0);
    let char_w = px(8.0);
    let text = "0123456789abcdefghijklmnopqrstuvwxyz";

    // viewport_left = 1 + 36 = 37, viewport_right = 159.
    // scroll_x = -80 shifts line origin to 1 + 36 + 12 - 80 = -31.
    let rects = code_block_selection_rects(
        bounds,
        false,
        metrics,
        char_w,
        px(-80.0),
        text,
        0..text.len(),
    );
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].left(), px(37.0));
    assert_eq!(rects[0].right(), px(159.0));

    // Selection fully scrolled past the left edge of the viewport produces no rect.
    let hidden = code_block_selection_rects(bounds, false, metrics, char_w, px(-80.0), text, 0..3);
    assert!(hidden.is_empty());
}

use gpui::{point, px};

use super::*;

#[test]
fn commands_become_svg_path_data() {
    let mut pen = Pen::default();
    pen.move_to(point(px(1.0), px(2.5)));
    pen.line_to(point(px(3.0), px(4.0)));
    pen.curve_to(point(px(5.0), px(6.0)), point(px(7.0), px(8.0)));
    pen.arc_to(
        point(px(2.0), px(2.0)),
        px(0.0),
        false,
        true,
        point(px(9.0), px(9.0)),
    );
    pen.close();
    let svg = pen.into_svg(Some(1.5), 24.0);
    assert!(
        svg.contains(r#"d="M1.000 2.500L3.000 4.000Q7.000 8.000 5.000 6.000A2.000 2.000 0.000 0 1 9.000 9.000Z""#),
        "{svg}"
    );
}

#[test]
fn a_stroke_keeps_its_pixel_width_at_any_icon_size() {
    let line = |size: f32| {
        let mut pen = Pen::default();
        pen.move_to(point(px(0.0), px(0.0)));
        pen.line_to(point(px(1.0), px(1.0)));
        pen.into_svg(Some(1.5), size)
    };
    // 24 units across 24 px: 1.5 units. Across 12 px every px is two units: 3.
    assert!(line(24.0).contains(r#"stroke-width="1.5000""#));
    assert!(line(12.0).contains(r#"stroke-width="3.0000""#));
    assert!(line(48.0).contains(r#"stroke-width="0.7500""#));
}

#[test]
fn a_fill_has_no_stroke() {
    let mut pen = Pen::default();
    pen.move_to(point(px(0.0), px(0.0)));
    let svg = pen.into_svg(None, 14.0);
    assert!(svg.contains(r##"fill="#000" fill-rule="evenodd""##));
    assert!(!svg.contains("stroke"));
}

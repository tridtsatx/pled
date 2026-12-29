//! Status, action, warning, and security vector icons.

use gpui::{Hsla, IntoElement, Pixels, point, px};

use super::{add_circle, add_line, add_rect, path_icon, stroke_icon};

/// Draws a checkmark glyph inside `size`.
pub fn check_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.18), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.42), px(oy + s * 0.76)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.26)));
    })
}

/// Draws an X close/deny glyph inside `size`.
pub fn x_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.24,
            oy + s * 0.24,
            ox + s * 0.76,
            oy + s * 0.76,
        );
        add_line(
            path,
            ox + s * 0.76,
            oy + s * 0.24,
            ox + s * 0.24,
            oy + s * 0.76,
        );
    })
}

/// Draws a plus glyph inside `size`.
pub fn plus_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.20,
            ox + s * 0.50,
            oy + s * 0.80,
        );
        add_line(
            path,
            ox + s * 0.20,
            oy + s * 0.50,
            ox + s * 0.80,
            oy + s * 0.50,
        );
    })
}

/// Draws a minus glyph inside `size`.
pub fn minus_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.22,
            oy + s * 0.50,
            ox + s * 0.78,
            oy + s * 0.50,
        );
    })
}

/// Draws an empty circle outline inside `size`.
pub fn circle_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.34);
    })
}

/// Draws a circle with a horizontal minus bar inside `size`.
pub fn minus_circle_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.36);
        add_line(
            path,
            ox + s * 0.34,
            oy + s * 0.50,
            ox + s * 0.66,
            oy + s * 0.50,
        );
    })
}

/// Draws a circle with a diagonal slash (prohibited/denied) inside `size`.
pub fn ban_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.36);
        add_line(
            path,
            ox + s * 0.25,
            oy + s * 0.25,
            ox + s * 0.75,
            oy + s * 0.75,
        );
    })
}

/// Draws a square stop glyph inside `size`.
pub fn stop_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.24,
            oy + s * 0.24,
            ox + s * 0.76,
            oy + s * 0.76,
        );
    })
}

/// Draws a warning triangle with an exclamation mark inside `size`.
pub fn alert_triangle_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.55, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.90), px(oy + s * 0.84)));
        path.line_to(point(px(ox + s * 0.10), px(oy + s * 0.84)));
        path.close();
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.38,
            ox + s * 0.50,
            oy + s * 0.57,
        );
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.70,
            ox + s * 0.50,
            oy + s * 0.71,
        );
    })
}

/// Draws a circular info glyph (`i` inside a circle) inside `size`.
pub fn info_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.36);
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.45,
            ox + s * 0.50,
            oy + s * 0.70,
        );
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.31,
            ox + s * 0.50,
            oy + s * 0.32,
        );
    })
}

/// Draws a circular attention/waiting-for-input alert glyph inside `size`.
pub fn pause_alert_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.36);
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.30,
            ox + s * 0.50,
            oy + s * 0.54,
        );
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.66,
            ox + s * 0.50,
            oy + s * 0.70,
        );
    })
}

/// Draws a shield outline icon inside `size`.
pub fn shield_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.82), px(oy + s * 0.26)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.60)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.22), px(oy + s * 0.60)));
        path.line_to(point(px(ox + s * 0.18), px(oy + s * 0.26)));
        path.close();
    })
}

/// Draws a pushpin outline icon inside `size` (pinned sessions and projects).
pub fn pin_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.36), px(oy + s * 0.12)));
        path.line_to(point(px(ox + s * 0.64), px(oy + s * 0.12)));
        path.line_to(point(px(ox + s * 0.60), px(oy + s * 0.42)));
        path.line_to(point(px(ox + s * 0.76), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.42)));
        path.close();
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.58,
            ox + s * 0.50,
            oy + s * 0.90,
        );
    })
}

/// Draws a padlock outline icon inside `size`.
pub fn lock_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.22,
            oy + s * 0.46,
            ox + s * 0.78,
            oy + s * 0.84,
        );
        let r = s * 0.16;
        path.move_to(point(px(ox + s * 0.34), px(oy + s * 0.46)));
        path.line_to(point(px(ox + s * 0.34), px(oy + s * 0.30)));
        path.arc_to(
            point(px(r), px(r)),
            px(0.0),
            false,
            true,
            point(px(ox + s * 0.66), px(oy + s * 0.30)),
        );
        path.line_to(point(px(ox + s * 0.66), px(oy + s * 0.46)));
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.60,
            ox + s * 0.50,
            oy + s * 0.70,
        );
    })
}

/// Draws a five-point star icon (filled when `filled`, crisp outline otherwise).
pub fn star_icon(filled: bool, color: Hsla, size: Pixels) -> impl IntoElement {
    let stroke_w = (!filled).then_some(1.35);
    path_icon(color, size, stroke_w, |path, ox, oy, s| {
        let cx = ox + s * 0.5;
        let cy = oy + s * 0.52;
        let r_outer = s * 0.40;
        let r_inner = s * 0.18;
        for i in 0..10 {
            let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
            let r = if i % 2 == 0 { r_outer } else { r_inner };
            let x = cx + angle.cos() * r;
            let y = cy + angle.sin() * r;
            if i == 0 {
                path.move_to(point(px(x), px(y)));
            } else {
                path.line_to(point(px(x), px(y)));
            }
        }
        path.close();
    })
}

/// Draws a flame glyph (a promo is running): an outline teardrop with a notch
/// that leaves the tongue pointing up and to the right.
pub fn flame_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        let at = |x: f32, y: f32| point(px(ox + s * x), px(oy + s * y));
        path.move_to(at(0.50, 0.92));
        path.curve_to(at(0.17, 0.64), at(0.17, 0.92));
        path.curve_to(at(0.33, 0.30), at(0.17, 0.46));
        path.curve_to(at(0.43, 0.52), at(0.33, 0.44));
        path.curve_to(at(0.60, 0.06), at(0.40, 0.24));
        path.curve_to(at(0.74, 0.40), at(0.62, 0.26));
        path.curve_to(at(0.83, 0.64), at(0.83, 0.50));
        path.curve_to(at(0.50, 0.92), at(0.83, 0.92));
        path.close();
    })
}

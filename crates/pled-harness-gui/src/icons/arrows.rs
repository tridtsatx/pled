//! Directional, chevron, and refresh vector icons.

use gpui::{Hsla, IntoElement, Pixels, point, px};

use super::{add_line, stroke_icon};

/// Draws a right-pointing (`open = false`) or down-pointing (`open = true`) chevron.
pub fn chevron_icon(open: bool, color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, move |path, ox, oy, s| {
        let cx = ox + s * 0.5;
        let cy = oy + s * 0.5;
        let arm = s * 0.24;
        if open {
            path.move_to(point(px(cx - arm), px(cy - arm * 0.55)));
            path.line_to(point(px(cx), px(cy + arm * 0.55)));
            path.line_to(point(px(cx + arm), px(cy - arm * 0.55)));
        } else {
            path.move_to(point(px(cx - arm * 0.55), px(cy - arm)));
            path.line_to(point(px(cx + arm * 0.55), px(cy)));
            path.line_to(point(px(cx - arm * 0.55), px(cy + arm)));
        }
    })
}

/// Draws a left-pointing arrow glyph inside `size`.
pub fn arrow_left_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.78,
            oy + s * 0.50,
            ox + s * 0.22,
            oy + s * 0.50,
        );
        path.move_to(point(px(ox + s * 0.44), px(oy + s * 0.28)));
        path.line_to(point(px(ox + s * 0.22), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.44), px(oy + s * 0.72)));
    })
}

/// Draws a right-pointing arrow glyph inside `size`.
pub fn arrow_right_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.22,
            oy + s * 0.50,
            ox + s * 0.78,
            oy + s * 0.50,
        );
        path.move_to(point(px(ox + s * 0.56), px(oy + s * 0.28)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.56), px(oy + s * 0.72)));
    })
}

/// Draws an up-pointing arrow glyph inside `size`.
pub fn arrow_up_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.82,
            ox + s * 0.50,
            oy + s * 0.20,
        );
        path.move_to(point(px(ox + s * 0.26), px(oy + s * 0.44)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.20)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.44)));
    })
}

/// Draws a down-pointing arrow glyph inside `size`.
pub fn arrow_down_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.18,
            ox + s * 0.50,
            oy + s * 0.80,
        );
        path.move_to(point(px(ox + s * 0.26), px(oy + s * 0.56)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.80)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.56)));
    })
}

/// Draws a diagonal top-right external-link arrow inside `size`.
pub fn arrow_up_right_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.26,
            oy + s * 0.74,
            ox + s * 0.74,
            oy + s * 0.26,
        );
        path.move_to(point(px(ox + s * 0.36), px(oy + s * 0.26)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.26)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.64)));
    })
}

/// Draws a return/enter (`↵`) glyph: a stem down from the top right that turns
/// left into an arrow pointing left.
pub fn enter_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.5, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.76), px(oy + s * 0.22)));
        path.line_to(point(px(ox + s * 0.76), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.58)));
        path.move_to(point(px(ox + s * 0.40), px(oy + s * 0.42)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.74)));
    })
}

/// Draws a circular refresh arrow glyph inside `size`.
pub fn refresh_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.78), px(oy + s * 0.36)));
        path.curve_to(
            point(px(ox + s * 0.24), px(oy + s * 0.38)),
            point(px(ox + s * 0.50), px(oy + s * 0.12)),
        );
        path.curve_to(
            point(px(ox + s * 0.52), px(oy + s * 0.80)),
            point(px(ox + s * 0.16), px(oy + s * 0.68)),
        );
        path.curve_to(
            point(px(ox + s * 0.78), px(oy + s * 0.64)),
            point(px(ox + s * 0.70), px(oy + s * 0.80)),
        );
        path.move_to(point(px(ox + s * 0.78), px(oy + s * 0.18)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.38)));
    })
}

//! Crisp vector stroke and filled icons, drawn as SVG (no system icon font required).

mod arrows;
mod brand;
mod files;
mod objects;
mod pen;
mod status;

pub use arrows::*;
pub use brand::{brand_icon, provider_icon};
pub use files::*;
pub use objects::*;
pub use status::*;

use gpui::prelude::*;
use gpui::{Hsla, IntoElement, Pixels, point, px, svg};

use pen::Pen;

/// Renders a square-framed vector stroke icon of `size` using `stroke_w` px strokes.
pub(super) fn stroke_icon<F>(color: Hsla, size: Pixels, stroke_w: f32, draw: F) -> impl IntoElement
where
    F: FnOnce(&mut Pen, f32, f32, f32),
{
    path_icon(color, size, Some(stroke_w), draw)
}

/// Renders a square-framed vector icon of `size`, either stroked (`Some(w)`) or filled (`None`).
///
/// `draw` writes the shape into a square of side `s` at `(ox, oy)`; it runs once,
/// here, and the result is rasterised as an SVG (see [`pen`]) at the display's
/// scale, so the icon is as smooth as the brand icons.
pub(super) fn path_icon<F>(
    color: Hsla,
    size: Pixels,
    stroke_w: Option<f32>,
    draw: F,
) -> impl IntoElement
where
    F: FnOnce(&mut Pen, f32, f32, f32),
{
    let mut pen = Pen::default();
    draw(&mut pen, 0.0, 0.0, pen::VIEW);
    let document = pen.into_svg(stroke_w, f32::from(size));
    svg()
        .data(document.as_bytes())
        .size(size)
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

/// Appends a straight line segment from `(x1, y1)` to `(x2, y2)`.
pub(super) fn add_line(path: &mut Pen, x1: f32, y1: f32, x2: f32, y2: f32) {
    path.move_to(point(px(x1), px(y1)));
    path.line_to(point(px(x2), px(y2)));
}

/// Appends a closed axis-aligned rectangle from `(x1, y1)` to `(x2, y2)`.
pub(super) fn add_rect(path: &mut Pen, x1: f32, y1: f32, x2: f32, y2: f32) {
    path.move_to(point(px(x1), px(y1)));
    path.line_to(point(px(x2), px(y1)));
    path.line_to(point(px(x2), px(y2)));
    path.line_to(point(px(x1), px(y2)));
    path.close();
}

/// Appends a circle centered at `(cx, cy)` with radius `r`.
pub(super) fn add_circle(path: &mut Pen, cx: f32, cy: f32, r: f32) {
    let radii = point(px(r), px(r));
    path.move_to(point(px(cx + r), px(cy)));
    path.arc_to(radii, px(0.0), false, true, point(px(cx - r), px(cy)));
    path.arc_to(radii, px(0.0), false, true, point(px(cx + r), px(cy)));
}

/// Draws a Tabler-style layout-sidebar-left icon inside `size`.
pub fn layout_sidebar_left_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.16,
            ox + s * 0.84,
            oy + s * 0.84,
        );
        add_line(
            path,
            ox + s * 0.38,
            oy + s * 0.16,
            ox + s * 0.38,
            oy + s * 0.84,
        );
    })
}

/// Draws a Tabler-style layout-sidebar-right icon inside `size`.
pub fn layout_sidebar_right_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.16,
            ox + s * 0.84,
            oy + s * 0.84,
        );
        add_line(
            path,
            ox + s * 0.62,
            oy + s * 0.16,
            ox + s * 0.62,
            oy + s * 0.84,
        );
    })
}

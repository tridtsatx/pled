//! File, folder, editing, clipboard, and document vector icons.

use gpui::{Hsla, IntoElement, Pixels, point, px};

use super::{add_circle, add_line, add_rect, stroke_icon};

/// Draws a dog-eared text file icon inside `size`.
pub fn file_text_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.24), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.86)));
        path.close();
        add_line(
            path,
            ox + s * 0.36,
            oy + s * 0.48,
            ox + s * 0.66,
            oy + s * 0.48,
        );
        add_line(
            path,
            ox + s * 0.36,
            oy + s * 0.66,
            ox + s * 0.66,
            oy + s * 0.66,
        );
    })
}

/// Draws a dog-eared file icon with a plus sign inside `size`.
pub fn file_plus_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.24), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.86)));
        path.close();
        add_line(
            path,
            ox + s * 0.51,
            oy + s * 0.46,
            ox + s * 0.51,
            oy + s * 0.72,
        );
        add_line(
            path,
            ox + s * 0.38,
            oy + s * 0.59,
            ox + s * 0.64,
            oy + s * 0.59,
        );
    })
}

/// Draws a picture frame with a sun and a hill inside `size`.
pub fn image_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.20,
            ox + s * 0.84,
            oy + s * 0.80,
        );
        add_circle(path, ox + s * 0.36, oy + s * 0.40, s * 0.07);
        path.move_to(point(px(ox + s * 0.16), px(oy + s * 0.70)));
        path.line_to(point(px(ox + s * 0.42), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.60), px(oy + s * 0.66)));
        path.line_to(point(px(ox + s * 0.72), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.68)));
    })
}

/// Draws a closed folder icon inside `size`.
pub fn folder_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.14), px(oy + s * 0.22)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.22)));
        path.line_to(point(px(ox + s * 0.48), px(oy + s * 0.32)));
        path.line_to(point(px(ox + s * 0.86), px(oy + s * 0.32)));
        path.line_to(point(px(ox + s * 0.86), px(oy + s * 0.80)));
        path.line_to(point(px(ox + s * 0.14), px(oy + s * 0.80)));
        path.close();
    })
}

/// Draws an open folder icon inside `size`.
pub fn folder_open_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.14), px(oy + s * 0.78)));
        path.line_to(point(px(ox + s * 0.14), px(oy + s * 0.24)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.24)));
        path.line_to(point(px(ox + s * 0.48), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.78), px(oy + s * 0.46)));

        path.move_to(point(px(ox + s * 0.14), px(oy + s * 0.78)));
        path.line_to(point(px(ox + s * 0.28), px(oy + s * 0.46)));
        path.line_to(point(px(ox + s * 0.88), px(oy + s * 0.46)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.78)));
        path.close();
    })
}

/// Draws a double-page copy icon inside `size`.
pub fn copy_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.25, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.34,
            oy + s * 0.34,
            ox + s * 0.84,
            oy + s * 0.84,
        );
        path.move_to(point(px(ox + s * 0.16), px(oy + s * 0.64)));
        path.line_to(point(px(ox + s * 0.16), px(oy + s * 0.16)));
        path.line_to(point(px(ox + s * 0.64), px(oy + s * 0.16)));
    })
}

/// Draws a diagonal pencil outline inside `size`.
pub fn pencil_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.20), px(oy + s * 0.80)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.60)));
        path.line_to(point(px(ox + s * 0.68), px(oy + s * 0.16)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.32)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.76)));
        path.close();
    })
}

/// Draws a trash-can delete icon inside `size`.
pub fn trash_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.20,
            oy + s * 0.28,
            ox + s * 0.80,
            oy + s * 0.28,
        );
        add_line(
            path,
            ox + s * 0.38,
            oy + s * 0.18,
            ox + s * 0.62,
            oy + s * 0.18,
        );
        path.move_to(point(px(ox + s * 0.28), px(oy + s * 0.28)));
        path.line_to(point(px(ox + s * 0.32), px(oy + s * 0.84)));
        path.line_to(point(px(ox + s * 0.68), px(oy + s * 0.84)));
        path.line_to(point(px(ox + s * 0.72), px(oy + s * 0.28)));
    })
}

/// Draws a scissors prune/trim icon inside `size`.
pub fn scissors_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.28, oy + s * 0.30, s * 0.11);
        add_circle(path, ox + s * 0.28, oy + s * 0.70, s * 0.11);
        add_line(
            path,
            ox + s * 0.36,
            oy + s * 0.38,
            ox + s * 0.82,
            oy + s * 0.76,
        );
        add_line(
            path,
            ox + s * 0.36,
            oy + s * 0.62,
            ox + s * 0.82,
            oy + s * 0.24,
        );
    })
}

/// Draws a markdown badge icon inside `size`.
pub fn markdown_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.3, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.12,
            oy + s * 0.24,
            ox + s * 0.88,
            oy + s * 0.76,
        );
        path.move_to(point(px(ox + s * 0.25), px(oy + s * 0.62)));
        path.line_to(point(px(ox + s * 0.25), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.37), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.49), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.49), px(oy + s * 0.62)));
        add_line(
            path,
            ox + s * 0.70,
            oy + s * 0.38,
            ox + s * 0.70,
            oy + s * 0.62,
        );
        path.move_to(point(px(ox + s * 0.61), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.70), px(oy + s * 0.62)));
        path.line_to(point(px(ox + s * 0.79), px(oy + s * 0.52)));
    })
}

/// Draws a double-quote glyph inside `size`.
pub fn quote_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.18,
            oy + s * 0.32,
            ox + s * 0.42,
            oy + s * 0.56,
        );
        add_line(
            path,
            ox + s * 0.42,
            oy + s * 0.56,
            ox + s * 0.34,
            oy + s * 0.72,
        );
        add_rect(
            path,
            ox + s * 0.58,
            oy + s * 0.32,
            ox + s * 0.82,
            oy + s * 0.56,
        );
        add_line(
            path,
            ox + s * 0.82,
            oy + s * 0.56,
            ox + s * 0.74,
            oy + s * 0.72,
        );
    })
}

//! A file path on one line: the file name whole and strong, the directory before it dimmed
//! and cut with an ellipsis (at its start, so the folders nearest the file stay) when the
//! row is too narrow. Hard-clipping the whole string lost exactly the part that matters.

use gpui::prelude::*;
use gpui::{Div, Hsla, div};

/// Splits `path` after its last separator: `("crates/app/src/", "main.rs")`. A path without
/// one, or one ending in a separator (a folder), is all name.
pub fn split_path(path: &str) -> (&str, &str) {
    match path.rfind(['/', '\\']) {
        Some(at) if at + 1 < path.len() => path.split_at(at + 1),
        _ => ("", path),
    }
}

/// The path as one shrinkable row. The caller sets the font and size and the width it may
/// take (`flex_1`, `max_w`): this row only needs a bounded parent to cut the directory in.
pub fn path_label(path: &str, dir_color: Hsla, name_color: Hsla) -> Div {
    let (dir, name) = split_path(path);
    div()
        .flex()
        .flex_row()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .when(!dir.is_empty(), |row| {
            row.child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .overflow_hidden()
                    .text_ellipsis_start()
                    .text_color(dir_color)
                    .child(dir.to_owned()),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .text_color(name_color)
                .child(name.to_owned()),
        )
}

#[cfg(test)]
#[path = "path_label_tests.rs"]
mod path_label_tests;

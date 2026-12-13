//! Size of a web page screenshot's frame: a width, and the height the browser window's aspect
//! ratio gives it. Pure; `link_strip::render_shot` draws it.

use crate::files::preview::WINDOW;

/// `(width, height)` of a frame `width` wide, in whole pixels: the shot is the browser
/// window's 1280×800, so the frame keeps that aspect ratio at any width.
pub fn shot_size(width: f32) -> (f32, f32) {
    let (w, h) = WINDOW;
    (width, (width * h as f32 / w as f32).round())
}

#[cfg(test)]
#[path = "shot_size_tests.rs"]
mod shot_size_tests;

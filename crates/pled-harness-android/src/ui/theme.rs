//! Colors and type, taken from the desktop GUI's "graphite" dark theme.

use gpui::{Rgba, rgb};

macro_rules! colors {
    ($($name:ident = $hex:literal),* $(,)?) => {
        $(pub fn $name() -> Rgba { rgb($hex) })*
    };
}

colors! {
    bg = 0x161616,
    surface = 0x1d1d1d,
    raised = 0x262626,
    line = 0x2f2f2f,
    fg = 0xd4d4d4,
    strong = 0xf0f0f0,
    dim = 0x8f8f8f,
    faint = 0x6f6f6f,
    accent = 0xd9d9d9,
    on_accent = 0x141414,
    green = 0x98c379,
    red = 0xe46c6c,
    yellow = 0xf0c761,
    cyan = 0x6bb5d8,
    focus = 0x8c8c8c,
}

/// Android's monospace face (`/system/fonts/DroidSansMono.ttf`).
pub const MONO: &str = "Droid Sans Mono";
pub const BODY_SIZE: f32 = 16.0;
pub const SMALL_SIZE: f32 = 13.0;
/// The smallest comfortable touch target, in dp.
pub const TOUCH: f32 = 44.0;
pub const GUTTER: f32 = 16.0;

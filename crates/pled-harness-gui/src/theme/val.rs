//! Typed token values: what a theme token holds, how a TOML value parses into it and how it prints.
//!
//! Only the load/export path uses [`Val`]; the baked [`super::Theme`] stores plain `Hsla` /
//! `Pixels` fields that widgets read directly.

use gpui::{Hsla, Pixels, Rgba, SharedString, px};

use super::parse_hex_color;

/// Longest font family name a theme may ask for (names are matched against the registered fonts).
const MAX_FONT_NAME_CHARS: usize = 96;
/// Largest pixel value a shape/spacing/typography token accepts.
const MAX_PX: f32 = 4096.0;

/// One token value of any kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Color(Hsla),
    Px(Pixels),
    Num(f32),
    Font(SharedString),
}

/// The kind of value a token holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Color,
    Px,
    Num,
    Font,
}

/// Maps a marker type to its stored Rust type and [`Val`] variant; used by the token macros.
pub trait ValKind {
    type Ty;
    const KIND: Kind;
    fn wrap(value: &Self::Ty) -> Val;
    fn unwrap(value: Val) -> Option<Self::Ty>;
}

/// Marker for `Hsla` tokens.
pub struct KColor;
/// Marker for `Pixels` tokens.
pub struct KPx;
/// Marker for plain `f32` tokens.
pub struct KNum;
/// Marker for font family name tokens.
pub struct KFont;

impl ValKind for KColor {
    type Ty = Hsla;
    const KIND: Kind = Kind::Color;
    fn wrap(value: &Hsla) -> Val {
        Val::Color(*value)
    }
    fn unwrap(value: Val) -> Option<Hsla> {
        match value {
            Val::Color(color) => Some(color),
            Val::Px(_) | Val::Num(_) | Val::Font(_) => None,
        }
    }
}

impl ValKind for KPx {
    type Ty = Pixels;
    const KIND: Kind = Kind::Px;
    fn wrap(value: &Pixels) -> Val {
        Val::Px(*value)
    }
    fn unwrap(value: Val) -> Option<Pixels> {
        match value {
            Val::Px(pixels) => Some(pixels),
            Val::Color(_) | Val::Num(_) | Val::Font(_) => None,
        }
    }
}

impl ValKind for KNum {
    type Ty = f32;
    const KIND: Kind = Kind::Num;
    fn wrap(value: &f32) -> Val {
        Val::Num(*value)
    }
    fn unwrap(value: Val) -> Option<f32> {
        match value {
            Val::Num(num) => Some(num),
            Val::Color(_) | Val::Px(_) | Val::Font(_) => None,
        }
    }
}

impl ValKind for KFont {
    type Ty = SharedString;
    const KIND: Kind = Kind::Font;
    fn wrap(value: &SharedString) -> Val {
        Val::Font(value.clone())
    }
    fn unwrap(value: Val) -> Option<SharedString> {
        match value {
            Val::Font(name) => Some(name),
            Val::Color(_) | Val::Px(_) | Val::Num(_) => None,
        }
    }
}

/// Parses a TOML value into `kind`, or explains what was expected.
pub fn parse_val(kind: Kind, value: &toml_edit::Value) -> Result<Val, String> {
    match kind {
        Kind::Color => {
            let text = value.as_str().ok_or_else(|| {
                "expected a color string like \"#1a1a1a\" or \"#1a1a1a80\"".to_owned()
            })?;
            parse_hex_color(text)
                .map(Val::Color)
                .ok_or_else(|| format!("invalid color {text:?}: expected #rrggbb or #rrggbbaa"))
        }
        Kind::Px => {
            let number = number(value).ok_or_else(|| "expected a number of pixels".to_owned())?;
            if !(0.0..=MAX_PX).contains(&number) {
                return Err(format!("{number} is out of range (0 to {MAX_PX})"));
            }
            Ok(Val::Px(px(number)))
        }
        Kind::Num => {
            let number = number(value).ok_or_else(|| "expected a number".to_owned())?;
            Ok(Val::Num(number))
        }
        Kind::Font => {
            let text = value
                .as_str()
                .ok_or_else(|| "expected a font family name string".to_owned())?
                .trim();
            if text.is_empty() || text.chars().count() > MAX_FONT_NAME_CHARS {
                return Err(format!(
                    "font family name must be 1 to {MAX_FONT_NAME_CHARS} characters"
                ));
            }
            Ok(Val::Font(SharedString::from(text.to_owned())))
        }
    }
}

fn number(value: &toml_edit::Value) -> Option<f32> {
    let number = value
        .as_float()
        .or_else(|| value.as_integer().map(|int| int as f64))?;
    (number.is_finite()).then_some(number as f32)
}

/// Prints `value` the way theme files spell it.
pub fn format_val(value: &Val) -> String {
    match value {
        Val::Color(color) => format_color(*color),
        Val::Px(pixels) => format_number(f32::from(*pixels)),
        Val::Num(num) => format_number(*num),
        Val::Font(name) => format!("{:?}", name.as_ref()),
    }
}

/// `#rrggbb`, or `#rrggbbaa` when the color is not opaque.
pub fn format_color(color: Hsla) -> String {
    let rgba: Rgba = color.into();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b, a) = (
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b),
        channel(rgba.a),
    );
    if a == 255 {
        format!("\"#{r:02x}{g:02x}{b:02x}\"")
    } else {
        format!("\"#{r:02x}{g:02x}{b:02x}{a:02x}\"")
    }
}

/// Shortest decimal form with at most two fraction digits (`12.5`, `3`, `0.07`); always valid TOML.
fn format_number(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
#[path = "val_tests.rs"]
mod val_tests;

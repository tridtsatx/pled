//! The value of one placeable: a number (drives plural selection) or text.

use fluent_bundle::FluentValue;

/// A message argument. Build it with `Arg::from(value)`; the `t!` macro does that for you.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Num(f64),
    Str(String),
}

impl Arg {
    pub(crate) fn to_fluent(&self) -> FluentValue<'_> {
        match self {
            Arg::Num(n) => FluentValue::from(*n),
            Arg::Str(s) => FluentValue::from(s.as_str()),
        }
    }
}

macro_rules! num_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg {
            // Counts here are small enough that `f64` is exact.
            fn from(n: $t) -> Self { Arg::Num(n as f64) }
        }
    )*};
}
num_from!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, f32, f64);

impl From<&str> for Arg {
    fn from(s: &str) -> Self {
        Arg::Str(s.to_owned())
    }
}

impl From<String> for Arg {
    fn from(s: String) -> Self {
        Arg::Str(s)
    }
}

impl From<&String> for Arg {
    fn from(s: &String) -> Self {
        Arg::Str(s.clone())
    }
}

impl From<&std::borrow::Cow<'_, str>> for Arg {
    fn from(s: &std::borrow::Cow<'_, str>) -> Self {
        Arg::Str(s.as_ref().to_owned())
    }
}

impl From<std::borrow::Cow<'_, str>> for Arg {
    fn from(s: std::borrow::Cow<'_, str>) -> Self {
        Arg::Str(s.into_owned())
    }
}

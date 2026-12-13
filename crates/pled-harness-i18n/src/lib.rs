//! Messages a person reads, in the language they chose.
//!
//! ```
//! use pled_harness_i18n::t;
//!
//! assert_eq!(t!("lang-name"), "English");
//! // Placeables and plurals: `{ $count -> [one] ... *[other] ... }` in the `.ftl` file.
//! assert_eq!(t!("app-sessions-bulk-delete-ok", done = 3), "deleted 3 sessions");
//! ```
//!
//! English and Russian are embedded; `<config dir>/locales/<lang>.ftl` adds a language or
//! overrides single messages. A message a language lacks comes out in English, and one
//! English lacks comes out as its key (never a panic; the source scan in `tests/` fails the
//! build for it). See `README.md` for how to add a string.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod arg;
pub mod catalog;
mod global;
pub mod locale;
mod localizer;
pub mod template;

pub use arg::Arg;
pub use global::{
    Language, available_languages, current_language, generation, init, reload, set_language, tr,
    tr_args, tr_or,
};
pub use locale::{AUTO, FALLBACK};
pub use localizer::{LoadReport, Localizer, UserFiles};

/// The text of message `key`, with named arguments:
/// `t!("files-found", count = n, dir = &name)`.
///
/// The key must be a string literal: the tests scan the sources for `t!("...")` and check
/// each against the English files and the arguments against its placeables.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::tr($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::tr_args($key, &[$((stringify!($name), $crate::Arg::from($value))),+])
    };
}

/// A message key kept as data (a table of labels, an enum's `key()` method): resolve it
/// later with [`tr`]. Scanned by the same tests as `t!`.
#[macro_export]
macro_rules! key {
    ($key:literal) => {
        $key
    };
}

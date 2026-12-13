//! Keybinding definitions, parser, formatter and keymap configuration (spec §6).

mod actions;
mod keymap;
mod parser;

pub use actions::{ACTION_NAMES, Action, Scope};
pub use keymap::Keymap;
pub use parser::{Binding, BindingError, format_binding, matches_key, parse_binding};

#[cfg(test)]
#[path = "binding_tests.rs"]
mod binding_tests;

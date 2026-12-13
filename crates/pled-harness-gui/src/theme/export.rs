//! Writing a baked theme back out as a commented TOML file. The output lists every token with its
//! one-line description, so an exported theme doubles as the reference of what can be themed.

use std::fmt::Write as _;

use super::Theme;
use super::ThemeMode;
use super::components::COMPONENT_TOKENS;
use super::tokens::{BASE_TOKENS, Token, section_doc};
use super::val::format_val;

/// Renders `theme` as a complete theme file. Component values equal to what the base tokens
/// derive are written commented out (they follow the base tokens until uncommented).
pub fn export_theme(theme: &Theme) -> String {
    let mut out = String::new();
    let appearance = match theme.mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    out.push_str(
        "# Pled Harness GUI theme. Every token is listed with a short description.\n\
         # Delete any line to inherit it from `extends` (or from the builtin theme when there is none).\n\
         # Colors are #rrggbb or #rrggbbaa; sizes are pixels. Unknown keys only produce a warning.\n\n",
    );
    let _ = writeln!(out, "[meta]");
    let _ = writeln!(out, "name = {:?}", theme.name.as_ref());
    let _ = writeln!(out, "appearance = \"{appearance}\"");
    let _ = writeln!(
        out,
        "# extends = \"graphite\"  # start from another theme and set only what differs"
    );

    let mut section = "";
    for token in BASE_TOKENS.iter().chain(COMPONENT_TOKENS.iter()) {
        if token.section() != section {
            section = token.section();
            write_section_header(&mut out, token);
        }
        let value = format_val(&(token.get)(theme));
        let follows_base = token
            .default
            .is_some_and(|default| (default)(theme) == (token.get)(theme));
        let comment = if follows_base { "# " } else { "" };
        let _ = writeln!(out, "{comment}{} = {value}  # {}", token.key(), token.doc);
    }
    out
}

fn write_section_header(out: &mut String, token: &Token) {
    let section = token.section();
    out.push('\n');
    if let Some(doc) = section_doc(section) {
        let _ = writeln!(out, "# {doc}");
    } else if let Some(component) = section.strip_prefix("components.") {
        let _ = writeln!(
            out,
            "# Component `{component}`: values stay commented out while they follow the tokens above; \
             uncomment one to pin it."
        );
    }
    let _ = writeln!(out, "[{section}]");
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod export_tests;

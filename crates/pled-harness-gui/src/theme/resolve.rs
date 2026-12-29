//! Turning a theme name into one baked [`Theme`]: follows `extends`, applies every layer's tokens
//! in order, derives the component styles from the final base tokens, then applies the component
//! overrides. The result is a flat, fully typed value; nothing here runs while rendering.

use std::collections::HashSet;

use gpui::SharedString;

use super::ThemeMode;
use super::components::Components;
use super::doc::{Assignment, ThemeDoc, parse_doc, valid_theme_id};
use super::error::{Diagnostic, ThemeError};
use super::{DARK_THEME_ID, LIGHT_THEME_ID, Theme};

/// Longest `extends` chain followed (a theme, its parent, ...), a guard against absurd files.
const MAX_EXTENDS_DEPTH: usize = 8;

/// Where theme files come from; the directory in production, a map in tests.
pub trait ThemeSource {
    /// The text of theme `id`, or `None` when there is no such theme.
    fn read(&self, id: &str) -> Result<Option<String>, ThemeError>;
}

/// A baked theme plus the warnings its files produced.
#[derive(Debug)]
pub struct Resolved {
    pub theme: Theme,
    pub warnings: Vec<Diagnostic>,
}

/// The builtin theme called `id` (the retired `pled-dark` still means graphite).
pub fn builtin(id: &str) -> Option<Theme> {
    match id {
        DARK_THEME_ID | "pled-dark" => Some(Theme::dark()),
        LIGHT_THEME_ID => Some(Theme::light()),
        _ => None,
    }
}

/// Resolves `id` (a builtin or a theme file) into a baked theme.
///
/// `font_available` says whether a font family is registered with the text system; a theme naming
/// an unknown family keeps the base family and gets a warning (font files are never loaded from
/// themes).
pub fn resolve(
    id: &str,
    source: &dyn ThemeSource,
    font_available: &dyn Fn(&str) -> bool,
) -> Result<Resolved, ThemeError> {
    let mut chain: Vec<(String, ThemeDoc)> = Vec::new();
    let mut visited: Vec<String> = Vec::new();
    let mut cursor = id.to_owned();
    let base = loop {
        if let Some(theme) = builtin(&cursor) {
            break theme;
        }
        if visited.contains(&cursor) {
            visited.push(cursor);
            return Err(ThemeError::Cycle(visited));
        }
        if !valid_theme_id(&cursor) {
            return Err(ThemeError::BadName(cursor));
        }
        if visited.len() >= MAX_EXTENDS_DEPTH {
            return Err(ThemeError::Invalid(vec![Diagnostic::file_level(
                &format!("{id}.toml"),
                format!("extends chain is deeper than {MAX_EXTENDS_DEPTH} themes"),
            )]));
        }
        visited.push(cursor.clone());
        let text = source
            .read(&cursor)?
            .ok_or_else(|| ThemeError::NotFound(cursor.clone()))?;
        let doc = parse_doc(&format!("{cursor}.toml"), &text)?;
        let parent = doc.meta.extends.clone();
        let appearance = doc.meta.appearance;
        chain.push((cursor.clone(), doc));
        match parent {
            Some(parent) => cursor = parent,
            None => {
                break match appearance {
                    Some(ThemeMode::Light) => Theme::light(),
                    Some(ThemeMode::Dark) | None => Theme::dark(),
                };
            }
        }
    };

    let mut warnings: Vec<Diagnostic> = Vec::new();
    let mut theme = base;
    let default_fonts = (theme.fonts.ui.clone(), theme.fonts.mono.clone());
    // Layers apply root first, so a child's value wins over its parent's.
    let layers: Vec<&ThemeDoc> = chain.iter().rev().map(|(_, doc)| doc).collect();

    apply(
        &mut theme,
        layers.iter().flat_map(|doc| &doc.assignments),
        |a| !a.token.late && a.token.default.is_none(),
    );
    apply_late(&mut theme, &layers);
    theme.components = Components::derive(&theme);
    apply(
        &mut theme,
        layers.iter().flat_map(|doc| &doc.assignments),
        |a| a.token.default.is_some(),
    );

    if let Some(appearance) = layers.iter().rev().find_map(|doc| doc.meta.appearance) {
        theme.mode = appearance;
    }
    theme.id = SharedString::from(id.to_owned());
    theme.name = chain
        .first()
        .map(|(file_id, doc)| doc.meta.name.clone().unwrap_or_else(|| file_id.clone()))
        .map_or_else(|| theme.name.clone(), SharedString::from);

    let leaf_file = format!("{id}.toml");
    check_font(
        &mut theme.fonts.ui,
        &default_fonts.0,
        "typography.ui",
        &leaf_file,
        font_available,
        &mut warnings,
    );
    check_font(
        &mut theme.fonts.mono,
        &default_fonts.1,
        "typography.mono",
        &leaf_file,
        font_available,
        &mut warnings,
    );

    for (_, doc) in &chain {
        warnings.extend(doc.warnings.iter().cloned());
    }
    Ok(Resolved { theme, warnings })
}

fn apply<'a>(
    theme: &mut Theme,
    assignments: impl Iterator<Item = &'a Assignment>,
    keep: impl Fn(&Assignment) -> bool,
) {
    for assignment in assignments.filter(|a| keep(a)) {
        (assignment.token.set)(theme, assignment.value.clone());
    }
}

/// Late tokens (the spacing density) apply once, from the layer closest to the leaf that sets them,
/// so a child's density replaces its parent's instead of compounding with it.
fn apply_late(theme: &mut Theme, layers: &[&ThemeDoc]) {
    let mut seen = HashSet::new();
    for assignment in layers
        .iter()
        .rev()
        .flat_map(|doc| &doc.assignments)
        .filter(|a| a.token.late)
    {
        if seen.insert(assignment.token.path) {
            (assignment.token.set)(theme, assignment.value.clone());
        }
    }
}

fn check_font(
    slot: &mut SharedString,
    fallback: &SharedString,
    path: &str,
    file: &str,
    font_available: &dyn Fn(&str) -> bool,
    warnings: &mut Vec<Diagnostic>,
) {
    if slot != fallback && !font_available(slot.as_ref()) {
        warnings.push(Diagnostic::file_level(
            file,
            format!(
                "`{path}`: font {:?} is not embedded or installed; using {:?}",
                slot.as_ref(),
                fallback.as_ref()
            ),
        ));
        *slot = fallback.clone();
    }
}

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod resolve_tests;

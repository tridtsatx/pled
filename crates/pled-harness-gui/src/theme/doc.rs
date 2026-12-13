//! Parsing one theme file into a flat list of token assignments plus metadata.
//!
//! Strict where it matters: TOML syntax errors and values of the wrong type or range reject the
//! file (with `file:line:col`); unknown keys only produce warnings so a theme written for a newer
//! version still loads.

use toml_edit::{ImDocument, Item, TableLike};

use super::ThemeMode;
use super::error::{Diagnostic, MAX_DIAGNOSTICS, ThemeError};
use super::tokens::{Token, all_tokens, find_token};
use super::val::{Kind, Val, parse_val};

/// Longest theme file name (without extension) and `extends` target accepted.
const MAX_ID_CHARS: usize = 64;

/// The `[meta]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// Display name; the file stem when absent.
    pub name: Option<String>,
    pub appearance: Option<ThemeMode>,
    /// The theme (builtin or file) whose tokens this one starts from.
    pub extends: Option<String>,
    pub description: Option<String>,
}

/// One `key = value` the file sets.
#[derive(Clone, Debug)]
pub struct Assignment {
    pub token: &'static Token,
    pub value: Val,
}

/// A parsed theme file.
#[derive(Clone, Debug, Default)]
pub struct ThemeDoc {
    pub meta: Meta,
    pub assignments: Vec<Assignment>,
    pub warnings: Vec<Diagnostic>,
}

/// Whether `id` can name a theme file: letters, digits, `-` and `_` only (no path separators).
pub fn valid_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= MAX_ID_CHARS
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Parses `source` (the content of `file`) completely.
pub fn parse_doc(file: &str, source: &str) -> Result<ThemeDoc, ThemeError> {
    let document = parse_document(file, source)?;
    let root = document.as_table();
    let mut doc = ThemeDoc::default();
    let mut errors = Vec::new();

    if looks_like_terminal_palette(root) {
        return Err(ThemeError::Invalid(vec![Diagnostic::file_level(
            file,
            "this is a terminal palette (top-level name/light/colors), not a GUI theme; \
             GUI themes use [meta] and [colors]",
        )]));
    }

    let mut ctx = Walk {
        file,
        source,
        doc: &mut doc,
        errors: &mut errors,
    };
    for (key, item) in root.iter() {
        let span = root.get_key_value(key).and_then(|(k, _)| k.span());
        match (key, item.as_table_like()) {
            ("meta", Some(table)) => ctx.meta(table),
            (_, Some(table)) => ctx.walk(table, key),
            (_, None) => ctx.warn(span, format!("unknown top-level key `{key}`")),
        }
    }

    if errors.is_empty() {
        Ok(doc)
    } else {
        errors.truncate(MAX_DIAGNOSTICS);
        Err(ThemeError::Invalid(errors))
    }
}

/// Reads only `[meta]` (for listings); the rest of the file is not interpreted.
/// `Ok(None)` for a terminal palette, which shares the directory but is not a GUI theme.
pub fn read_meta(file: &str, source: &str) -> Result<Option<Meta>, ThemeError> {
    let document = parse_document(file, source)?;
    let root = document.as_table();
    if looks_like_terminal_palette(root) {
        return Ok(None);
    }
    let mut doc = ThemeDoc::default();
    let mut errors = Vec::new();
    if let Some(table) = root.get("meta").and_then(Item::as_table_like) {
        Walk {
            file,
            source,
            doc: &mut doc,
            errors: &mut errors,
        }
        .meta(table);
    }
    if errors.is_empty() {
        Ok(Some(doc.meta))
    } else {
        Err(ThemeError::Invalid(errors))
    }
}

fn parse_document<'a>(file: &str, source: &'a str) -> Result<ImDocument<&'a str>, ThemeError> {
    ImDocument::parse(source).map_err(|error| {
        ThemeError::Invalid(vec![Diagnostic::at(
            file,
            source,
            error.span(),
            error.message().to_owned(),
        )])
    })
}

/// The terminal client's palette files carry `name`/`light` at the top level; they share the themes
/// directory with GUI themes but are not ours to parse.
fn looks_like_terminal_palette(root: &toml_edit::Table) -> bool {
    !root.contains_key("meta")
        && (root.get("light").is_some_and(Item::is_value)
            || root.get("name").is_some_and(Item::is_value))
}

struct Walk<'a> {
    file: &'a str,
    source: &'a str,
    doc: &'a mut ThemeDoc,
    errors: &'a mut Vec<Diagnostic>,
}

impl Walk<'_> {
    fn warn(&mut self, span: Option<std::ops::Range<usize>>, message: String) {
        if self.doc.warnings.len() < MAX_DIAGNOSTICS {
            let diagnostic = Diagnostic::at(self.file, self.source, span, message);
            self.doc.warnings.push(diagnostic);
        }
    }

    fn error(&mut self, span: Option<std::ops::Range<usize>>, message: String) {
        let diagnostic = Diagnostic::at(self.file, self.source, span, message);
        self.errors.push(diagnostic);
    }

    fn meta(&mut self, table: &dyn TableLike) {
        for (key, item) in table.iter() {
            let key_span = table.get_key_value(key).and_then(|(k, _)| k.span());
            let Some(value) = item.as_value() else {
                self.warn(key_span, format!("unknown key `meta.{key}`"));
                continue;
            };
            let text = value.as_str();
            let span = item.span();
            match key {
                "name" | "description" => match text {
                    Some(text) => {
                        let text = Some(text.trim().to_owned());
                        if key == "name" {
                            self.doc.meta.name = text;
                        } else {
                            self.doc.meta.description = text;
                        }
                    }
                    None => self.error(span, format!("meta.{key} must be a string")),
                },
                "appearance" => match text {
                    Some("dark") => self.doc.meta.appearance = Some(ThemeMode::Dark),
                    Some("light") => self.doc.meta.appearance = Some(ThemeMode::Light),
                    _ => self.error(
                        span,
                        "meta.appearance must be \"dark\" or \"light\"".to_owned(),
                    ),
                },
                "extends" => match text {
                    Some(id) if valid_theme_id(id) => self.doc.meta.extends = Some(id.to_owned()),
                    _ => self.error(
                        span,
                        "meta.extends must be the name of a builtin or another theme file \
                         (letters, digits, '-' and '_')"
                            .to_owned(),
                    ),
                },
                _ => self.warn(key_span, format!("unknown key `meta.{key}`")),
            }
        }
    }

    fn walk(&mut self, table: &dyn TableLike, prefix: &str) {
        for (key, item) in table.iter() {
            let path = format!("{prefix}.{key}");
            let key_span = table.get_key_value(key).and_then(|(k, _)| k.span());
            let token = find_token(&path);
            match (item.as_table_like(), token) {
                (Some(_), Some(_)) => self.error(
                    item.span().or(key_span),
                    format!("`{path}` takes a single value, not a table"),
                ),
                (Some(inner), None) => self.walk(inner, &path),
                (None, Some(token)) => self.assign(token, item),
                (None, None) => {
                    let hint = suggestion(&path);
                    self.warn(key_span, format!("unknown key `{path}`{hint}"));
                }
            }
        }
    }

    fn assign(&mut self, token: &'static Token, item: &Item) {
        let span = item.span();
        let Some(value) = item.as_value() else {
            self.error(span, format!("`{}` takes a single value", token.path));
            return;
        };
        match parse_val(token.kind, value) {
            Ok(Val::Num(number)) if token.kind == Kind::Num => {
                let (low, high) = token.range.unwrap_or((f32::MIN, f32::MAX));
                if (low..=high).contains(&number) {
                    self.doc.assignments.push(Assignment {
                        token,
                        value: Val::Num(number),
                    });
                } else {
                    self.error(
                        span,
                        format!("`{}` must be between {low} and {high}", token.path),
                    );
                }
            }
            Ok(value) => self.doc.assignments.push(Assignment { token, value }),
            Err(message) => self.error(span, format!("`{}`: {message}", token.path)),
        }
    }
}

/// ` (did you mean `x`?)` when an unknown key is a near miss of a known key in the same section.
fn suggestion(path: &str) -> String {
    let Some((section, key)) = path.rsplit_once('.') else {
        return String::new();
    };
    all_tokens()
        .filter(|token| token.section() == section)
        .map(|token| (edit_distance(key, token.key()), token.key()))
        .filter(|(distance, _)| *distance <= 2)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, best)| format!(" (did you mean `{best}`?)"))
        .unwrap_or_default()
}

/// Levenshtein distance; keys are short, so the quadratic table is trivial.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if ca == *cb {
                diagonal
            } else {
                1 + diagonal.min(above).min(row[j])
            };
            diagonal = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
#[path = "doc_tests.rs"]
mod doc_tests;

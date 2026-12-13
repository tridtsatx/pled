//! Reading `.ftl` text: the embedded sources, the variables a message uses, and the raw
//! entry layout (for `export` and `check`).

use std::collections::{BTreeMap, BTreeSet};

use fluent_bundle::FluentResource;
use fluent_syntax::ast::{
    CallArguments, Entry, Expression, InlineExpression, Pattern, PatternElement,
};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// `(area, source)` pairs of one embedded language, in file-name order; empty when the
/// language is not embedded.
pub fn embedded_sources(code: &str) -> &'static [(&'static str, &'static str)] {
    embedded::LANGUAGES
        .iter()
        .find(|(lang, _)| lang.eq_ignore_ascii_case(code))
        .map_or(&[], |(_, files)| files)
}

/// The codes of the embedded languages.
pub fn embedded_codes() -> Vec<&'static str> {
    embedded::LANGUAGES.iter().map(|(code, _)| *code).collect()
}

/// Parses `source`, keeping whatever parsed when it has errors (the second value is the
/// error count) so one bad line costs one message, not the file.
pub fn parse(source: &str) -> (FluentResource, usize) {
    match FluentResource::try_new(source.to_owned()) {
        Ok(res) => (res, 0),
        Err((res, errors)) => (res, errors.len()),
    }
}

/// The text of the message `lang-name` in `source`, when it has one.
pub fn language_name(source: &str) -> Option<String> {
    let (res, _) = parse(source);
    let pattern = res.entries().find_map(|entry| match entry {
        Entry::Message(m) if m.id.name == "lang-name" => m.value.as_ref(),
        _ => None,
    })?;
    // `lang-name` is a plain text message: join its text elements.
    let text: String = pattern
        .elements
        .iter()
        .filter_map(|e| match e {
            PatternElement::TextElement { value } => Some(*value),
            PatternElement::Placeable { .. } => None,
        })
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Every message id of `source` with the variables its text refers to, `$count`, `$name`...
pub fn message_variables(source: &str) -> BTreeMap<String, BTreeSet<String>> {
    let (res, _) = parse(source);
    let mut out = BTreeMap::new();
    for entry in res.entries() {
        if let Entry::Message(m) = entry
            && let Some(pattern) = &m.value
        {
            let mut vars = BTreeSet::new();
            pattern_variables(pattern, &mut vars);
            out.insert(m.id.name.to_owned(), vars);
        }
    }
    out
}

fn pattern_variables(pattern: &Pattern<&str>, out: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let PatternElement::Placeable { expression } = element {
            expression_variables(expression, out);
        }
    }
}

fn expression_variables(expression: &Expression<&str>, out: &mut BTreeSet<String>) {
    match expression {
        Expression::Inline(inline) => inline_variables(inline, out),
        Expression::Select { selector, variants } => {
            inline_variables(selector, out);
            for variant in variants {
                pattern_variables(&variant.value, out);
            }
        }
    }
}

fn inline_variables(inline: &InlineExpression<&str>, out: &mut BTreeSet<String>) {
    match inline {
        InlineExpression::VariableReference { id } => {
            out.insert(id.name.to_owned());
        }
        InlineExpression::FunctionReference { arguments, .. } => call_variables(arguments, out),
        InlineExpression::TermReference { arguments, .. } => {
            if let Some(arguments) = arguments {
                call_variables(arguments, out);
            }
        }
        InlineExpression::Placeable { expression } => expression_variables(expression, out),
        InlineExpression::StringLiteral { .. }
        | InlineExpression::NumberLiteral { .. }
        | InlineExpression::MessageReference { .. } => {}
    }
}

fn call_variables(arguments: &CallArguments<&str>, out: &mut BTreeSet<String>) {
    for positional in &arguments.positional {
        inline_variables(positional, out);
    }
    for named in &arguments.named {
        inline_variables(&named.value, out);
    }
}

/// One entry of a `.ftl` file as written: its message id (or term id with the leading `-`)
/// and its lines with the comment lines directly above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEntry {
    pub id: String,
    pub text: String,
}

/// Splits `source` into entries by layout: an entry starts at a line that begins with an id
/// (or `-term`), runs through its indented continuation lines, and owns the `#` comment
/// lines right above it. Blank lines, `##` and `###` comments separate entries and are not
/// returned. Layout-based on purpose: `export` must reproduce the file's own text.
pub fn raw_entries(source: &str) -> Vec<RawEntry> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut notes: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() || line.starts_with("##") {
            notes.clear();
            i += 1;
        } else if line.starts_with('#') {
            notes.push(line);
            i += 1;
        } else if line.starts_with(char::is_whitespace) {
            // A stray continuation with no entry above it.
            i += 1;
        } else {
            let id = line.split('=').next().unwrap_or("").trim().to_owned();
            let mut text: Vec<&str> = std::mem::take(&mut notes);
            text.push(line);
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                let indented = next.starts_with(char::is_whitespace) && !next.trim().is_empty();
                // The `}` closing a select expression sits at column 0; a blank line belongs to
                // the entry when an indented line follows it.
                let blank_inside = next.trim().is_empty()
                    && lines.get(i + 1).is_some_and(|l| {
                        l.starts_with(char::is_whitespace) && !l.trim().is_empty()
                    });
                if indented || next.starts_with('}') || blank_inside {
                    text.push(next);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(RawEntry {
                id,
                text: text.join("\n"),
            });
        }
    }
    out
}

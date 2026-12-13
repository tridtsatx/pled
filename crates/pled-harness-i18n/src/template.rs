//! `pled i18n export` and `pled i18n check`: the English template and its comparison
//! with a translation file.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::catalog::{self, RawEntry};
use crate::locale::FALLBACK;

/// English message ids with the variables each uses, from the embedded files.
pub fn english_variables() -> BTreeMap<String, std::collections::BTreeSet<String>> {
    let mut all = BTreeMap::new();
    for (_, source) in catalog::embedded_sources(FALLBACK) {
        all.extend(catalog::message_variables(source));
    }
    all
}

/// The template for translating into `lang`: the English file text, area by area. Messages
/// `existing` (a translation's own text) already has come out as they are; the rest come
/// out as English text commented out (`# id = ...`), so a translator uncomments and
/// translates. `existing` is `None` for the plain English template.
pub fn export(lang: &str, existing: Option<&str>) -> String {
    let have: BTreeMap<String, RawEntry> = existing
        .map(|source| {
            catalog::raw_entries(source)
                .into_iter()
                .map(|e| (e.id.clone(), e))
                .collect()
        })
        .unwrap_or_default();
    let mut out = String::new();
    let _ = writeln!(out, "# Pled Harness messages for \"{lang}\".");
    let _ = writeln!(
        out,
        "# Save as <config dir>/locales/{lang}.ftl. A message left out falls back to English."
    );
    let _ = writeln!(
        out,
        "# Keep the {{ $placeables }} of each message; plural forms use select expressions."
    );
    for (area, source) in catalog::embedded_sources(FALLBACK) {
        let _ = write!(out, "\n## {area}\n");
        for entry in catalog::raw_entries(source) {
            out.push('\n');
            match (existing.is_some(), have.get(&entry.id)) {
                (true, Some(mine)) => out.push_str(&mine.text),
                (true, None) => out.push_str(&comment_out(&entry.text)),
                (false, _) => out.push_str(&entry.text),
            }
            out.push('\n');
        }
    }
    out
}

/// The text of language `code` as it is today: its embedded files, then the user's file over
/// them; `None` when neither exists.
pub fn translation_text(code: &str, user_dir: Option<&std::path::Path>) -> Option<String> {
    let mut parts: Vec<String> = catalog::embedded_sources(code)
        .iter()
        .map(|(_, s)| (*s).to_owned())
        .collect();
    if let Some(dir) = user_dir
        && let Ok(text) = std::fs::read_to_string(dir.join(format!("{code}.ftl")))
    {
        parts.push(text);
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// English entry text with its message lines commented; its `#` note lines stay notes.
fn comment_out(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.starts_with('#') {
                line.to_owned()
            } else {
                format!("# {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A translation file compared with English.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// English messages in all.
    pub total: usize,
    /// Lines the parser could not read.
    pub syntax_errors: usize,
    /// English ids the file lacks (shown in English, not an error).
    pub missing: Vec<String>,
    /// File ids English does not have (typos, or messages that were removed).
    pub unused: Vec<String>,
    /// Ids whose placeables differ from English: `(id, english, file)`.
    pub mismatched: Vec<(String, Vec<String>, Vec<String>)>,
}

impl CheckReport {
    /// Nothing that makes the file wrong; missing messages are allowed.
    pub fn is_clean(&self) -> bool {
        self.syntax_errors == 0 && self.unused.is_empty() && self.mismatched.is_empty()
    }
}

/// Compares `source` (a translation file) with the embedded English.
pub fn check(source: &str) -> CheckReport {
    let english = english_variables();
    let (_, syntax_errors) = catalog::parse(source);
    let mine = catalog::message_variables(source);
    let mut report = CheckReport {
        total: english.len(),
        syntax_errors,
        ..CheckReport::default()
    };
    for (id, vars) in &english {
        match mine.get(id) {
            None => report.missing.push(id.clone()),
            Some(found) if found != vars => report.mismatched.push((
                id.clone(),
                vars.iter().cloned().collect(),
                found.iter().cloned().collect(),
            )),
            Some(_) => {}
        }
    }
    report.unused = mine
        .keys()
        .filter(|id| !english.contains_key(*id))
        .cloned()
        .collect();
    report
}

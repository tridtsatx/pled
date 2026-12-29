//! `pled i18n [list | export [LANG] [-o FILE] | check FILE]`: the interface languages.
//!
//! `export` writes the template to translate (English, or a language's own text with what it
//! lacks left as commented English), `check` compares a translation file with English.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Subcommand, ValueHint};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_i18n::template::{self, CheckReport};

#[cfg(test)]
#[path = "i18n_cmd_tests.rs"]
mod i18n_cmd_tests;

#[derive(Subcommand, Debug, PartialEq)]
pub enum I18nAction {
    /// List the languages and show the one in use (the default).
    List,

    /// Write the message template for a language: English, or the language's own text with
    /// what it lacks left as commented English to translate.
    Export {
        /// Language code (en, ru, or the one you are adding); English when omitted.
        lang: Option<String>,

        /// Write to this file instead of stdout.
        #[arg(short, long, value_name = "FILE", value_hint = ValueHint::FilePath)]
        output: Option<PathBuf>,

        /// Overwrite the output file if it exists.
        #[arg(long)]
        force: bool,
    },

    /// List the messages a translation file lacks, has extra, or gives other placeables.
    Check {
        /// The `.ftl` file to check.
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
    },
}

pub fn run(action: Option<I18nAction>, language: &str, paths: &Paths) -> anyhow::Result<()> {
    let out = &mut std::io::stdout();
    match action.unwrap_or(I18nAction::List) {
        I18nAction::List => Ok(list(out, language, &paths.locales_dir())?),
        I18nAction::Export {
            lang,
            output,
            force,
        } => export(lang.as_deref(), output.as_deref(), force, paths),
        I18nAction::Check { file } => check(&file, out),
    }
}

fn list(out: &mut impl Write, language: &str, locales_dir: &Path) -> std::io::Result<()> {
    let current = pled_harness_i18n::current_language();
    let name = pled_harness_i18n::available_languages()
        .into_iter()
        .find(|l| l.code == current)
        .map_or_else(|| current.clone(), |l| l.name);
    writeln!(
        out,
        "{}",
        t!("cli-i18n-current", code = &current, name = name)
    )?;
    writeln!(out, "{}", t!("cli-i18n-setting", value = language))?;
    writeln!(
        out,
        "{}",
        t!("cli-i18n-dir", dir = locales_dir.display().to_string())
    )?;
    writeln!(out, "\n{}", t!("cli-i18n-list-header"))?;
    for lang in pled_harness_i18n::available_languages() {
        let source = match (lang.embedded, lang.user_file) {
            (true, false) => t!("cli-i18n-source-builtin"),
            (true, true) => t!("cli-i18n-source-builtin-user"),
            (false, _) => t!("cli-i18n-source-user"),
        };
        writeln!(
            out,
            "  {}",
            t!(
                "cli-i18n-list-row",
                code = &lang.code,
                name = &lang.name,
                source = source
            )
        )?;
    }
    Ok(())
}

fn export(
    lang: Option<&str>,
    output: Option<&Path>,
    force: bool,
    paths: &Paths,
) -> anyhow::Result<()> {
    let lang = lang.unwrap_or(pled_harness_i18n::FALLBACK);
    let existing = (lang != pled_harness_i18n::FALLBACK)
        .then(|| template::translation_text(lang, Some(&paths.locales_dir())))
        .flatten();
    let text = if lang == pled_harness_i18n::FALLBACK {
        template::export(lang, None)
    } else {
        // A language with no text yet still gets a template: all of English, commented out.
        template::export(lang, Some(existing.as_deref().unwrap_or("")))
    };
    let Some(path) = output else {
        std::io::stdout().write_all(text.as_bytes())?;
        return Ok(());
    };
    if path.exists() && !force {
        anyhow::bail!(
            "{}",
            t!("cli-i18n-export-exists", file = path.display().to_string())
        );
    }
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?;
    println!(
        "{}",
        t!("cli-i18n-export-wrote", file = path.display().to_string())
    );
    Ok(())
}

fn check(file: &Path, out: &mut impl Write) -> anyhow::Result<()> {
    let source = std::fs::read_to_string(file).map_err(|e| {
        anyhow::anyhow!(
            "{}",
            t!(
                "cli-i18n-check-read-failed",
                file = file.display().to_string(),
                reason = e.to_string()
            )
        )
    })?;
    let report = template::check(&source);
    write_report(out, &file.display().to_string(), &report)?;
    anyhow::ensure!(report.is_clean(), "{}", t!("cli-i18n-check-bad"));
    Ok(())
}

/// The check report as text: a heading per kind of finding with its ids below, then a verdict.
fn write_report(out: &mut impl Write, file: &str, report: &CheckReport) -> std::io::Result<()> {
    writeln!(
        out,
        "{}",
        t!("cli-i18n-check-intro", file = file, total = report.total)
    )?;
    if report.syntax_errors > 0 {
        writeln!(
            out,
            "\n{}",
            t!("cli-i18n-check-syntax", count = report.syntax_errors)
        )?;
    }
    if !report.missing.is_empty() {
        writeln!(
            out,
            "\n{}",
            t!("cli-i18n-check-missing", count = report.missing.len())
        )?;
        for id in &report.missing {
            writeln!(out, "  {id}")?;
        }
    }
    if !report.unused.is_empty() {
        writeln!(
            out,
            "\n{}",
            t!("cli-i18n-check-unused", count = report.unused.len())
        )?;
        for id in &report.unused {
            writeln!(out, "  {id}")?;
        }
    }
    if !report.mismatched.is_empty() {
        writeln!(
            out,
            "\n{}",
            t!("cli-i18n-check-mismatch", count = report.mismatched.len())
        )?;
        for (id, english, found) in &report.mismatched {
            let join = |names: &[String]| {
                if names.is_empty() {
                    t!("cli-i18n-check-none")
                } else {
                    names
                        .iter()
                        .map(|n| format!("${n}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            };
            writeln!(
                out,
                "  {}",
                t!(
                    "cli-i18n-check-mismatch-row",
                    id = id,
                    english = join(english),
                    found = join(found)
                )
            )?;
        }
    }
    if report.is_clean() {
        writeln!(out, "\n{}", t!("cli-i18n-check-ok"))?;
    }
    Ok(())
}

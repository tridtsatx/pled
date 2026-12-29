//! `pled doc build <in.xml> -o <out.docx|out.pptx|out.xlsx|out.pdf>`, `pled doc check <in.xml>`, and
//! `pled doc read <path> [--pages <range>] [--sheet <name>] [--max-chars <n>]`.
//!
//! Runs standalone in its own process (no daemon connection, no config load).

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Subcommand, ValueHint};
use pled_harness_doc_types::office::{
    MAX_FILE_BYTES, OfficeBuildRequest, OfficeCheckRequest, OutputFormat, ParseDiagnostic,
};
use pled_harness_docworker::{WorkerLimits, run_office_build, run_office_check};

#[path = "doc_cmd/read.rs"]
mod read;

#[cfg(test)]
#[path = "doc_cmd_tests.rs"]
mod doc_cmd_tests;

#[derive(Subcommand, Debug, PartialEq)]
pub enum DocAction {
    /// Build a `.docx`, `.pptx`, `.xlsx`, or `.pdf` file from an XML DSL source file.
    Build {
        /// Input XML DSL file (`<document>`, `<presentation>`, or `<workbook>`).
        #[arg(value_hint = ValueHint::FilePath)]
        input: PathBuf,

        /// Output file path (`.docx`, `.pptx`, `.xlsx`, or `.pdf`; format chosen by extension).
        #[arg(short = 'o', long = "output", value_name = "FILE", value_hint = ValueHint::FilePath)]
        output: PathBuf,
    },

    /// Parse and validate an XML DSL file, printing warnings and errors.
    Check {
        /// Input XML DSL file to validate.
        #[arg(value_hint = ValueHint::FilePath)]
        input: PathBuf,
    },

    /// Read a PDF or Office document through the sandboxed `doc-worker` and print Markdown to stdout.
    Read {
        /// Document file path (`.pdf`, `.docx`, `.pptx`, `.xlsx`, `.xlsm`, `.xls`, `.ods`, or `.csv`).
        #[arg(value_hint = ValueHint::FilePath)]
        input: PathBuf,

        /// 1-based page range for PDFs (e.g. `1-5,8,10-`).
        #[arg(long, value_name = "RANGE")]
        pages: Option<String>,

        /// Worksheet name to extract from spreadsheets (`.xlsx`, `.xlsm`, `.xls`, `.ods`, `.csv`).
        #[arg(long, value_name = "NAME")]
        sheet: Option<String>,

        /// Maximum number of characters to emit to stdout before appending a truncation notice.
        #[arg(long = "max-chars", value_name = "N")]
        max_chars: Option<usize>,
    },
}

pub fn run(action: DocAction) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr().lock();
    run_with_io(action, &mut stdout, &mut stderr)
}

pub(crate) fn run_with_io(
    action: DocAction,
    out: &mut impl Write,
    err: &mut impl Write,
) -> anyhow::Result<()> {
    match action {
        DocAction::Build { input, output } => build(&input, &output, out, err),
        DocAction::Check { input } => check(&input, out, err),
        DocAction::Read {
            input,
            pages,
            sheet,
            max_chars,
        } => read::run(&input, pages.as_deref(), sheet.as_deref(), max_chars, out),
    }
}

fn check_xml_source(path: &Path) -> anyhow::Result<()> {
    let file =
        std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let cap = MAX_FILE_BYTES as u64;
    let meta = file
        .metadata()
        .with_context(|| format!("cannot stat {}", path.display()))?;
    anyhow::ensure!(
        meta.is_file(),
        "cannot read {}: not a regular file",
        path.display()
    );
    anyhow::ensure!(
        meta.len() <= cap,
        "cannot read {}: file exceeds the {cap} byte limit",
        path.display()
    );
    Ok(())
}

fn write_diagnostics(err: &mut impl Write, diagnostics: &[ParseDiagnostic]) -> std::io::Result<()> {
    for d in diagnostics {
        writeln!(err, "warning [{}]: {}", d.code, d.message)?;
    }
    Ok(())
}

fn build(
    input: &Path,
    output: &Path,
    out: &mut impl Write,
    err: &mut impl Write,
) -> anyhow::Result<()> {
    let ext = output.extension().and_then(|e| e.to_str()).ok_or_else(|| {
        anyhow::anyhow!(
            "output path '{}' must have a .docx, .pptx, .xlsx, or .pdf extension",
            output.display()
        )
    })?;
    let format = OutputFormat::from_extension(ext)?;
    check_xml_source(input)?;
    let (bytes, diagnostics) = run_office_build(
        OfficeBuildRequest::new(input.to_path_buf(), format),
        WorkerLimits::default(),
    )?;
    write_diagnostics(err, &diagnostics)?;
    std::fs::write(output, &bytes).with_context(|| format!("cannot write {}", output.display()))?;
    writeln!(out, "built {} ({} bytes)", output.display(), bytes.len())?;
    Ok(())
}

fn check(input: &Path, out: &mut impl Write, err: &mut impl Write) -> anyhow::Result<()> {
    check_xml_source(input)?;
    let checked = run_office_check(
        OfficeCheckRequest::new(input.to_path_buf()),
        WorkerLimits::default(),
    )?;
    write_diagnostics(err, &checked.diagnostics)?;
    let warnings = checked.diagnostics.len();
    let noun = if warnings == 1 { "warning" } else { "warnings" };
    writeln!(out, "ok: <{}> ({warnings} {noun})", checked.root_name)?;
    Ok(())
}

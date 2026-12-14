//! Office documents through the worker process.

use std::path::{Path, PathBuf};

use pled_harness_office::{OutputFormat, build_dsl};

use crate::error::DocError;
use crate::limits::WorkerLimits;
use crate::office_job::clip;
use crate::protocol::OfficeRequest;
use crate::run_office;
use crate::test_fixtures::{ods_repeat_bomb, xlsx_with_unique_count};

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write fixture");
    path
}

fn read(path: PathBuf, ext: &str) -> Result<String, DocError> {
    run_office(OfficeRequest::new(path, ext), WorkerLimits::default()).map(|res| res.markdown)
}

/// Whatever the parser did with a hostile file, it did it in the worker: the answer is a
/// result or a contained failure, and this process is still here to look at it.
fn contained(result: &Result<String, DocError>) -> bool {
    matches!(
        result,
        Ok(_)
            | Err(DocError::Office(_)
                | DocError::WorkerCrashed(_)
                | DocError::Timeout { .. }
                | DocError::MemoryExceeded { .. })
    )
}

#[test]
fn office_documents_convert_through_the_worker() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (docx, _) = build_dsl(
        "<document><heading level=\"1\">Spec</heading><paragraph>Alpha <b>Beta</b></paragraph></document>",
        OutputFormat::Docx,
    )
    .expect("docx");
    let (xlsx, _) = build_dsl(
        "<workbook><worksheet name=\"Data\"><row><cell>K</cell><cell>V</cell></row></worksheet></workbook>",
        OutputFormat::Xlsx,
    )
    .expect("xlsx");

    let markdown = read(write(dir.path(), "a.docx", &docx), "docx").expect("docx");
    assert!(
        markdown.contains("# Spec") && markdown.contains("Alpha **Beta**"),
        "{markdown}"
    );
    let markdown = read(write(dir.path(), "a.xlsx", &xlsx), "xlsx").expect("xlsx");
    assert!(markdown.contains("## Data"), "{markdown}");
}

#[test]
fn a_corrupt_office_file_is_a_clean_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = read(write(dir.path(), "bad.docx", b"not a zip"), "docx").expect_err("corrupt");
    assert!(matches!(err, DocError::Office(_)), "{err:?}");
}

#[test]
fn a_shared_string_count_far_beyond_the_file_does_not_take_the_process_down() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(
        dir.path(),
        "sst.xlsx",
        &xlsx_with_unique_count("100000000000"),
    );
    let result = read(path.clone(), "xlsx");
    assert!(contained(&result), "{result:?}");
    // The worker pool is intact: an ordinary file right after reads fine.
    let (docx, _) = build_dsl(
        "<document><paragraph>after</paragraph></document>",
        OutputFormat::Docx,
    )
    .expect("docx");
    let after = read(write(dir.path(), "after.docx", &docx), "docx").expect("after");
    assert!(after.contains("after"), "{after}");
}

#[test]
fn an_ods_repeat_bomb_does_not_take_the_process_down() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(dir.path(), "bomb.ods", &ods_repeat_bomb());
    let result = read(path, "ods");
    assert!(contained(&result), "{result:?}");
}

#[test]
fn a_file_over_the_input_cap_is_refused_before_a_worker_starts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(dir.path(), "big.docx", &[0u8; 64]);
    let mut req = OfficeRequest::new(path, "docx");
    req.max_input_bytes = 10;
    let err = run_office(req, WorkerLimits::default()).expect_err("too large");
    assert!(
        matches!(err, DocError::InputTooLarge { limit: 10, .. }),
        "{err:?}"
    );
}

#[test]
fn a_hostile_extension_is_refused_before_a_worker_starts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(dir.path(), "a.docx", b"x");
    let err = read(path, "../../etc/passwd").expect_err("bad ext");
    assert!(matches!(err, DocError::Office(_)), "{err:?}");
}

#[test]
fn markdown_is_cut_at_the_char_cap_on_a_line_break() {
    let text = "alpha\nbeta\ngamma\n".to_string();
    let cut = clip(text.clone(), 9);
    assert!(cut.truncated);
    assert_eq!(cut.markdown, "alpha");
    let whole = clip(text.clone(), 100);
    assert!(!whole.truncated);
    assert_eq!(whole.markdown, text);
    // One enormous line has no break to fall back to: it is cut mid-line, never dropped.
    let line = clip("я".repeat(50), 10);
    assert!(line.truncated);
    assert_eq!(line.markdown.chars().count(), 10);
}

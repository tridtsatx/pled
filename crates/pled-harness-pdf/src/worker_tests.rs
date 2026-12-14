use std::path::PathBuf;

use crate::PdfError;
use crate::limits::WorkerLimits;
use crate::protocol::{TestFault, WorkerMode, WorkerRequest, WorkerResponse};
use crate::test_fixtures::text_with_headings_pdf;

use super::{run_worker, run_worker_with_exe};

#[test]
fn real_worker_subprocess_extracts_markdown() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("doc.pdf");
    std::fs::write(&path, text_with_headings_pdf()).expect("write");

    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: Some("1".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = run_worker(&req).expect("worker ok") else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![1]);
    assert!(res.markdown.contains("Architecture Overview"));
}

#[test]
fn hanging_worker_times_out_and_parent_survives() {
    let exe = crate::pdf_worker_exe().expect("exe");
    let req = WorkerRequest {
        path: PathBuf::from("unused.pdf"),
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            timeout_secs: 1,
            ..WorkerLimits::default()
        },
        fault: Some(TestFault::Hang),
    };
    let err = run_worker_with_exe(&exe, &req, true).expect_err("should time out");
    assert!(matches!(err, PdfError::Timeout { seconds: 1 }), "{err:?}");
}

#[test]
fn panicking_worker_returns_clean_error_and_parent_survives() {
    let exe = crate::pdf_worker_exe().expect("exe");
    let req = WorkerRequest {
        path: PathBuf::from("unused.pdf"),
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: Some(TestFault::Panic),
    };
    let err = run_worker_with_exe(&exe, &req, true).expect_err("should fail cleanly");
    assert!(
        matches!(err, PdfError::WorkerCrashed(_)),
        "expected WorkerCrashed, got {err:?}"
    );
    assert!(err.to_string().contains("injected test panic"), "{err}");
}

#[test]
fn flooding_worker_hits_output_cap_and_is_killed() {
    let exe = crate::pdf_worker_exe().expect("exe");
    let req = WorkerRequest {
        path: PathBuf::from("unused.pdf"),
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            max_output_bytes: 32 * 1024,
            ..WorkerLimits::default()
        },
        fault: Some(TestFault::FloodOutput { bytes: 256 * 1024 }),
    };
    let err = run_worker_with_exe(&exe, &req, true).expect_err("should hit output cap");
    assert!(
        matches!(err, PdfError::OutputTooLarge { limit: 32768 }),
        "{err:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn oom_worker_hits_rlimit_as_and_parent_survives() {
    let exe = crate::pdf_worker_exe().expect("exe");
    let req = WorkerRequest {
        path: PathBuf::from("unused.pdf"),
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            // 512 MiB virtual cap; worker attempts to allocate 768 MiB.
            memory_bytes: 512 * 1024 * 1024,
            timeout_secs: 10,
            ..WorkerLimits::default()
        },
        fault: Some(TestFault::Oom { mib: 768 }),
    };
    let err = run_worker_with_exe(&exe, &req, true).expect_err("should fail under RLIMIT_AS");
    assert!(
        matches!(err, PdfError::WorkerCrashed(_)),
        "expected WorkerCrashed under RLIMIT_AS, got {err:?}"
    );
}

#[test]
fn oversized_input_file_rejected_before_spawning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("huge.pdf");
    std::fs::write(&path, b"%PDF-1.7\n0123456789abcdef").expect("write");
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            max_input_bytes: 10,
            ..WorkerLimits::default()
        },
        fault: None,
    };
    let err = run_worker(&req).expect_err("too large");
    assert!(
        matches!(err, PdfError::InputTooLarge { limit: 10, .. }),
        "{err:?}"
    );
}

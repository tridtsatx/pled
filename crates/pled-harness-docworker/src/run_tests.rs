//! Isolation tests: the test binary is its own worker (`test_worker.rs`), so every case runs
//! against a real child process.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pled_harness_doc_types::pdf::{PdfRequest, PdfResponse, WorkerMode};

use super::{run_gated, run_pdf, run_worker_with_exe};
use crate::error::DocError;
use crate::gate::Gate;
use crate::limits::{MAX_REQUEST_BYTES, WorkerLimits};
use crate::protocol::{DocRequest, TestFault};
use crate::test_fixtures::text_pdf;
use crate::worker_exe;

fn pdf_request(path: PathBuf) -> PdfRequest {
    PdfRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: Default::default(),
    }
}

/// A request for the fault hooks; its path is never opened.
fn fault_request(fault: TestFault, limits: WorkerLimits) -> DocRequest {
    let mut req = DocRequest::pdf(pdf_request(PathBuf::from("unused.pdf")));
    req.limits = limits;
    req.fault = Some(fault);
    req
}

fn run_fault(fault: TestFault, limits: WorkerLimits) -> Result<crate::DocResponse, DocError> {
    let exe = worker_exe().expect("exe");
    run_worker_with_exe(&exe, &fault_request(fault, limits), true)
}

#[test]
fn real_worker_subprocess_extracts_markdown() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("doc.pdf");
    std::fs::write(&path, text_pdf("Architecture Overview")).expect("write");

    let mut req = pdf_request(path);
    req.pages = Some("1".to_string());
    let PdfResponse::Markdown(res) = run_pdf(req, WorkerLimits::default()).expect("worker ok")
    else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![1]);
    assert!(res.markdown.contains("Architecture Overview"));
}

#[test]
fn hanging_worker_times_out_and_parent_survives() {
    let limits = WorkerLimits {
        timeout_secs: 1,
        ..WorkerLimits::default()
    };
    let err = run_fault(TestFault::Hang, limits).expect_err("should time out");
    assert!(matches!(err, DocError::Timeout { seconds: 1 }), "{err:?}");
}

#[test]
fn panicking_worker_returns_clean_error_and_parent_survives() {
    let err = run_fault(TestFault::Panic, WorkerLimits::default()).expect_err("fails cleanly");
    assert!(matches!(err, DocError::WorkerCrashed(_)), "{err:?}");
    assert!(err.to_string().contains("injected test panic"), "{err}");
}

#[test]
fn flooding_worker_hits_output_cap_and_is_killed() {
    let limits = WorkerLimits {
        max_output_bytes: 32 * 1024,
        ..WorkerLimits::default()
    };
    let err = run_fault(TestFault::FloodOutput { bytes: 256 * 1024 }, limits)
        .expect_err("should hit output cap");
    assert!(
        matches!(err, DocError::OutputTooLarge { limit: 32768 }),
        "{err:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn oom_worker_hits_rlimit_as_and_parent_survives() {
    let limits = WorkerLimits {
        // 512 MiB virtual cap; worker attempts to allocate 768 MiB.
        memory_bytes: 512 * 1024 * 1024,
        timeout_secs: 10,
        ..WorkerLimits::default()
    };
    let err = run_fault(TestFault::Oom { mib: 768 }, limits).expect_err("RLIMIT_AS must trip");
    assert!(matches!(err, DocError::WorkerCrashed(_)), "{err:?}");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn parent_kills_a_worker_whose_resident_memory_passes_the_cap() {
    let limits = WorkerLimits {
        // The address-space cap is out of the way: only the parent's poll can stop this.
        rss_bytes: 128 * 1024 * 1024,
        timeout_secs: 20,
        ..WorkerLimits::default()
    };
    let started = Instant::now();
    let err = run_fault(TestFault::HoldMemory { mib: 300 }, limits).expect_err("rss cap");
    assert!(
        matches!(err, DocError::MemoryExceeded { limit } if limit == 128 * 1024 * 1024),
        "{err:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "killed, not timed out"
    );
}

#[test]
fn worker_runs_with_an_empty_environment_plus_the_allowlist() {
    // Cargo sets this for the test process; it is not on the allowlist.
    assert!(
        std::env::var_os("CARGO_MANIFEST_DIR").is_some(),
        "cargo exports CARGO_MANIFEST_DIR to tests"
    );
    let err = run_fault(
        TestFault::ProbeEnv {
            name: "CARGO_MANIFEST_DIR".to_string(),
        },
        WorkerLimits::default(),
    )
    .expect_err("the probe always fails with a report");
    assert!(
        err.to_string().contains("env CARGO_MANIFEST_DIR=<unset>"),
        "{err}"
    );

    if std::env::var_os("PATH").is_some() {
        let err = run_fault(
            TestFault::ProbeEnv {
                name: "PATH".to_string(),
            },
            WorkerLimits::default(),
        )
        .expect_err("the probe always fails with a report");
        assert!(!err.to_string().contains("env PATH=<unset>"), "{err}");
    }
}

#[test]
fn oversized_input_file_rejected_before_spawning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("huge.pdf");
    std::fs::write(&path, b"%PDF-1.7\n0123456789abcdef").expect("write");
    let mut req = pdf_request(path);
    req.limits.max_input_bytes = 10;
    let err = run_pdf(req, WorkerLimits::default()).expect_err("too large");
    assert!(
        matches!(err, DocError::InputTooLarge { limit: 10, .. }),
        "{err:?}"
    );
}

#[test]
fn a_directory_is_refused_before_spawning() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = run_pdf(
        pdf_request(dir.path().to_path_buf()),
        WorkerLimits::default(),
    )
    .expect_err("not a file");
    assert!(matches!(err, DocError::NotRegularFile(_)), "{err:?}");
}

/// A request that must never reach `spawn`: the executable does not exist, so a spawn
/// attempt would surface as an io error instead of the expected rejection.
fn rejected_before_spawn(req: &DocRequest) -> DocError {
    let gone = PathBuf::from("/nonexistent/pled-doc-worker");
    run_worker_with_exe(&gone, req, true).expect_err("rejected without a worker")
}

#[test]
fn oversized_request_payload_is_rejected_before_spawning() {
    let huge = PathBuf::from("x".repeat(MAX_REQUEST_BYTES + 1));
    let mut req = DocRequest::pdf(pdf_request(huge));
    req.fault = Some(TestFault::Panic);
    let err = rejected_before_spawn(&req);
    assert!(matches!(err, DocError::RequestTooLarge { .. }), "{err:?}");
}

#[test]
fn hostile_selectors_are_rejected_before_spawning() {
    let mut long_pages = pdf_request(PathBuf::from("a.pdf"));
    long_pages.pages = Some("1,".repeat(5000));
    let err = rejected_before_spawn(&DocRequest::pdf(long_pages));
    assert!(err.is_invalid_input(), "{err:?}");

    let mut many_ids = pdf_request(PathBuf::from("a.pdf"));
    many_ids.mode = WorkerMode::Images;
    many_ids.images = vec!["p1#1".to_string(); 5000];
    let err = rejected_before_spawn(&DocRequest::pdf(many_ids));
    assert!(err.is_invalid_input(), "{err:?}");
}

/// The worker exits without reading its stdin while the request is bigger than the pipe
/// buffer: the parent's write fails with EPIPE. With SIGPIPE at its default action (as
/// `main` sets it for most subcommands) an unguarded write would kill this very process.
#[cfg(unix)]
#[test]
fn a_worker_that_exits_before_reading_stdin_is_an_error_not_sigpipe() {
    let Some(exe) = ["/usr/bin/true", "/bin/true"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
    else {
        return;
    };
    let mut req = DocRequest::pdf(pdf_request(PathBuf::from("x".repeat(400 * 1024))));
    req.fault = Some(TestFault::Panic);

    // SAFETY: setting a signal disposition; restored below. Nothing else in this binary
    // writes to a broken pipe while the test runs.
    let previous = unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let result = run_worker_with_exe(&exe, &req, true);
    // SAFETY: restores the disposition saved above.
    unsafe { libc::signal(libc::SIGPIPE, previous) };

    let err = result.expect_err("an empty answer is a protocol error");
    assert!(matches!(err, DocError::Protocol(_)), "{err:?}");
}

#[cfg(unix)]
#[test]
fn dropping_the_worker_kills_and_reaps_the_child() {
    use crate::worker_proc::WorkerProc;

    let child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .expect("spawn sleep");
    let pid = child.id() as libc::pid_t;
    let worker = WorkerProc::adopt(child);
    drop(worker);
    // SAFETY: signal 0 only probes for the process.
    let alive = unsafe { libc::kill(pid, 0) } == 0;
    assert!(!alive, "the child must be gone after the guard drops");
}

#[test]
fn a_full_gate_answers_busy_after_the_wait() {
    let gate = Gate::new(1);
    let _held = gate.acquire(Duration::from_secs(1)).expect("slot");
    let limits = WorkerLimits {
        timeout_secs: 1,
        ..WorkerLimits::default()
    };
    let req = fault_request(TestFault::Panic, limits);
    let exe = worker_exe().expect("exe");
    let started = Instant::now();
    let err = run_gated(&exe, &req, true, &gate).expect_err("busy");
    assert!(matches!(err, DocError::Busy), "{err:?}");
    assert!(started.elapsed() >= Duration::from_millis(900));
}

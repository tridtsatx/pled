//! The parent side: run one document job in an isolated child process.
//!
//! The parent spawns `<pled-exe> doc-worker`, writes one JSON [`DocRequest`] to its stdin
//! and reads one JSON [`DocResponse`] from its stdout, under strict caps:
//! - request size, selector shapes, input file size and kind checked before spawning;
//! - a process-wide gate so only [`MAX_CONCURRENT_WORKERS`] workers run at once;
//! - an empty environment plus a short allowlist, so API keys never reach the worker;
//! - OS limits (see `sandbox_unix` / `sandbox_windows`) and a worker that dies with its
//!   parent or when the call returns;
//! - one wall-clock deadline covering the stdin write, the run and the exit, a resident
//!   memory poll, and the stdout cap enforced while streaming;
//! - the response re-validated against the request's limits before anything uses it.

use std::ffi::OsString;
use std::io::{Read, Write as _};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use pled_harness_doc_types::pdf::{PdfError, PdfRequest, PdfResponse};

use crate::error::DocError;
use crate::gate::Gate;
use crate::limits::{
    MAX_CONCURRENT_WORKERS, MAX_REQUEST_BYTES, MAX_WORKER_STDERR_BYTES, WorkerLimits,
};
use crate::protocol::{
    DocRequest, DocResponse, OfficeBuildRequest, OfficeBuildResult, OfficeCheckRequest,
    OfficeCheckResult, OfficeRequest, OfficeResult,
};
use crate::worker_proc::WorkerProc;
use crate::{TEST_HOOK_ENV, memwatch, validate, worker_exe};

#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;

/// How often the parent looks at the clock and the worker's memory while it waits.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Grace period for the worker process to exit after closing stdout.
const POST_EOF_EXIT_GRACE: Duration = Duration::from_millis(500);
/// Variables the worker inherits; everything else (API keys, tokens) is dropped.
const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "SystemRoot",
    "windir",
];

static GATE: Gate = Gate::new(MAX_CONCURRENT_WORKERS);

/// Read a PDF in an isolated child process.
pub fn run_pdf(req: PdfRequest, limits: WorkerLimits) -> Result<PdfResponse, DocError> {
    let mut doc = DocRequest::pdf(req);
    doc.limits = limits;
    match run_worker(&doc)? {
        DocResponse::Pdf(res) => Ok(res),
        other => Err(wrong_kind(&other)),
    }
}

/// Convert an Office document to markdown in an isolated child process.
pub fn run_office(req: OfficeRequest, limits: WorkerLimits) -> Result<OfficeResult, DocError> {
    let mut doc = DocRequest::office(req);
    doc.limits = limits;
    match run_worker(&doc)? {
        DocResponse::Office(res) => Ok(res),
        other => Err(wrong_kind(&other)),
    }
}

/// Build an Office or PDF document from an XML DSL file in an isolated child process.
pub fn run_office_build(
    req: OfficeBuildRequest,
    limits: WorkerLimits,
) -> Result<(Vec<u8>, Vec<pled_harness_doc_types::ParseDiagnostic>), DocError> {
    use base64::Engine as _;
    let mut doc = DocRequest::office_build(req);
    doc.limits = limits;
    let OfficeBuildResult {
        bytes_base64,
        diagnostics,
    } = match run_worker(&doc)? {
        DocResponse::OfficeBuild(res) => res,
        other => return Err(wrong_kind(&other)),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(bytes_base64)
        .map_err(|e| DocError::Protocol(format!("invalid base64 in office build response: {e}")))?;
    Ok((bytes, diagnostics))
}

/// Parse and validate an XML DSL file in an isolated child process.
pub fn run_office_check(
    req: OfficeCheckRequest,
    limits: WorkerLimits,
) -> Result<OfficeCheckResult, DocError> {
    let mut doc = DocRequest::office_check(req);
    doc.limits = limits;
    match run_worker(&doc)? {
        DocResponse::OfficeCheck(res) => Ok(res),
        other => Err(wrong_kind(&other)),
    }
}

fn wrong_kind(response: &DocResponse) -> DocError {
    // `validate::check` already refuses this; kept as an error rather than a panic.
    let kind = match response {
        DocResponse::Pdf(_) => "pdf",
        DocResponse::Office(_) => "office",
        DocResponse::OfficeBuild(_) => "office_build",
        DocResponse::OfficeCheck(_) => "office_check",
        DocResponse::PdfFailed(_) | DocResponse::OfficeFailed { .. } => "error",
    };
    DocError::Protocol(format!("unexpected {kind} response"))
}

/// Run a request in an isolated child process using the registered worker binary.
pub fn run_worker(req: &DocRequest) -> Result<DocResponse, DocError> {
    let exe = worker_exe()?;
    run_worker_with_exe(&exe, req, false)
}

/// Run a request in an isolated child process, explicitly selecting the worker executable
/// and whether [`crate::TestFault`] injection is enabled for tests.
pub fn run_worker_with_exe(
    exe: &Path,
    req: &DocRequest,
    allow_test_hook: bool,
) -> Result<DocResponse, DocError> {
    run_gated(exe, req, allow_test_hook, &GATE)
}

pub(crate) fn run_gated(
    exe: &Path,
    req: &DocRequest,
    allow_test_hook: bool,
    gate: &Gate,
) -> Result<DocResponse, DocError> {
    // Everything that needs no child comes first: a bad request never costs a process.
    req.validate()?;
    let payload = serde_json::to_vec(req)
        .map_err(|e| DocError::Protocol(format!("serialize worker request: {e}")))?;
    if payload.len() > MAX_REQUEST_BYTES {
        return Err(DocError::RequestTooLarge {
            size: payload.len(),
            limit: MAX_REQUEST_BYTES,
        });
    }
    let inject_fault = allow_test_hook && req.fault.is_some();
    if !inject_fault {
        check_input_file(req.job.path(), req.job.max_input_bytes())?;
    }

    let _permit = gate.acquire(req.limits.timeout()).ok_or(DocError::Busy)?;
    let response = supervise(exe, req, payload, inject_fault)?;
    validate::check(req, &response)?;
    match response {
        DocResponse::PdfFailed(wire) => Err(DocError::Pdf(PdfError::from_wire(wire))),
        DocResponse::OfficeFailed { message } => Err(DocError::Office(message)),
        ok @ (DocResponse::Pdf(_)
        | DocResponse::Office(_)
        | DocResponse::OfficeBuild(_)
        | DocResponse::OfficeCheck(_)) => Ok(ok),
    }
}

fn check_input_file(path: &Path, max_bytes: u64) -> Result<(), DocError> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(DocError::NotRegularFile(path.to_path_buf()));
    }
    if meta.len() > max_bytes {
        return Err(DocError::InputTooLarge {
            size: meta.len(),
            limit: max_bytes,
        });
    }
    Ok(())
}

fn worker_env() -> impl Iterator<Item = (OsString, OsString)> {
    ENV_ALLOWLIST
        .iter()
        .filter_map(|name| Some((OsString::from(name), std::env::var_os(name)?)))
}

/// Spawn the worker, feed it the request and wait for its response, all under one deadline.
/// Returning on any path (error, timeout, memory kill, panic) drops the [`WorkerProc`],
/// which kills and reaps a worker still running.
fn supervise(
    exe: &Path,
    req: &DocRequest,
    payload: Vec<u8>,
    inject_fault: bool,
) -> Result<DocResponse, DocError> {
    let mut cmd = Command::new(exe);
    cmd.env_clear()
        .envs(worker_env())
        .env("RAYON_NUM_THREADS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if inject_fault {
        cmd.env(TEST_HOOK_ENV, "1");
    }

    let mut worker = WorkerProc::spawn(&mut cmd, &req.limits)?;
    let deadline = Instant::now() + req.limits.timeout();

    let stdin = worker.child.stdin.take();
    let stdout = worker.child.stdout.take();
    let stderr = worker.child.stderr.take();
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err(DocError::Protocol("worker pipes unavailable".to_string()));
    };

    // The request goes out on its own thread: a worker that stalls or exits without reading
    // must not block the caller before the deadline applies. The thread ends when the pipe
    // does (the worker finished or was killed).
    let writer = thread::spawn(move || {
        #[cfg(unix)]
        crate::sandbox_unix::block_sigpipe_on_this_thread();
        // A failed write means the worker is gone; its exit status tells the story.
        let _ = stdin.write_all(&payload);
        let _ = stdin.flush();
    });

    let max_out = req.limits.max_output_bytes;
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let stdout_thread = thread::spawn(move || {
        let _ = stdout_tx.send(read_capped(stdout, max_out));
    });
    let stderr_thread = thread::spawn(move || read_stderr_snippet(stderr));

    let stdout_bytes = loop {
        match stdout_rx.recv_timeout(POLL_INTERVAL) {
            Ok(result) => break result?,
            Err(RecvTimeoutError::Timeout) => {
                if Instant::now() >= deadline {
                    return Err(DocError::Timeout {
                        seconds: req.limits.timeout_secs.max(1),
                    });
                }
                if memwatch::rss_bytes(worker.id()).is_some_and(|rss| rss > req.limits.rss_bytes) {
                    return Err(DocError::MemoryExceeded {
                        limit: req.limits.rss_bytes,
                    });
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(DocError::WorkerCrashed(
                    "worker stdout reader terminated unexpectedly".to_string(),
                ));
            }
        }
    };

    let exit_deadline = deadline.max(Instant::now() + POST_EOF_EXIT_GRACE);
    let status = wait_until(&mut worker, exit_deadline)?;
    let _ = writer.join();
    let _ = stdout_thread.join();
    let stderr_text = stderr_thread.join().unwrap_or_default();

    if !status.success() {
        return Err(DocError::WorkerCrashed(format_crash_message(
            status,
            &stderr_text,
        )));
    }

    serde_json::from_slice(&stdout_bytes).map_err(|e| {
        let snippet = stderr_text.trim();
        if snippet.is_empty() {
            DocError::Protocol(format!("invalid worker response JSON: {e}"))
        } else {
            DocError::Protocol(format!("invalid worker response JSON: {e} ({snippet})"))
        }
    })
}

fn wait_until(worker: &mut WorkerProc, deadline: Instant) -> Result<ExitStatus, DocError> {
    loop {
        if let Some(status) = worker.try_wait()? {
            return Ok(status);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(DocError::WorkerCrashed(
                "worker did not exit after closing stdout".to_string(),
            ));
        }
        thread::sleep(Duration::from_millis(5).min(deadline - now));
    }
}

fn read_capped(mut reader: impl Read, limit: usize) -> Result<Vec<u8>, DocError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        if out.len().saturating_add(n) > limit {
            return Err(DocError::OutputTooLarge { limit });
        }
        out.extend_from_slice(&buf[..n]);
    }
}

fn read_stderr_snippet(mut reader: impl Read) -> String {
    let mut out = Vec::new();
    let _ = reader
        .by_ref()
        .take(MAX_WORKER_STDERR_BYTES as u64)
        .read_to_end(&mut out);
    // Keep draining so a chatty worker never blocks on a full stderr pipe.
    let _ = std::io::copy(&mut reader, &mut std::io::sink());
    String::from_utf8_lossy(&out).trim().to_string()
}

fn format_crash_message(status: ExitStatus, stderr: &str) -> String {
    let detail = status_description(status);
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        detail
    } else {
        let preview: String = trimmed.chars().take(400).collect();
        format!("{detail}: {preview}")
    }
}

fn status_description(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            let reason = match sig {
                libc::SIGABRT => "aborted (panic or memory cap exceeded)",
                libc::SIGKILL => "killed (SIGKILL, possibly memory or CPU cap exceeded)",
                libc::SIGSEGV => "segmentation fault (SIGSEGV)",
                libc::SIGXCPU => "stopped at the CPU time cap (SIGXCPU)",
                _ => "terminated by signal",
            };
            return format!("worker {reason} (signal {sig})");
        }
    }
    match status.code() {
        Some(code) => format!("worker exited with status {code}"),
        None => "worker terminated abnormally".to_string(),
    }
}

//! Isolated PDF worker process runner and stdio child entrypoint.
//!
//! The parent spawns `<pled-exe> pdf-worker`, writes one JSON [`WorkerRequest`] to stdin,
//! and reads one JSON [`WorkerResponse`] from stdout under strict caps:
//! - input file size cap checked before spawning and again inside the worker;
//! - wall-clock timeout enforced in the parent (kills the worker on expiry);
//! - OS memory cap (`setrlimit(RLIMIT_AS)` on Unix; Job Object `JOB_OBJECT_LIMIT_JOB_MEMORY`
//!   on Windows; on other platforms timeout + output caps only);
//! - stdout output cap (`max_output_bytes`) enforced while streaming;
//! - stderr snippet cap (`MAX_WORKER_STDERR_BYTES`).

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::limits::MAX_WORKER_STDERR_BYTES;
use crate::protocol::{TestFault, WorkerRequest, WorkerResponse};
use crate::{PdfError, WORKER_SUBCOMMAND, pdf_worker_exe};

#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;

/// Maximum request JSON size accepted on worker stdin (1 MiB).
const MAX_REQUEST_BYTES: u64 = 1024 * 1024;
/// Grace period for the worker process to exit after closing stdout.
const POST_EOF_EXIT_GRACE: Duration = Duration::from_millis(500);
/// Environment variable gate required before [`TestFault`] is honored inside the worker.
const TEST_HOOK_ENV: &str = "PLED_PDF_TEST_HOOK";

/// Run a PDF request in an isolated child process using the registered worker binary.
pub fn run_worker(req: &WorkerRequest) -> Result<WorkerResponse, PdfError> {
    let exe = pdf_worker_exe()?;
    run_worker_with_exe(&exe, req, false)
}

/// Run a PDF request in an isolated child process, explicitly selecting the worker
/// executable and whether [`TestFault`] injection is enabled for tests.
pub fn run_worker_with_exe(
    exe: &Path,
    req: &WorkerRequest,
    allow_test_hook: bool,
) -> Result<WorkerResponse, PdfError> {
    // Reject missing or oversized inputs before spawning a child process.
    if req.fault.is_none() {
        let meta = std::fs::metadata(&req.path)?;
        if !meta.is_file() {
            return Err(PdfError::InvalidPdf(format!(
                "{} is not a regular file",
                req.path.display()
            )));
        }
        if meta.len() > req.limits.max_input_bytes {
            return Err(PdfError::InputTooLarge {
                size: meta.len(),
                limit: req.limits.max_input_bytes,
            });
        }
    }

    let payload = serde_json::to_vec(req)
        .map_err(|e| PdfError::Protocol(format!("serialize worker request: {e}")))?;

    let mut cmd = Command::new(exe);
    cmd.arg(WORKER_SUBCOMMAND)
        .env("RAYON_NUM_THREADS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if allow_test_hook && req.fault.is_some() {
        cmd.env(TEST_HOOK_ENV, "1");
    } else {
        cmd.env_remove(TEST_HOOK_ENV);
    }

    let mut spawned = spawn_child(&mut cmd, req.limits.memory_bytes)?;
    let deadline = Instant::now() + req.limits.timeout();

    // Write the small JSON request and close stdin so the child receives EOF immediately.
    if let Some(mut stdin) = spawned.child.stdin.take() {
        let _ = stdin.write_all(&payload);
        let _ = stdin.flush();
    }

    let stdout_pipe = spawned
        .child
        .stdout
        .take()
        .ok_or_else(|| PdfError::Protocol("worker stdout pipe unavailable".to_string()))?;
    let stderr_pipe = spawned
        .child
        .stderr
        .take()
        .ok_or_else(|| PdfError::Protocol("worker stderr pipe unavailable".to_string()))?;

    let max_out = req.limits.max_output_bytes;
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let stdout_thread = thread::spawn(move || {
        let res = read_capped(stdout_pipe, max_out);
        let _ = stdout_tx.send(res);
    });

    let stderr_thread = thread::spawn(move || read_stderr_snippet(stderr_pipe));

    let remaining = deadline.saturating_duration_since(Instant::now());
    let stdout_result = match stdout_rx.recv_timeout(remaining) {
        Ok(res) => res,
        Err(RecvTimeoutError::Timeout) => {
            spawned.kill_and_reap();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(PdfError::Timeout {
                seconds: req.limits.timeout_secs.max(1),
            });
        }
        Err(RecvTimeoutError::Disconnected) => {
            spawned.kill_and_reap();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(PdfError::WorkerCrashed(
                "worker stdout reader terminated unexpectedly".to_string(),
            ));
        }
    };

    let stdout_bytes = match stdout_result {
        Ok(bytes) => bytes,
        Err(err) => {
            spawned.kill_and_reap();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(err);
        }
    };

    let exit_deadline = deadline.max(Instant::now() + POST_EOF_EXIT_GRACE);
    let status = wait_until(&mut spawned, exit_deadline)?;
    let _ = stdout_thread.join();
    let stderr_text = stderr_thread.join().unwrap_or_default();

    if !status.success() {
        return Err(PdfError::WorkerCrashed(format_crash_message(
            status,
            &stderr_text,
        )));
    }

    let response: WorkerResponse = serde_json::from_slice(&stdout_bytes).map_err(|e| {
        let snippet = stderr_text.trim();
        if snippet.is_empty() {
            PdfError::Protocol(format!("invalid worker response JSON: {e}"))
        } else {
            PdfError::Protocol(format!("invalid worker response JSON: {e} ({snippet})"))
        }
    })?;

    match response {
        WorkerResponse::Error { error } => Err(PdfError::from_wire(error)),
        other => Ok(other),
    }
}

/// Entrypoint executed inside `pled pdf-worker`. Reads one [`WorkerRequest`] from stdin,
/// runs extraction/rendering, writes one [`WorkerResponse`] to stdout, and returns an exit code.
pub fn run_stdio_worker() -> i32 {
    let mut input = Vec::new();
    let read_res = std::io::stdin()
        .take(MAX_REQUEST_BYTES.saturating_add(1))
        .read_to_end(&mut input);
    if let Err(err) = read_res {
        eprintln!("pled pdf-worker: failed to read stdin: {err}");
        return 2;
    }
    if input.len() as u64 > MAX_REQUEST_BYTES {
        eprintln!("pled pdf-worker: request exceeded {MAX_REQUEST_BYTES} byte limit");
        return 2;
    }

    let req: WorkerRequest = match serde_json::from_slice(&input) {
        Ok(req) => req,
        Err(err) => {
            eprintln!("pled pdf-worker: invalid request JSON: {err}");
            return 2;
        }
    };

    if let Some(fault) = req.fault
        && std::env::var_os(TEST_HOOK_ENV).is_some_and(|v| v == "1")
    {
        execute_test_fault(fault);
    }

    let response = match crate::extract::process_request_in_process(&req) {
        Ok(resp) => resp,
        Err(err) => WorkerResponse::Error {
            error: err.to_wire(),
        },
    };

    let mut stdout = std::io::stdout().lock();
    if let Err(err) = serde_json::to_writer(&mut stdout, &response) {
        eprintln!("pled pdf-worker: failed to serialize response: {err}");
        return 3;
    }
    if let Err(err) = stdout.flush() {
        eprintln!("pled pdf-worker: failed to flush stdout: {err}");
        return 3;
    }
    0
}

fn execute_test_fault(fault: TestFault) {
    match fault {
        TestFault::Hang => {
            thread::sleep(Duration::from_secs(3600));
        }
        TestFault::Oom { mib } => {
            let bytes = mib.saturating_mul(1024 * 1024);
            let mut buf = Vec::<u8>::with_capacity(bytes);
            buf.resize(bytes, 1);
            // Touch one byte per page so the allocator / OS cannot leave pages unmapped.
            let mut sum = 0u64;
            for chunk in buf.chunks_mut(4096) {
                chunk[0] = 42;
                sum = sum.wrapping_add(u64::from(chunk[0]));
            }
            std::hint::black_box(sum);
        }
        TestFault::Panic => {
            panic!("pled pdf-worker injected test panic");
        }
        TestFault::FloodOutput { bytes } => {
            let chunk = vec![b'x'; 64 * 1024];
            let mut stdout = std::io::stdout().lock();
            let mut remaining = bytes;
            while remaining > 0 {
                let n = remaining.min(chunk.len());
                if stdout.write_all(&chunk[..n]).is_err() {
                    break;
                }
                remaining -= n;
            }
            let _ = stdout.flush();
            std::process::exit(0);
        }
    }
}

struct SpawnedWorker {
    child: Child,
    #[cfg(windows)]
    job: crate::worker_windows::WorkerJob,
}

impl SpawnedWorker {
    fn kill_and_reap(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_child(cmd: &mut Command, memory_bytes: u64) -> Result<SpawnedWorker, PdfError> {
    #[cfg(unix)]
    {
        let child = crate::worker_unix::spawn_isolated(cmd, memory_bytes)?;
        Ok(SpawnedWorker { child })
    }
    #[cfg(windows)]
    {
        let (child, job) = crate::worker_windows::spawn_isolated(cmd, memory_bytes)?;
        Ok(SpawnedWorker { child, job })
    }
    #[cfg(not(any(unix, windows)))]
    {
        // Unsupported OS: enforce wall-clock timeout and input/output caps only.
        let _ = memory_bytes;
        let child = cmd.spawn()?;
        Ok(SpawnedWorker { child })
    }
}

fn wait_until(spawned: &mut SpawnedWorker, deadline: Instant) -> Result<ExitStatus, PdfError> {
    loop {
        if let Some(status) = spawned.child.try_wait()? {
            return Ok(status);
        }
        let now = Instant::now();
        if now >= deadline {
            spawned.kill_and_reap();
            return Err(PdfError::WorkerCrashed(
                "worker did not exit after closing stdout".to_string(),
            ));
        }
        thread::sleep(Duration::from_millis(5).min(deadline - now));
    }
}

fn read_capped(mut reader: impl std::io::Read, limit: usize) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        if out.len().saturating_add(n) > limit {
            return Err(PdfError::OutputTooLarge { limit });
        }
        out.extend_from_slice(&buf[..n]);
    }
}

fn read_stderr_snippet(mut reader: impl std::io::Read) -> String {
    let mut out = Vec::new();
    let _ = reader
        .by_ref()
        .take(MAX_WORKER_STDERR_BYTES as u64)
        .read_to_end(&mut out);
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
                libc::SIGKILL => "killed (SIGKILL, possibly memory cap exceeded)",
                libc::SIGSEGV => "segmentation fault (SIGSEGV)",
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

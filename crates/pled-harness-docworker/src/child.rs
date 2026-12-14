//! The child side: the stdio entrypoint executed inside `pled doc-worker`.
//!
//! Reads one [`DocRequest`] from stdin, runs the job, writes one [`DocResponse`] to stdout
//! and returns the exit code. Anything that can allocate from file-controlled sizes (PDF and
//! spreadsheet parsers) runs here, never in the daemon.

use std::io::{Read as _, Write as _};
use std::thread;
use std::time::Duration;

use crate::TEST_HOOK_ENV;
use crate::limits::MAX_REQUEST_BYTES;
use crate::office_job;
use crate::protocol::{DocJob, DocRequest, DocResponse, TestFault};

/// Entrypoint of `pled doc-worker`. Returns the process exit code.
pub fn run_stdio_worker() -> i32 {
    let mut input = Vec::new();
    let read_res = std::io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input);
    if let Err(err) = read_res {
        eprintln!("pled doc-worker: failed to read stdin: {err}");
        return 2;
    }
    if input.len() > MAX_REQUEST_BYTES {
        eprintln!("pled doc-worker: request exceeded {MAX_REQUEST_BYTES} byte limit");
        return 2;
    }

    let req: DocRequest = match serde_json::from_slice(&input) {
        Ok(req) => req,
        Err(err) => {
            eprintln!("pled doc-worker: invalid request JSON: {err}");
            return 2;
        }
    };

    if let Some(fault) = &req.fault
        && std::env::var_os(TEST_HOOK_ENV).is_some_and(|v| v == "1")
    {
        execute_test_fault(fault);
    }

    let response = match &req.job {
        DocJob::Pdf(pdf) => match pled_harness_pdf::extract::process_request_in_process(pdf) {
            Ok(res) => DocResponse::Pdf(res),
            Err(err) => DocResponse::PdfFailed(err.to_wire()),
        },
        DocJob::Office(office) => match office_job::run(office) {
            Ok(res) => DocResponse::Office(res),
            Err(message) => DocResponse::OfficeFailed { message },
        },
    };

    let mut stdout = std::io::stdout().lock();
    if let Err(err) = serde_json::to_writer(&mut stdout, &response) {
        eprintln!("pled doc-worker: failed to serialize response: {err}");
        return 3;
    }
    if let Err(err) = stdout.flush() {
        eprintln!("pled doc-worker: failed to flush stdout: {err}");
        return 3;
    }
    0
}

fn touch_memory(mib: usize) -> Vec<u8> {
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
    buf
}

fn execute_test_fault(fault: &TestFault) {
    match fault {
        TestFault::Hang => {
            thread::sleep(Duration::from_secs(3600));
        }
        TestFault::Oom { mib } => {
            drop(touch_memory(*mib));
        }
        TestFault::HoldMemory { mib } => {
            let held = touch_memory(*mib);
            thread::sleep(Duration::from_secs(3600));
            std::hint::black_box(held);
        }
        TestFault::Panic => {
            panic!("pled doc-worker injected test panic");
        }
        TestFault::FloodOutput { bytes } => {
            let chunk = vec![b'x'; 64 * 1024];
            let mut stdout = std::io::stdout().lock();
            let mut remaining = *bytes;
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
        TestFault::ProbeEnv { name } => {
            match std::env::var(name) {
                Ok(value) => eprintln!("env {name}={value}"),
                Err(_) => eprintln!("env {name}=<unset>"),
            }
            std::process::exit(7);
        }
    }
}

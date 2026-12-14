//! Makes the `pled-harness-pdf` test binary act as its own `pled pdf-worker` child
//! process so isolation tests run against a real subprocess without building the main
//! `pled` binary.

use std::ffi::OsString;

#[ctor::ctor(unsafe)]
fn become_pdf_worker() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if let [_, sub] = args.as_slice()
        && sub == crate::WORKER_SUBCOMMAND
    {
        std::process::exit(crate::worker::run_stdio_worker());
    }
    if let Ok(exe) = std::env::current_exe() {
        crate::set_pdf_worker(exe);
    }
}

//! Makes the `pled-harness-tools` test binary act as its own `pled pdf-worker` child
//! process so `read` tool PDF integration tests run end-to-end against a real subprocess.

use std::ffi::OsString;

#[ctor::ctor(unsafe)]
fn become_pdf_worker() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if let [_, sub] = args.as_slice()
        && sub == pled_harness_pdf::WORKER_SUBCOMMAND
    {
        std::process::exit(pled_harness_pdf::worker::run_stdio_worker());
    }
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_pdf::set_pdf_worker(exe);
    }
}

//! Windows: makes a test binary its own `pled shell-worker`.
//!
//! Tasks run as `<worker> shell-worker -c <command>` (see `pled_harness_exec::shell`); the
//! `pled` binary registers itself, a test binary has no such subcommand. So the test binary
//! registers itself as the worker before `main`, and when it is started as one it runs the
//! command in the embedded shell and exits, never reaching the test harness.
//! Included by the lib's unit tests and by `tests/core_tests.rs`; Windows only.

use std::ffi::OsString;

#[ctor::ctor(unsafe)]
fn become_shell_worker() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if let [_, sub, flag, command] = args.as_slice()
        && sub == "shell-worker"
        && flag == "-c"
    {
        let code = command
            .to_str()
            .and_then(|command| pled_harness_shell::run(command).ok())
            .map_or(126, i32::from);
        std::process::exit(code);
    }
    if let Ok(exe) = std::env::current_exe() {
        pled_harness_exec::shell::set_shell_worker(exe);
    }
}

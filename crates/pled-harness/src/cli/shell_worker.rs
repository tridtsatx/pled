//! `pled shell-worker -c <command>`: one command of the `bash` tool in the embedded shell.
//! The task runner selects it on Windows; it is also callable on other OSes for integration
//! tests. The process exits with the command's status.

pub fn run(command: &str) -> ! {
    let code = match pled_harness_shell::run(command) {
        Ok(status) => i32::from(status),
        Err(err) => {
            eprintln!("pled shell-worker: {err}");
            // As bash does for a command it cannot execute.
            126
        }
    };
    std::process::exit(code)
}

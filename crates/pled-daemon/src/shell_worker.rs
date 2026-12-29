//! `pled-daemon shell-worker -c <command>`: one command in the embedded shell.

pub fn run(command: &str) -> ! {
    let code = match pled_harness_shell::run(command) {
        Ok(status) => i32::from(status),
        Err(err) => {
            eprintln!("pled shell-worker: {err}");
            126
        }
    };
    std::process::exit(code)
}

//! A shell script run by name (`./build.sh`, or a script on `PATH`) on Windows, which cannot
//! start one: as the kernel and bash do on Unix, by its `#!` line, here as a child shell in
//! this process ([`crate::child`]). A file with no `#!` line is a shell script too (bash's
//! fallback when a file is not a program). A `#!` line naming another interpreter fails with
//! a message that says how to run it.

use std::io::Read as _;
use std::path::Path;

use brush_core::ExecutionResult;
use brush_core::processes::{ChildProcess, LaunchRequest};

use crate::{Inherited, child};

/// Bytes read to find the `#!` line.
const HEAD_BYTES: u64 = 512;

/// The child running `request`'s program as a script, if it is one; `None` for a program
/// (or a file that cannot be read), which the launcher starts.
pub(crate) fn try_run(
    request: &LaunchRequest,
    inherited: &Inherited,
) -> Option<std::io::Result<ChildProcess>> {
    if !cfg!(windows) {
        return None;
    }
    let path = request.working_dir.join(&request.program);
    // A program by its extension (`.exe`, `.cmd`, ...: `PATHEXT`) starts as one.
    if brush_core::sys::fs::resolve_executable(path.clone()).as_ref() == Some(&path) {
        return None;
    }
    let head = read_head(&path)?;
    if head.starts_with(b"MZ") || head.contains(&0) {
        return None;
    }
    let first_line = String::from_utf8_lossy(head.split(|b| *b == b'\n').next().unwrap_or(&[]));
    let first_line = first_line.trim_end_matches('\r');
    let option = if first_line.starts_with("#!") {
        match child::shebang_shell(first_line) {
            Some(option) => option,
            None => return Some(Err(foreign_interpreter(&request.program, first_line))),
        }
    } else {
        None
    };

    // `bash [OPTION] PROGRAM ARG...`: `$0` is the program as resolved (relative as typed, or
    // the file found on `PATH`), as in bash.
    let mut argv: Vec<String> = option.into_iter().collect();
    argv.push(request.program.to_string_lossy().into_owned());
    argv.extend(request.args.iter().cloned());
    let invocation = match child::parse("bash", &argv) {
        Ok(invocation) => invocation,
        Err(message) => return Some(Err(std::io::Error::other(message))),
    };
    let env = request.env.clone();
    let cwd = request.working_dir.clone();
    let inherited = inherited.clone();
    let fds = request
        .open_files
        .iter_fds()
        .map(|(fd, file)| (fd, file.clone()))
        .collect();
    Some(Ok(ChildProcess::from_future(async move {
        child::run(invocation, env, cwd, fds, inherited)
            .await
            .map(ExecutionResult::new)
            .map_err(std::io::Error::other)
    })))
}

fn read_head(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut head = Vec::new();
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    Some(head)
}

fn foreign_interpreter(program: &Path, first_line: &str) -> std::io::Error {
    let interpreter = first_line.trim_start_matches("#!").trim();
    std::io::Error::other(format!(
        "{}: cannot run `{interpreter}` scripts by name on Windows; run the interpreter with \
         the script as its argument",
        program.display()
    ))
}

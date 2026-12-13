//! `awk`: an in-process interpreter for the POSIX awk language plus the common gawk
//! additions (`gensub`, `systime`, three-argument `match`, `length(array)`, `delete array`,
//! `nextfile`, `**`).
//!
//! Written for this crate rather than taken from crates.io: none of the candidates can stop
//! `system()` and `| "cmd"` from spawning processes or resolve files against a working
//! directory other than the process one. Here this crate never spawns anything: `system()`,
//! `print | "cmd"` and `"cmd" | getline` run through the [`Host`] the shell around awk
//! installs ([`with_host`]), so a command is whatever that shell makes of it, under its
//! policy; with no host they fail with an error. `print > "file"` and `getline < "file"`
//! resolve against `cwd`, and every resource is bounded: input and output sizes, string
//! length, array size, call depth, open files and commands, and the number of evaluation
//! steps.
//!
//! With a host, output is ordered as gawk orders it when standard output is not a terminal:
//! awk holds its output back and hands it over before `system()`, before a new output pipe
//! starts, at `fflush()` and `close()`, and at exit after the commands are closed (last
//! opened first); `/dev/stderr` is written at once. `close()` returns a command's exit
//! status. `"cmd" | getline` reads the whole output at its first call (at most
//! `MAX_INPUT_BYTES`) and leaves `NR` alone, as gawk does; `system()` returns the exit
//! status as the shell reports it (no `256 + signal` form).
//!
//! Differences from gawk/mawk: regular expressions are leftmost-first (not leftmost-longest),
//! strings are UTF-8 (invalid input is replaced), `RS` regular expressions and `FS=""` work
//! like gawk, a trailing `\r` is dropped from lines when `RS` is a newline, and `for (k in a)`
//! walks in insertion order.

mod ast;
mod builtins;
mod commands;
mod eval;
mod exec;
mod format;
mod host;
mod interp;
mod io;
mod lex;
mod parse;
mod parse_expr;
mod parse_stmt;
mod record;
mod regex;
mod source;
mod value;

#[cfg(test)]
mod awk_tests;
#[cfg(test)]
mod host_tests;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::{MAX_INPUT_BYTES, UtilError, UtilOutput, UtilResult};
use ast::{ARGC, ARGV, ENVIRON, FS, Var};
use interp::{Cell, Interp, Stop};
use value::Value;

pub use host::{Host, Spawned, with_host};

/// Stack of the interpreter thread: deep recursion in programs is bounded by explicit
/// limits, and those limits assume this much room.
const STACK_BYTES: usize = 64 << 20;

struct Cli {
    program: String,
    fs: Option<String>,
    assigns: Vec<(String, String)>,
    operands: Vec<String>,
}

pub fn awk(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    let cli = parse_cli(args, cwd)?;
    if stdin.is_some_and(|s| s.len() as u64 > MAX_INPUT_BYTES) {
        return Err(UtilError::failed("standard input too large"));
    }
    // The interpreter's thread sees the caller's environment (`ENVIRON`).
    let env = crate::environ::vars();
    let host = host::current();
    std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .name("awk".into())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, move || {
                crate::environ::with_env(env, || run(&cli, stdin, cwd, host))
            });
        match spawned {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|_| Err(UtilError::failed("internal error"))),
            Err(e) => Err(UtilError::failed(format!(
                "cannot start the interpreter: {e}"
            ))),
        }
    })
}

fn parse_cli(args: &[String], cwd: &Path) -> Result<Cli, UtilError> {
    let mut fs = None;
    let mut assigns = Vec::new();
    let mut program_files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--" {
            i += 1;
            break;
        }
        let Some(flag) = arg.strip_prefix('-').filter(|f| !f.is_empty()) else {
            break;
        };
        i += 1;
        let letter = flag.chars().next().unwrap_or('-');
        if !matches!(letter, 'F' | 'v' | 'f') {
            return Err(UtilError::usage(format!(
                "unsupported option -{flag} (supported: -F fs, -v var=value, -f progfile)"
            )));
        }
        let attached = &flag[1..];
        let value = if attached.is_empty() {
            let v = args.get(i).ok_or_else(|| {
                UtilError::usage(format!("option -{letter} requires an argument"))
            })?;
            i += 1;
            v.clone()
        } else {
            attached.to_string()
        };
        match letter {
            'F' => fs = Some(value),
            'f' => program_files.push(value),
            _ => match value.split_once('=') {
                Some((name, val)) => assigns.push((name.to_string(), val.to_string())),
                None => {
                    return Err(UtilError::usage(format!(
                        "-v needs var=value, got `{value}`"
                    )));
                }
            },
        }
    }
    let program = if program_files.is_empty() {
        let text = args.get(i).ok_or_else(|| {
            UtilError::usage("usage: awk [-F fs] [-v var=value] 'program' [file ...]")
        })?;
        i += 1;
        text.clone()
    } else {
        let mut text = String::new();
        for file in &program_files {
            let data =
                crate::io::read_file(cwd, file).map_err(|e| UtilError::usage(e.to_string()))?;
            text.push_str(&String::from_utf8_lossy(&data));
            text.push('\n');
        }
        text
    };
    Ok(Cli {
        program,
        fs,
        assigns,
        operands: args[i..].to_vec(),
    })
}

fn run(cli: &Cli, stdin: Option<&[u8]>, cwd: &Path, host: Option<Arc<dyn Host>>) -> UtilResult {
    let program = parse::parse_program(&cli.program).map_err(UtilError::usage)?;
    let mut interp = Interp::new(&program, io::Io::new(cwd.to_path_buf(), stdin, host));
    setup(&mut interp, cli).map_err(|stop| match stop {
        Stop::Error(message) => UtilError::usage(message),
        Stop::Exit | Stop::Next | Stop::NextFile => UtilError::usage("invalid command line"),
    })?;
    let code = interp.run();
    Ok(UtilOutput {
        stdout: std::mem::take(&mut interp.io.stdout),
        truncated: interp.io.truncated,
        stderr: std::mem::take(&mut interp.io.stderr),
        code,
    })
}

/// `ARGV`, `ENVIRON`, `-F` and `-v`.
fn setup(interp: &mut Interp<'_>, cli: &Cli) -> Result<(), Stop> {
    if let Cell::Arr(argv) = &interp.globals[ARGV] {
        let mut argv = argv.borrow_mut();
        let words = std::iter::once("awk").chain(cli.operands.iter().map(String::as_str));
        for (i, word) in words.enumerate() {
            if let Some(slot) = argv.entry(&i.to_string()) {
                *slot = Value::from_input(Rc::from(word));
            }
        }
    }
    interp.globals[ARGC] = Cell::Val(Value::Num(cli.operands.len() as f64 + 1.0));
    if let Cell::Arr(env) = &interp.globals[ENVIRON] {
        let mut env = env.borrow_mut();
        for (key, value) in crate::environ::vars() {
            if let Some(slot) = env.entry(&key) {
                *slot = Value::from_input(Rc::from(value.as_str()));
            }
        }
    }
    if let Some(fs) = &cli.fs {
        let fs = if fs == "t" {
            "\t".to_string()
        } else {
            lex::unescape(fs)
        };
        interp.set_var(Var::Global(FS), Value::str(&fs))?;
    }
    for (name, value) in &cli.assigns {
        interp.assign_command_line(name, value)?;
    }
    Ok(())
}

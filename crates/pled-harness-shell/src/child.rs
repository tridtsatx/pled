//! `bash`/`sh` run as a child shell in this process: `bash -c`, `bash script.sh`, a script
//! piped in, and a script run by its `#!` line. There is no `bash.exe` to start (and one on
//! `PATH`, Git's, would not see this shell's builtins), so the child is a fresh shell, as a
//! child process would be: it gets the exported variables, the working directory and the
//! open files, and nothing else (no functions, options or unexported variables). It runs
//! no profile or rc files, like the shell it runs in.
//!
//! `sh` is the same shell under that name: scripts written for `sh` run in bash.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;

use brush_core::ShellFd;
use brush_core::openfiles::OpenFile;

use crate::utils::quote;
use crate::{Inherited, Setup, build};

/// Largest script read from standard input.
const MAX_SCRIPT_BYTES: u64 = 16 * 1024 * 1024;

/// What runs: `bash -c`, `bash FILE`, or `bash [-s]` reading standard input.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Command(String),
    File(String),
    Stdin,
}

/// A parsed `bash [OPTION...] [-c COMMAND [NAME [ARG...]] | FILE [ARG...] | -s [ARG...]]`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Invocation {
    pub(crate) source: Source,
    /// `$0`.
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    /// `set` arguments (`-e`, `-o pipefail`, `+x`, ...), applied before the script.
    pub(crate) set: Vec<String>,
    /// `shopt -s`/`-u` names, applied before the script.
    pub(crate) shopt_on: Vec<String>,
    pub(crate) shopt_off: Vec<String>,
}

/// Why an invocation is refused, worded as bash words it; exit status 2.
pub(crate) fn parse(shell_name: &str, args: &[String]) -> Result<Invocation, String> {
    let mut set = Vec::new();
    let mut shopt_on = Vec::new();
    let mut shopt_off = Vec::new();
    let mut command_mode = false;
    let mut stdin_mode = false;
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        i += 1;
        match arg.as_str() {
            "--" | "-" => break,
            // No profile or rc file is ever read: these say so.
            "--norc" | "--noprofile" | "--login" | "-l" => {}
            "--posix" => set.extend(["-o".to_string(), "posix".to_string()]),
            "--rcfile" | "--init-file" => {
                return Err(format!("{arg}: rc files are not read by this shell"));
            }
            "-o" | "+o" | "-O" | "+O" => {
                let Some(value) = args.get(i) else {
                    return Err(format!("{arg}: option requires an argument"));
                };
                i += 1;
                match arg.as_str() {
                    "-O" => shopt_on.push(value.clone()),
                    "+O" => shopt_off.push(value.clone()),
                    _ => set.extend([arg.clone(), value.clone()]),
                }
            }
            long if long.starts_with("--") => {
                return Err(format!("{long}: invalid option"));
            }
            flags if flags.len() > 1 && (flags.starts_with('-') || flags.starts_with('+')) => {
                let on = flags.starts_with('-');
                let group_start = set.len();
                let mut letters = String::new();
                for c in flags.chars().skip(1) {
                    match c {
                        'c' if on => command_mode = true,
                        's' if on => stdin_mode = true,
                        'l' => {}
                        'i' => {
                            return Err("-i: interactive shells are not supported here".into());
                        }
                        'r' => return Err("-r: restricted shells are not supported here".into()),
                        'o' | 'O' => {
                            let Some(value) = args.get(i) else {
                                return Err(format!(
                                    "{}{c}: option requires an argument",
                                    &flags[..1]
                                ));
                            };
                            i += 1;
                            match (on, c) {
                                (true, 'O') => shopt_on.push(value.clone()),
                                (false, 'O') => shopt_off.push(value.clone()),
                                _ => set.extend([format!("{}o", &flags[..1]), value.clone()]),
                            }
                        }
                        'c' | 's' => {
                            return Err(format!("+{c}: invalid option"));
                        }
                        other => letters.push(other),
                    }
                }
                if !letters.is_empty() {
                    // Before any `-o NAME` the group took: `-euo pipefail`.
                    set.insert(group_start, format!("{}{letters}", &flags[..1]));
                }
            }
            _ => {
                i -= 1;
                break;
            }
        }
    }
    let rest = &args[i.min(args.len())..];
    let (source, name, args) = if command_mode {
        let Some((command, rest)) = rest.split_first() else {
            return Err("-c: option requires an argument".into());
        };
        let (name, args) = match rest.split_first() {
            Some((name, args)) => (name.clone(), args.to_vec()),
            None => (shell_name.to_string(), Vec::new()),
        };
        (Source::Command(command.clone()), name, args)
    } else if stdin_mode || rest.is_empty() {
        (Source::Stdin, shell_name.to_string(), rest.to_vec())
    } else {
        (
            Source::File(rest[0].clone()),
            rest[0].clone(),
            rest[1..].to_vec(),
        )
    };
    Ok(Invocation {
        source,
        name,
        args,
        set,
        shopt_on,
        shopt_off,
    })
}

/// Runs `invocation` in a fresh shell with `env` (the whole environment), in `cwd`, with
/// `fds` open, under its parent's policy and report; returns its exit status. Errors are
/// written to the child's stderr.
pub(crate) async fn run(
    invocation: Invocation,
    env: Vec<(String, String)>,
    cwd: PathBuf,
    fds: HashMap<ShellFd, OpenFile>,
    inherited: Inherited,
) -> Result<u8, brush_core::Error> {
    let stdin = fds.get(&0).cloned();
    // A script file gets its arguments as it starts, in its own call frame.
    let (shell_args, script_args) = match invocation.source {
        Source::File(_) => (Vec::new(), invocation.args),
        Source::Command(_) | Source::Stdin => (invocation.args, Vec::new()),
    };
    let setup = Setup {
        cwd,
        fds,
        env: Some(env),
        name: invocation.name,
        args: shell_args,
        inherited,
    };
    let mut shell = Box::pin(build(setup)).await?;
    let mut prelude = String::new();
    if !invocation.set.is_empty() {
        prelude.push_str("set");
        for word in &invocation.set {
            prelude.push(' ');
            prelude.push_str(&quote(word));
        }
        prelude.push_str(" || exit 2\n");
    }
    for (flag, names) in [("-s", &invocation.shopt_on), ("-u", &invocation.shopt_off)] {
        for name in names {
            prelude.push_str(&format!("shopt {flag} {} || exit 2\n", quote(name)));
        }
    }
    if !prelude.is_empty() {
        let params = shell.default_exec_params();
        let source = brush_core::SourceInfo::from("bash");
        let result = shell.run_string(prelude, &source, &params).await?;
        if !result.is_success() {
            return Ok(u8::from(result.exit_code));
        }
    }
    let result = match invocation.source {
        Source::Command(command) => Box::pin(shell.run_dash_c_command(command)).await?,
        Source::File(path) => {
            Box::pin(shell.run_script(PathBuf::from(path), script_args.into_iter())).await?
        }
        Source::Stdin => {
            let script = match stdin {
                Some(file) => read_script(file)?,
                None => String::new(),
            };
            Box::pin(shell.run_dash_c_command(script)).await?
        }
    };
    Ok(u8::from(result.exit_code))
}

/// The whole script from standard input, which a child reading the rest of its input
/// would then not see (bash reads a script from a pipe line by line).
fn read_script(file: OpenFile) -> Result<String, brush_core::Error> {
    if file.is_terminal() {
        return Ok(String::new());
    }
    let mut data = Vec::new();
    file.take(MAX_SCRIPT_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SCRIPT_BYTES {
        return Err(brush_core::Error::from(std::io::Error::other(format!(
            "script on standard input exceeds {MAX_SCRIPT_BYTES} bytes"
        ))));
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// The interpreter a `#!` line names, when it is a shell this one stands in for:
/// `#!/bin/bash`, `#!/usr/bin/env sh`, `#!/bin/bash -e` (with its one option word, which
/// Linux passes as one argument). `Some(None)`: a shell, no option.
pub(crate) fn shebang_shell(first_line: &str) -> Option<Option<String>> {
    let line = first_line.strip_prefix("#!")?.trim();
    let (program, option) = match line.split_once(char::is_whitespace) {
        Some((program, rest)) => (program, Some(rest.trim())),
        None => (line, None),
    };
    let base = |p: &str| -> String {
        let name = p.rsplit(['/', '\\']).next().unwrap_or(p);
        name.strip_suffix(".exe").unwrap_or(name).to_string()
    };
    let is_shell = |p: &str| matches!(base(p).as_str(), "bash" | "sh");
    if base(program) == "env" {
        // `env bash`, `env -S bash -e`
        let mut words = option?.split_whitespace();
        let mut shell = words.next()?;
        if shell == "-S" {
            shell = words.next()?;
        }
        if !is_shell(shell) {
            return None;
        }
        let rest: Vec<&str> = words.collect();
        return Some((!rest.is_empty()).then(|| rest.join(" ")));
    }
    if !is_shell(program) {
        return None;
    }
    Some(option.filter(|o| !o.is_empty()).map(str::to_string))
}

#[cfg(test)]
#[path = "child_tests.rs"]
mod child_tests;

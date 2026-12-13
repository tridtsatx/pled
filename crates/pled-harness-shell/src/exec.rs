//! `xargs` and `find -exec` that run any command: a function, a builtin or a program, each
//! in a subshell of its own (as a child process would be: what it changes does not reach
//! the caller or the next run), with standard input from the null device. They replace the
//! in-process utilities' `xargs` (which runs only those utilities) in this shell and reuse
//! their parsing: [`pled_harness_coreutils::xargs::plan`] and `find`'s own expression, with
//! the `-exec` action rewritten to `-print0` to collect the matches.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use brush_core::builtins::Builtin;
use brush_core::commands::{ShellForCommand, SimpleCommand};
use brush_core::openfiles::OpenFiles;
use brush_core::{CommandArg, ExecutionContext, ExecutionParameters, ExecutionResult, Shell};
use pled_harness_coreutils::UtilError;

use crate::Extensions;
use crate::msys::native_arg;
use crate::utils::{Call, read_stdin, write_all};

pub(crate) struct Xargs;
pub(crate) struct Find;

/// Longest command line one `-exec ... {} +` run gets, in characters: under Windows' limit
/// of 32767 for a program's whole command line.
const MAX_BATCH_CHARS: usize = 30_000;

/// Runs `argv` as a command in a subshell of `shell`, with `params` (its streams).
pub(crate) async fn run_argv(
    shell: &Shell<Extensions>,
    params: &ExecutionParameters,
    argv: &[String],
) -> Result<u8, brush_core::Error> {
    let Some(name) = argv.first() else {
        return Ok(0);
    };
    let mut subshell = shell.clone();
    let mut command = SimpleCommand::new(
        ShellForCommand::ParentShell(&mut subshell),
        params.clone(),
        name.clone(),
        argv.iter().map(|arg| CommandArg::from(arg.clone())),
    );
    command.use_functions = true;
    let spawned = Box::pin(command.execute()).await?;
    let waited = spawned.wait().await?;
    Ok(u8::from(ExecutionResult::from(waited).exit_code))
}

/// `params` with standard input from the null device, as xargs and find give their runs.
fn null_stdin(params: &ExecutionParameters) -> Result<ExecutionParameters, brush_core::Error> {
    let mut params = params.clone();
    params.set_fd(OpenFiles::STDIN_FD, brush_core::openfiles::null()?);
    Ok(params)
}

fn usage_error(name: &str, error: &UtilError) -> (String, u8) {
    match error {
        UtilError::Usage(message) => (format!("{name}: {message}"), 2),
        UtilError::Failed(message) => (format!("{name}: {message}"), 1),
    }
}

fn command_line(argv: &[String]) -> String {
    argv.join(" ")
}

impl Builtin<Extensions> for Call<Xargs> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let stdin = read_stdin(&context)?;
        if stdin
            .as_ref()
            .is_some_and(|data| data.len() as u64 > pled_harness_coreutils::MAX_INPUT_BYTES)
        {
            write_all(&context, b"", "xargs: standard input too large")?;
            return Ok(ExecutionResult::new(1));
        }
        let plan = match pled_harness_coreutils::xargs::plan(&self.args, stdin.as_deref()) {
            Ok(plan) => plan,
            Err(error) => {
                let (message, code) = usage_error("xargs", &error);
                write_all(&context, b"", &message)?;
                return Ok(ExecutionResult::new(code));
            }
        };
        let params = null_stdin(&context.params)?;
        let mut failed = false;
        for args in plan.runs {
            let mut argv = Vec::with_capacity(args.len() + 1);
            argv.push(plan.command.clone());
            argv.extend(args);
            if plan.verbose {
                write_all(&context, b"", &command_line(&argv))?;
            }
            // GNU xargs: 255 stops it (124), 126/127 stop it with that status, 1-125 make it
            // exit 123 after the remaining runs.
            match run_argv(context.shell, &params, &argv).await? {
                0 => {}
                255 => {
                    let message = format!("xargs: {}: exited with status 255; aborting", argv[0]);
                    write_all(&context, b"", &message)?;
                    return Ok(ExecutionResult::new(124));
                }
                code @ (126 | 127) => return Ok(ExecutionResult::new(code)),
                _ => failed = true,
            }
        }
        Ok(ExecutionResult::new(if failed { 123 } else { 0 }))
    }
}

/// How a `-exec`-like action runs its command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExecKind {
    /// `-exec`: in the shell's directory, with the path as find shows it.
    Exec,
    /// `-execdir`: in the file's directory, with `./NAME`.
    ExecDir,
    /// `-ok`: like `-exec`, after a `y` on standard input.
    Ok,
    /// `-okdir`: like `-execdir`, after a `y` on standard input.
    OkDir,
}

/// `find`'s arguments split around its one `-exec` action, which must end the expression:
/// only there is the action's own result (the command's status) unused, so the matches can
/// be collected first (with `-print0` in its place) and the command run after.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FindExec {
    /// `find`'s arguments with `-print0` for the action.
    pub(crate) find_args: Vec<String>,
    pub(crate) kind: ExecKind,
    /// The command, `{}` where the path goes.
    pub(crate) command: Vec<String>,
    /// `{} +`: many paths per run.
    pub(crate) batch: bool,
}

/// `Ok(None)`: no `-exec`-like action. An error is worded for `find: ...`.
pub(crate) fn split_find_exec(args: &[String]) -> Result<Option<FindExec>, String> {
    let Some(start) = args.iter().position(|arg| exec_kind(arg).is_some()) else {
        return Ok(None);
    };
    let kind = exec_kind(&args[start]).ok_or("internal: action vanished")?;
    let action = &args[start];
    let rest = &args[start + 1..];
    let Some(end) = rest.iter().position(|arg| arg == ";" || arg == "+") else {
        return Err(format!("missing argument to `{action}'"));
    };
    let command = rest[..end].to_vec();
    let batch = rest[end] == "+";
    if command.is_empty() {
        return Err(format!("missing argument to `{action}'"));
    }
    if batch {
        // GNU: `{}` must end the command, and appear only there.
        if command.last().map(String::as_str) != Some("{}")
            || command[..command.len() - 1]
                .iter()
                .any(|w| w.contains("{}"))
        {
            return Err(format!(
                "only one instance of {{}} is supported with {action} ... +"
            ));
        }
        if matches!(kind, ExecKind::Ok | ExecKind::OkDir) {
            return Err(format!(
                "{action} ... + is not supported; use {action} ... \\;"
            ));
        }
    }
    let after = &rest[end + 1..];
    if !after.is_empty() {
        return Err(format!(
            "`{action}' must be the last part of the expression here (found `{}' after it); \
             filter first, e.g. `find ... -name X {action} CMD {{}} \\;'",
            after.join(" ")
        ));
    }
    let before = &args[..start];
    if let Some(other) = before
        .iter()
        .find(|arg| matches!(arg.as_str(), "-print" | "-print0" | "-delete" | "-fprint"))
    {
        return Err(format!(
            "`{other}' together with `{action}' is not supported here"
        ));
    }
    let mut find_args = before.to_vec();
    find_args.push("-print0".to_string());
    Ok(Some(FindExec {
        find_args,
        kind,
        command,
        batch,
    }))
}

fn exec_kind(arg: &str) -> Option<ExecKind> {
    match arg {
        "-exec" => Some(ExecKind::Exec),
        "-execdir" => Some(ExecKind::ExecDir),
        "-ok" => Some(ExecKind::Ok),
        "-okdir" => Some(ExecKind::OkDir),
        _ => None,
    }
}

/// The command for one path, or for a batch: `{}` replaced (inside words too, as GNU find
/// does for `\;`), or the paths appended for `+`.
pub(crate) fn command_for(command: &[String], paths: &[String], batch: bool) -> Vec<String> {
    if batch {
        let mut argv = command[..command.len() - 1].to_vec();
        argv.extend(paths.iter().cloned());
        return argv;
    }
    let path = paths.first().map_or("", String::as_str);
    command
        .iter()
        .map(|word| word.replace("{}", path))
        .collect()
}

/// `path` (as find shows it) split for `-execdir`: its directory and `./NAME`.
fn in_its_dir(cwd: &Path, path: &str) -> (PathBuf, String) {
    let full = cwd.join(path);
    let dir = full
        .parent()
        .map_or_else(|| cwd.to_path_buf(), Path::to_path_buf);
    let name = full
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    (dir, format!("./{name}"))
}

impl Builtin<Extensions> for Call<Find> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let args: Vec<String> = self
            .args
            .iter()
            .map(|arg| native_arg(arg, false).into_owned())
            .collect();
        let exec = match split_find_exec(&args) {
            Ok(Some(exec)) => exec,
            Ok(None) => return crate::utils::run_util(&context, "find", &args).await,
            Err(message) => {
                write_all(&context, b"", &format!("find: {message}"))?;
                return Ok(ExecutionResult::new(1));
            }
        };
        let cwd = context.shell.working_dir().to_path_buf();
        let found = pled_harness_coreutils::run("find", &exec.find_args, None, &cwd);
        write_all(&context, b"", &found.stderr)?;
        let mut status = u8::try_from(found.code).unwrap_or(1);
        let paths: Vec<String> = found
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect();
        let params = null_stdin(&context.params)?;
        let in_dir = matches!(exec.kind, ExecKind::ExecDir | ExecKind::OkDir);
        for (dir, group) in groups(&cwd, paths, in_dir, exec.batch) {
            let argv = command_for(&exec.command, &group, exec.batch);
            if matches!(exec.kind, ExecKind::Ok | ExecKind::OkDir) && !confirm(&context, &argv)? {
                continue;
            }
            let code = match dir {
                Some(dir) => {
                    let mut subshell = context.shell.clone();
                    subshell.set_working_dir(&dir)?;
                    run_argv(&subshell, &params, &argv).await?
                }
                None => run_argv(context.shell, &params, &argv).await?,
            };
            // `\;`: the status is the action's result, unused here; `+`: a failure makes
            // find exit 1.
            if exec.batch && code != 0 {
                status = 1;
            }
        }
        Ok(ExecutionResult::new(status))
    }
}

/// The runs: the directory to run in (`-execdir`) and the paths each gets, one per run, or
/// for `+` as many as fit in [`MAX_BATCH_CHARS`] (and, with `-execdir`, share a directory).
pub(crate) fn groups(
    cwd: &Path,
    paths: Vec<String>,
    in_dir: bool,
    batch: bool,
) -> Vec<(Option<PathBuf>, Vec<String>)> {
    let mut groups: Vec<(Option<PathBuf>, Vec<String>)> = Vec::new();
    let mut length = 0;
    for path in paths {
        let (dir, shown) = if in_dir {
            let (dir, shown) = in_its_dir(cwd, &path);
            (Some(dir), shown)
        } else {
            (None, path)
        };
        let cost = shown.len() + 3;
        match groups.last_mut() {
            Some((last_dir, group))
                if batch && *last_dir == dir && length + cost <= MAX_BATCH_CHARS =>
            {
                group.push(shown);
            }
            _ => {
                groups.push((dir, vec![shown]));
                length = 0;
            }
        }
        length += cost;
    }
    groups
}

/// `-ok`'s question on stderr, answered by a line of standard input starting with `y`.
fn confirm(
    context: &ExecutionContext<'_, Extensions>,
    argv: &[String],
) -> Result<bool, brush_core::Error> {
    let mut err = context.stderr();
    write!(err, "< {} > ? ", command_line(argv))?;
    err.flush()?;
    let Some(mut file) = context.try_fd(OpenFiles::STDIN_FD) else {
        return Ok(false);
    };
    // One byte per read: the answer line is consumed up to its newline and no further, so the
    // next `-ok` reads the next line.
    let mut first = None;
    let mut byte = [0u8; 1];
    for _ in 0..256 {
        if file.read(&mut byte)? == 0 || byte[0] == b'\n' {
            break;
        }
        first.get_or_insert(byte[0]);
    }
    Ok(matches!(first, Some(b'y' | b'Y')))
}

#[cfg(test)]
#[path = "exec_tests.rs"]
mod exec_tests;

//! An embedded bash-compatible shell for the `bash` tool where no POSIX shell exists.
//!
//! On Windows the task runner starts `pled shell-worker -c '<command>'`, one process per
//! command, and that process calls [`run`]. The language is brush's (`brush-core`); the
//! common utilities (`ls`, `cat`, `grep`, `find`, `sed`, `xargs`, ...) are the in-process
//! ones of `pled-harness-coreutils`, registered as builtins, so pipelines work without Git
//! or MSYS on `PATH`. Builtins win over `PATH`: Windows' own `find.exe` and `sort.exe` never
//! shadow them; `name.exe` still reaches a program of that name.
//!
//! Fixes for brush's Windows gaps live here, behind rush-p's extension points, not in
//! rush-p: MSYS paths (`/c/x`, `/tmp`) and the `/dev` devices for the paths the shell opens,
//! utility operands and program arguments ([`msys`]); `PATHEXT` resolution of the program
//! actually spawned, so `npx` runs `npx.cmd` (which std starts through `cmd.exe /d /c`);
//! `bash`/`sh` and `#!` scripts as child shells in this process; `xargs` and `find -exec`
//! that run any command; GNU `timeout`, which ends a command's whole process tree through a
//! Job Object; `ulimit`; `LANG=C.UTF-8` when unset; and error text without colour.
//!
//! For the agent running it ([`run_with`], and [`run`] from the `bash` tool's environment,
//! `pled_harness_types::shell_worker`): every command is judged again by the tool's risk
//! rules once its words are expanded, and refused above the risk the call was cleared for
//! ([`policy`]); a command substitution keeps at most [`SUBSTITUTION_LIMIT`] bytes; each
//! command's final stdout/stderr keeps at most 1 MiB per destination; and the errors the
//! tool can add a hint to are recorded beside the output ([`report`]).
//!
//! Signals and jobs: rush-p emulates them in-process (`kill $$`, `kill $!`, traps, `wait`);
//! this crate gives it what reaches past the shell on Windows (`signals`): `kill PID` of
//! other processes, and the console's Ctrl-Break, which the task runner sends the worker's
//! process group as its graceful stop. The worker's foreground children are in that group
//! and get it too; the shell runs its TERM trap or ends with 143 after its `EXIT` trap.
//! Background jobs' processes lead groups of their own: `kill` sends them Ctrl-Break, then
//! ends what is left through the job's Job Object (`launcher`). Children that ignore the
//! task runner's Ctrl-Break are left to the task's Job Object.
//!
//! Builds and is tested on every OS; only the Windows binary uses it.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use brush_builtins::BuiltinSet;
use brush_core::extensions::{DefaultTaskSpawner, ShellExtensions};
use brush_core::openfiles::OpenFile;
use brush_core::{ProfileLoadBehavior, RcLoadBehavior, Shell, ShellFd, ShellVariable};
use pled_harness_types::RiskLevel;
use pled_harness_types::shell_worker::{self, ReportedError};

mod awk_host;
mod child;
mod commands;
mod exec;
mod launcher;
#[cfg(windows)]
mod leaders;
pub mod msys;
mod policy;
mod report;
mod script;
mod signals;
mod suggest;
mod utils;

/// Most bytes a command substitution keeps (`x=$(...)`): the in-process utilities' input
/// limit. Past it the command gets a broken pipe and the shell warns.
pub const SUBSTITUTION_LIMIT: usize = 32 * 1024 * 1024;

/// Final output per command and destination, independent of substitution and task spool.
const COMMAND_OUTPUT_LIMIT: usize = 1024 * 1024;

/// Why the shell could not run a command at all. A command that fails is not an error: its
/// status is the result.
#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("cannot start the shell runtime: {0}")]
    Runtime(#[source] std::io::Error),
    #[error("cannot read the working directory: {0}")]
    WorkingDir(#[source] std::io::Error),
    #[error(transparent)]
    Shell(#[from] brush_core::Error),
}

/// Standard streams for [`run_in`]; `None` inherits the process's own.
#[derive(Debug, Default)]
pub struct Streams {
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
}

/// What the agent asks of a run besides the command.
#[derive(Debug, Default, Clone)]
pub struct RunOptions {
    /// Refuse commands and redirections that rate above this once expanded; `None`
    /// allows everything.
    pub risk_ceiling: Option<RiskLevel>,
    /// The user's home directory as the risk rules see it; `None`: `HOME`, else
    /// `USERPROFILE`, as the `bash` tool's own check.
    pub home: Option<PathBuf>,
}

/// How a run ended.
#[derive(Debug)]
pub struct Outcome {
    pub status: u8,
    /// The errors the `bash` tool can add a hint to, the first ones.
    pub errors: Vec<ReportedError>,
}

/// Run `command` as `bash -c` would, in the current directory with the process's
/// environment and standard streams, and return its exit status. The `bash` tool's
/// environment (`pled_harness_types::shell_worker`) sets the risk ceiling and the file the
/// errors are reported to.
pub fn run(command: &str) -> Result<u8, ShellError> {
    let cwd = std::env::current_dir().map_err(ShellError::WorkingDir)?;
    let options = RunOptions {
        risk_ceiling: std::env::var(shell_worker::RISK_CEILING_ENV)
            .ok()
            .and_then(|name| shell_worker::parse_risk(&name)),
        home: None,
    };
    // Two workers: the shell's own task and a pipeline stage or a waited-on child at a
    // time; builtins that block run on tokio's blocking pool.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(ShellError::Runtime)?;
    let outcome = runtime.block_on(run_with(command, &cwd, Streams::default(), options));
    // Like `bash -c`: a background job (`sleep 9 &` as a builtin) does not hold the exit.
    runtime.shutdown_background();
    let outcome = outcome?;
    if let Some(path) = std::env::var_os(shell_worker::REPORT_ENV) {
        write_report(Path::new(&path), &outcome.errors);
    }
    Ok(outcome.status)
}

/// Writes the report into the file the tool created. Nothing when there is nothing to
/// report, or the file is gone (the tool stopped waiting): it is never created here.
fn write_report(path: &Path, errors: &[ReportedError]) {
    use std::io::Write as _;
    if errors.is_empty() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
    {
        let _ = file.write_all(shell_worker::render_report(errors).as_bytes());
    }
}

/// [`run`] in `cwd` with the given streams, on the caller's tokio runtime (multi-thread),
/// with no risk ceiling.
pub async fn run_in(command: &str, cwd: &Path, streams: Streams) -> Result<u8, ShellError> {
    let outcome = run_with(command, cwd, streams, RunOptions::default()).await?;
    Ok(outcome.status)
}

/// [`run_in`] with the agent's `options`.
pub async fn run_with(
    command: &str,
    cwd: &Path,
    streams: Streams,
    options: RunOptions,
) -> Result<Outcome, ShellError> {
    let mut fds = HashMap::new();
    for (fd, file) in [(0, streams.stdin), (1, streams.stdout), (2, streams.stderr)] {
        if let Some(file) = file {
            fds.insert(fd, OpenFile::from(file));
        }
    }
    let setup = Setup {
        cwd: cwd.to_path_buf(),
        fds,
        env: None,
        name: "bash".to_string(),
        args: Vec::new(),
        inherited: Inherited {
            policy: options
                .risk_ceiling
                .map_or_else(policy::RiskPolicy::default, |ceiling| {
                    let home = options.home.unwrap_or_else(policy::RiskPolicy::home);
                    policy::RiskPolicy::new(ceiling, home)
                }),
            report: report::Report::default(),
        },
    };
    let report = setup.inherited.report.clone();
    let mut shell = build(setup).await?;
    #[cfg(windows)]
    let _console = signals::forward_console_events(shell.signals().clone());
    let result = shell.run_dash_c_command(command).await?;
    Ok(Outcome {
        status: u8::from(result.exit_code),
        errors: report.errors(),
    })
}

/// What a shell starts with.
pub(crate) struct Setup {
    pub(crate) cwd: PathBuf,
    /// Open files by descriptor; a standard stream missing here is the process's own.
    pub(crate) fds: HashMap<ShellFd, OpenFile>,
    /// The whole environment (a child shell's); `None` inherits the process's.
    pub(crate) env: Option<Vec<(String, String)>>,
    /// `$0`.
    pub(crate) name: String,
    /// `$1`, `$2`, ...
    pub(crate) args: Vec<String>,
    pub(crate) inherited: Inherited,
}

/// What a shell shares with the shells it starts (`bash -c`, a script run by name): its
/// policy and its error report.
#[derive(Clone, Default)]
pub(crate) struct Inherited {
    pub(crate) policy: policy::RiskPolicy,
    pub(crate) report: report::Report,
}

impl Inherited {
    pub(crate) fn of(shell: &Shell<Extensions>) -> Self {
        Self {
            policy: shell.command_policy().clone(),
            report: shell.error_formatter().report.clone(),
        }
    }
}

pub(crate) async fn build(setup: Setup) -> Result<Shell<Extensions>, brush_core::Error> {
    let is_root = setup.env.is_none();
    let mut builtins = brush_builtins::default_builtins::<Extensions>(BuiltinSet::BashMode);
    utils::register(&mut builtins);
    let mut builder = Shell::builder_with_extensions::<Extensions>()
        .builtins(builtins)
        .shell_name(setup.name)
        .shell_args(setup.args)
        .profile(ProfileLoadBehavior::Skip)
        .rc(RcLoadBehavior::Skip)
        .working_dir(setup.cwd)
        .fds(setup.fds)
        .error_formatter(report::PlainErrors {
            report: setup.inherited.report.clone(),
        })
        .command_policy(setup.inherited.policy.clone())
        .process_launcher(launcher::Launcher::new(setup.inherited))
        .max_command_substitution_bytes(SUBSTITUTION_LIMIT)
        .do_not_inherit_env(!is_root);
    let mut has_lang = std::env::var_os("LANG").is_some();
    if let Some(env) = setup.env {
        has_lang = env.iter().any(|(name, _)| name == "LANG");
        for (name, value) in env {
            let mut var = ShellVariable::new(value);
            var.export();
            builder = builder.var(name, var);
        }
    }
    // Like a POSIX system's default locale, but UTF-8: what models and Windows' own
    // programs write. A `LANG` from the environment wins.
    if !has_lang {
        let mut var = ShellVariable::new("C.UTF-8");
        var.export();
        builder = builder.var("LANG", var);
    }
    // Children inherit tagged destinations; tagging their new streams could limit pipe ends.
    if is_root {
        builder.build_with_output_limit(COMMAND_OUTPUT_LIMIT).await
    } else {
        builder.build().await
    }
}

#[derive(Clone, Default)]
pub(crate) struct Extensions;

impl ShellExtensions for Extensions {
    type ErrorFormatter = report::PlainErrors;
    type ProcessLauncher = launcher::Launcher;
    type TaskSpawner = DefaultTaskSpawner;
    type PathMapper = msys::PathMap;
    type ProcessSignaler = signals::Signaler;
    type CommandPolicy = policy::RiskPolicy;
}

//! In-process implementations of the utilities a shell or an agent reaches for most often.
//!
//! Pure library: no async runtime, no processes. Every utility has the shape
//! `fn(args, stdin, cwd) -> UtilResult` and [`run`] dispatches by name and folds errors into a
//! [`UtilOutput`] (usage errors and unsupported flags exit 2, runtime errors exit 1), so a
//! shell can wire each name as a builtin with argv, stdin, stdout and stderr.
//! Flags are never silently ignored: an option a utility does not implement is an error.
//! Inputs larger than [`MAX_INPUT_BYTES`] are refused and output is capped at
//! [`MAX_OUTPUT_BYTES`].
//!
//! Portable by construction: paths are printed with forward slashes on every OS, hidden
//! files and case-insensitive names follow the OS, and text tools accept CRLF input.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::Path;

mod args;
pub mod argscan;
pub mod awk;
pub mod cat;
pub mod chmod;
pub mod cmp;
pub mod comm;
mod cond;
pub mod cut;
mod date;
pub mod diff;
pub mod echo;
mod env;
mod environ;
pub mod expr;
mod fileops;
mod fileops_more;
pub mod find;
mod find_expr;
pub mod fsinfo;
pub mod grep;
mod grep_scan;
pub mod hash;
mod io;
pub mod jq;
mod jq_builtins;
mod jq_eval;
mod jq_lex;
mod jq_parse;
mod jq_value;
pub mod lines;
pub mod ls;
pub mod md5;
pub mod merge;
pub mod od;
mod open_files;
pub mod pipeline;
mod platform;
mod re;
mod regex_posix;
pub mod sed;
mod sed_script;
pub mod seq;
pub mod sorting;
mod timespec;
pub mod touch;
pub mod tr;
pub mod tree;
mod ui;
pub mod uname;
pub mod xargs;
pub mod xxd;
pub mod yes;

#[cfg(test)]
mod test_util;

/// Largest single input (file or piped data) a utility will read.
pub const MAX_INPUT_BYTES: u64 = 32 * 1024 * 1024;
/// Largest collected stdout. A shorter prefix is for display, never for a pipe.
pub const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// Names of every supported utility.
pub const UTILS: &[&str] = &[
    // text
    "wc",
    "head",
    "tail",
    "sort",
    "uniq",
    "cut",
    "tr",
    "nl",
    "tac",
    "rev",
    "paste",
    "join",
    "awk",
    "sed",
    "grep",
    "cat",
    "echo",
    "printf",
    "diff",
    "jq",
    // paths and files
    "basename",
    "dirname",
    "realpath",
    "stat",
    "du",
    "tree",
    "ls",
    "find",
    "mkdir",
    "cp",
    "mv",
    "rm",
    "touch",
    "tee",
    "chmod",
    "ln",
    "mktemp",
    "rmdir",
    // hashing and encoding
    "sha256sum",
    "md5sum",
    "base64",
    "xxd",
    // environment and process
    "pwd",
    "env",
    "printenv",
    "which",
    "date",
    "sleep",
    "true",
    "false",
    "test",
    "[",
    "xargs",
    // numbers, comparison, system
    "cmp",
    "comm",
    "expr",
    "od",
    "seq",
    "uname",
    "yes",
];

/// Result of one utility run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UtilOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub code: i32,
    /// A resource limit omitted output, even if the utility exited successfully.
    pub truncated: bool,
}

impl UtilOutput {
    /// Successful output (exit 0).
    pub fn ok(stdout: impl Into<Vec<u8>>) -> Self {
        Self {
            stdout: stdout.into(),
            ..Self::default()
        }
    }

    /// Output with an explicit exit code (e.g. `diff` exits 1 when files differ).
    pub fn with_code(stdout: impl Into<Vec<u8>>, code: i32) -> Self {
        Self {
            stdout: stdout.into(),
            code,
            ..Self::default()
        }
    }

    /// A failure with no stdout.
    pub fn error(code: i32, message: impl Into<String>) -> Self {
        Self {
            stderr: message.into(),
            code,
            ..Self::default()
        }
    }

    /// Stdout decoded lossily.
    pub fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

/// Why a utility could not complete.
#[derive(Debug, thiserror::Error)]
pub enum UtilError {
    /// Bad usage or an unsupported flag (exit 2).
    #[error("{0}")]
    Usage(String),
    /// A runtime failure such as a missing file (exit 1).
    #[error("{0}")]
    Failed(String),
}

impl UtilError {
    pub fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

pub type UtilResult = Result<UtilOutput, UtilError>;

/// Utilities that only read files and print: they never change the file system, show the
/// process environment, wait, or run another utility. An allow-list, so a new utility is
/// left out until someone decides it belongs here. The read-only `util` tool offers these.
pub const READ_ONLY_UTILS: &[&str] = &[
    "wc",
    "head",
    "tail",
    "sort",
    "uniq",
    "cut",
    "tr",
    "nl",
    "tac",
    "rev",
    "paste",
    "join",
    "sed",
    "grep",
    "cat",
    "echo",
    "printf",
    "diff",
    "jq",
    "basename",
    "dirname",
    "realpath",
    "stat",
    "du",
    "tree",
    "ls",
    "find",
    "sha256sum",
    "md5sum",
    "base64",
    "xxd",
    "pwd",
    "which",
    "date",
    "true",
    "false",
    "test",
    "[",
    "cmp",
    "comm",
    "expr",
    "od",
    "seq",
    "uname",
    "yes",
];

pub use date::interval_seconds;
pub use environ::with_env;
pub use open_files::{OpenOperand, OpenOperands, with_open_files};

/// Whether `name` is one of [`UTILS`].
pub fn is_supported(name: &str) -> bool {
    UTILS.contains(&name)
}

/// Whether `name` is one of [`READ_ONLY_UTILS`].
pub fn is_read_only(name: &str) -> bool {
    READ_ONLY_UTILS.contains(&name)
}

/// Whether this invocation of `name` only reads: [`is_read_only`], and not `sed -i` or
/// `find -delete`, which write through an otherwise read-only utility.
pub fn is_read_only_invocation(name: &str, args: &[String]) -> bool {
    is_read_only(name)
        && match name {
            "sed" => !sed::edits_in_place(args),
            "find" => !args.iter().any(|a| a == "-delete"),
            _ => true,
        }
}

/// Like [`run`], but stdout goes to `sink` as it is produced instead of being collected, so
/// a utility with endless output (`yes`) is limited only by the reader: it stops when the
/// sink fails (a closed pipe) and exits 0. Every other utility runs to completion and then
/// writes its output to `sink`. The shell caps the final destination, not pipes or files.
/// The returned [`UtilOutput`] has an empty `stdout`; a sink
/// failure other than a closed pipe is reported on stderr with exit 1.
pub fn run_streaming(
    name: &str,
    args: &[String],
    stdin: Option<&[u8]>,
    cwd: &Path,
    sink: &mut dyn std::io::Write,
) -> UtilOutput {
    let write_failed =
        |e: &std::io::Error| UtilOutput::error(1, format!("{name}: write error: {e}"));
    if name == "yes" {
        return match yes::line(args) {
            Ok(line) => {
                let e = yes::stream(&line, sink);
                if e.kind() == std::io::ErrorKind::BrokenPipe {
                    UtilOutput::default()
                } else {
                    write_failed(&e)
                }
            }
            Err(e) => finish(name, Err(e)),
        };
    }
    let mut out = execute(name, args, stdin, cwd);
    if let Err(e) = sink.write_all(&out.stdout).and_then(|()| sink.flush())
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        out.stderr.push_str(&format!("{name}: write error: {e}\n"));
        out.code = 1;
    }
    out.stdout.clear();
    out
}

/// Run utility `name`. Unknown names exit 2.
pub fn run(name: &str, args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilOutput {
    let mut out = execute(name, args, stdin, cwd);
    if out.stdout.len() > MAX_OUTPUT_BYTES {
        out.stdout.truncate(MAX_OUTPUT_BYTES);
        out.truncated = true;
        if !out.stderr.is_empty() && !out.stderr.ends_with('\n') {
            out.stderr.push('\n');
        }
        out.stderr.push_str(&format!(
            "{name}: output truncated at {MAX_OUTPUT_BYTES} bytes\n"
        ));
    }
    out
}

fn execute(name: &str, args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilOutput {
    let result = match name {
        "wc" => lines::wc(args, stdin, cwd),
        "head" => lines::head(args, stdin, cwd),
        "tail" => lines::tail(args, stdin, cwd),
        "tac" => lines::tac(args, stdin, cwd),
        "rev" => lines::rev(args, stdin, cwd),
        "nl" => lines::nl(args, stdin, cwd),
        "sort" => sorting::sort(args, stdin, cwd),
        "uniq" => sorting::uniq(args, stdin, cwd),
        "cut" => cut::cut(args, stdin, cwd),
        "tr" => tr::tr(args, stdin, cwd),
        "paste" => merge::paste(args, stdin, cwd),
        "join" => merge::join(args, stdin, cwd),
        "basename" => fsinfo::basename(args, stdin, cwd),
        "dirname" => fsinfo::dirname(args, stdin, cwd),
        "realpath" => fsinfo::realpath(args, stdin, cwd),
        "stat" => fsinfo::stat(args, stdin, cwd),
        "du" => fsinfo::du(args, stdin, cwd),
        "tree" => tree::tree(args, stdin, cwd),
        "diff" => diff::diff(args, stdin, cwd),
        "jq" => jq::jq(args, stdin, cwd),
        "sha256sum" => hash::sha256sum(args, stdin, cwd),
        "md5sum" => hash::md5sum(args, stdin, cwd),
        "base64" => hash::base64(args, stdin, cwd),
        "xxd" => xxd::xxd(args, stdin, cwd),
        "awk" => awk::awk(args, stdin, cwd),
        "sed" => sed::sed(args, stdin, cwd),
        "grep" => grep::grep(args, stdin, cwd),
        "cat" => cat::cat(args, stdin, cwd),
        "echo" => echo::echo(args, stdin, cwd),
        "printf" => echo::printf(args, stdin, cwd),
        "ls" => ls::ls(args, stdin, cwd),
        "find" => find::find(args, stdin, cwd),
        "mkdir" => fileops::mkdir(args, stdin, cwd),
        "cp" => fileops::cp(args, stdin, cwd),
        "mv" => fileops::mv(args, stdin, cwd),
        "rm" => fileops::rm(args, stdin, cwd),
        "touch" => touch::touch(args, stdin, cwd),
        "tee" => fileops::tee(args, stdin, cwd),
        "chmod" => chmod::chmod(args, stdin, cwd),
        "ln" => fileops_more::ln(args, stdin, cwd),
        "mktemp" => fileops_more::mktemp(args, stdin, cwd),
        "rmdir" => fileops_more::rmdir(args, stdin, cwd),
        "pwd" => env::pwd(args, stdin, cwd),
        "env" => env::env(args, stdin, cwd),
        "printenv" => env::printenv(args, stdin, cwd),
        "which" => env::which(args, stdin, cwd),
        "date" => date::date(args, stdin, cwd),
        "sleep" => date::sleep(args, stdin, cwd),
        "true" => cond::true_cmd(args, stdin, cwd),
        "false" => cond::false_cmd(args, stdin, cwd),
        "test" => cond::test(args, stdin, cwd),
        "[" => cond::bracket(args, stdin, cwd),
        "xargs" => xargs::xargs(args, stdin, cwd),
        "cmp" => cmp::cmp(args, stdin, cwd),
        "comm" => comm::comm(args, stdin, cwd),
        "expr" => expr::expr(args, stdin, cwd),
        "od" => od::od(args, stdin, cwd),
        "seq" => seq::seq(args, stdin, cwd),
        "uname" => uname::uname(args, stdin, cwd),
        "yes" => yes::yes(args, stdin, cwd),
        other => Err(UtilError::usage(format!("unsupported utility `{other}`"))),
    };
    finish(name, result)
}

fn finish(name: &str, result: UtilResult) -> UtilOutput {
    match result {
        Ok(out) => out,
        Err(UtilError::Usage(message)) => UtilOutput::error(2, format!("{name}: {message}")),
        Err(UtilError::Failed(message)) => UtilOutput::error(1, format!("{name}: {message}")),
    }
}

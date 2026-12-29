//! Starting an external CLI: the file its name stands for, its environment, and what a failed
//! start means.
//!
//! On Windows `claude` and `npx` are `.cmd` shims, which std starts only when the name is
//! spelled out with the extension, so [`command`] resolves the program through `PATH` and
//! `PATHEXT` of the environment it will run in. std then runs a `.cmd`/`.bat` through
//! `cmd.exe /d /c` and quotes every argument for it, refusing the ones it cannot
//! ([`spawn_error`]). Elsewhere the program is started as given.

use std::io::{self, ErrorKind};
use std::path::Path;

use tokio::process::Command;

use crate::TransportError;
use crate::env::{sanitize_env, sanitize_env_with_prefixes};

/// A command for `program` with the sanitized environment ([`sanitize_env`]) and nothing
/// else inherited.
pub(crate) fn command(
    program: &Path,
    strip_exact: &[&str],
    forced: &[(&str, &str)],
    extra: &[(String, String)],
) -> Command {
    let env = sanitize_env(std::env::vars_os(), strip_exact, forced, extra);
    build_command(program, env)
}

/// Like [`command`], also stripping inherited env vars matching `strip_prefixes`.
pub(crate) fn command_with_prefixes(
    program: &Path,
    strip_exact: &[&str],
    strip_prefixes: &[&str],
    forced: &[(&str, &str)],
    extra: &[(String, String)],
) -> Command {
    let env = sanitize_env_with_prefixes(
        std::env::vars_os(),
        strip_exact,
        strip_prefixes,
        forced,
        extra,
    );
    build_command(program, env)
}

fn build_command(program: &Path, env: Vec<(std::ffi::OsString, std::ffi::OsString)>) -> Command {
    #[cfg(windows)]
    let program = resolve(program, &env);
    let mut cmd = Command::new(program);
    cmd.env_clear();
    cmd.envs(env);
    cmd
}

/// The file `program` starts on Windows, found in the `PATH` the program will get; the name
/// as given when there is none, so a missing CLI still fails the way it always did.
#[cfg(windows)]
fn resolve(program: &Path, env: &[(std::ffi::OsString, std::ffi::OsString)]) -> std::path::PathBuf {
    let pairs = env.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str()));
    pled_harness_sys::launcher::resolve_in(program, pairs).unwrap_or_else(|| program.to_path_buf())
}

/// The error for `cmd` failing to start, named `label` for the user. Windows refuses to start
/// a `.cmd`/`.bat` whose argument `cmd.exe` cannot be given safely (a newline, a NUL) and std
/// reports that as `InvalidInput`; that gets its own error instead of a bare "invalid input".
pub(crate) fn spawn_error(cmd: &Command, label: &str, source: io::Error) -> TransportError {
    let program = Path::new(cmd.as_std().get_program());
    if cfg!(windows) && is_batch_refusal(program, source.kind()) {
        return TransportError::BatchArguments {
            command: label.to_string(),
            reason: source.to_string(),
        };
    }
    TransportError::Spawn {
        command: label.to_string(),
        source,
    }
}

fn is_batch_refusal(program: &Path, kind: ErrorKind) -> bool {
    kind == ErrorKind::InvalidInput && pled_harness_sys::launcher::is_batch_file(program)
}

/// `path` as an external CLI should be told it: Windows' extended-length `\\?\C:\x` (what
/// `canonicalize` yields) as `C:\x`, which node-based CLIs handle; unchanged elsewhere.
pub(crate) fn cli_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        pled_harness_types::paths::strip_verbatim(text)
    } else {
        text
    }
}

#[cfg(test)]
#[path = "launcher_tests.rs"]
mod launcher_tests;

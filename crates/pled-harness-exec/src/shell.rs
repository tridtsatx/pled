//! The shell a task's command runs in.
//!
//! Commands come from the model, and the model writes POSIX shell: `&&`,
//! `$(…)`, `VAR=x cmd`, `2>&1`. `$SHELL` is the user's login shell, which may
//! be fish, nu or xonsh, a different language that misparses all of that (and
//! fish never execs the last command, so every program becomes a grandchild).
//! So `$SHELL` is used only when its basename names a POSIX-family shell and
//! it can be run (a path to an executable file, or a name found on `PATH`);
//! otherwise `bash` from `PATH`; otherwise `sh`.
//!
//! Resolved once and cached for the life of the process: the daemon's own
//! `SHELL` and `PATH` do not change under it.
//!
//! Windows has no POSIX shell to find: there the `pled` binary registers itself
//! ([`set_shell_worker`]) and a command runs in its embedded bash-compatible shell,
//! `pled shell-worker -c <command>` (`pled-harness-shell`). On Android, real POSIX
//! `bash` (`$SHELL` / `PATH`, e.g. Termux `$PREFIX/bin/bash`) is preferred unless
//! `--embedded-shell` / `PLED_EMBEDDED_SHELL=1` is set; otherwise it falls back to
//! the registered embedded `pled shell-worker`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};

/// Basenames accepted from `$SHELL`.
const POSIX_SHELLS: &[&str] = &["bash", "zsh", "sh", "dash", "ksh", "mksh"];

/// Windows and Android: the executable that carries the `shell-worker` subcommand,
/// registered once by the `pled` binary at start ([`set_shell_worker`]). A process that
/// never registers one (a test binary, an embedder) runs tasks in [`task_shell`].
#[cfg(any(windows, target_os = "android"))]
static SHELL_WORKER: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "android")]
static FORCE_EMBEDDED_SHELL: AtomicBool = AtomicBool::new(false);

/// Windows and Android: makes [`task_command`] able to run commands as
/// `<exe> shell-worker -c <command>`. The first call wins.
#[cfg(any(windows, target_os = "android"))]
pub fn set_shell_worker(exe: PathBuf) {
    let _ = SHELL_WORKER.set(exe);
}

/// Requests using the embedded `shell-worker` on Android even when a real `bash` exists.
/// No-op on other platforms.
pub fn set_force_embedded_shell(force: bool) {
    #[cfg(target_os = "android")]
    FORCE_EMBEDDED_SHELL.store(force, Ordering::SeqCst);
    #[cfg(not(target_os = "android"))]
    let _ = force;
}

#[cfg(target_os = "android")]
fn force_embedded_shell() -> bool {
    FORCE_EMBEDDED_SHELL.load(Ordering::SeqCst)
        || std::env::var_os("PLED_EMBEDDED_SHELL")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

#[cfg(target_os = "android")]
fn android_shell_choice() -> &'static Option<PathBuf> {
    static CHOICE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CHOICE.get_or_init(|| {
        choose_android_shell(
            force_embedded_shell(),
            SHELL_WORKER.get().is_some(),
            std::env::var_os("SHELL").as_deref(),
            runnable,
            || find_on_path(Path::new("bash")),
        )
    })
}

/// Whether [`task_command`] runs commands in the embedded shell (`shell-worker`).
pub fn uses_shell_worker() -> bool {
    #[cfg(windows)]
    {
        SHELL_WORKER.get().is_some()
    }
    #[cfg(target_os = "android")]
    {
        SHELL_WORKER.get().is_some() && android_shell_choice().is_none()
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        false
    }
}

/// A task's command as the process to start: `<shell> -c <command>` with [`task_shell`], or
/// on Windows / Android (when selected), `<worker> shell-worker -c <command>`.
pub fn task_command(command: &str) -> tokio::process::Command {
    tokio::process::Command::from(task_std_command(command))
}

/// [`task_command`] as a blocking process, for a command that takes the terminal over.
pub fn task_std_command(command: &str) -> std::process::Command {
    #[cfg(windows)]
    if let Some(worker) = SHELL_WORKER.get() {
        let mut cmd = std::process::Command::new(worker);
        cmd.args(["shell-worker", "-c"]).arg(command);
        return cmd;
    }
    #[cfg(target_os = "android")]
    if let Some(worker) = SHELL_WORKER.get()
        && android_shell_choice().is_none()
    {
        let mut cmd = std::process::Command::new(worker);
        cmd.args(["shell-worker", "-c"]).arg(command);
        return cmd;
    }
    let mut cmd = std::process::Command::new(task_shell());
    cmd.arg("-c").arg(command);
    cmd
}

/// The shell every task runs as `<shell> -c <command>`.
pub fn task_shell() -> &'static Path {
    #[cfg(target_os = "android")]
    if let Some(shell) = android_shell_choice().as_deref() {
        return shell;
    }
    static SHELL: OnceLock<PathBuf> = OnceLock::new();
    SHELL.get_or_init(|| {
        choose(std::env::var_os("SHELL").as_deref(), runnable, || {
            find_on_path(Path::new("bash"))
        })
    })
}

/// Android shell policy: prefer real POSIX `bash` unless forced to embedded or absent;
/// returns `None` when the embedded `shell-worker` should be used.
#[cfg(any(target_os = "android", test))]
fn choose_android_shell(
    force_embedded: bool,
    has_worker: bool,
    shell: Option<&OsStr>,
    runnable: impl Fn(&Path) -> bool,
    bash: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if force_embedded && has_worker {
        return None;
    }
    if let Some(shell) = shell.map(Path::new)
        && shell.file_name().and_then(OsStr::to_str) == Some("bash")
        && runnable(shell)
    {
        return Some(shell.to_path_buf());
    }
    if let Some(bash) = bash() {
        return Some(bash);
    }
    if has_worker {
        return None;
    }
    Some(PathBuf::from("sh"))
}

/// `$SHELL` when POSIX-family and runnable, else what `bash` resolves to,
/// else `sh`.
fn choose(
    shell: Option<&OsStr>,
    runnable: impl Fn(&Path) -> bool,
    bash: impl FnOnce() -> Option<PathBuf>,
) -> PathBuf {
    match shell.map(Path::new) {
        Some(shell) if is_posix(shell) && runnable(shell) => shell.to_path_buf(),
        Some(_) | None => bash().unwrap_or_else(|| PathBuf::from("sh")),
    }
}

/// As exec resolves it: a name with a slash is a path to an executable file,
/// a bare name is looked up on `PATH`.
fn runnable(shell: &Path) -> bool {
    if shell.as_os_str().as_encoded_bytes().contains(&b'/') {
        is_executable(shell)
    } else {
        find_on_path(shell).is_some()
    }
}

fn is_posix(shell: &Path) -> bool {
    shell
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| POSIX_SHELLS.contains(&name))
}

fn find_on_path(name: &Path) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod shell_tests;

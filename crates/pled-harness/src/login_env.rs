//! The user's environment for a Pled Harness started without a terminal.
//!
//! On macOS, launchd hands a process opened from the Dock, Finder, Launchpad or Spotlight
//! `PATH=/usr/bin:/bin:/usr/sbin:/sbin` and none of the user's profile (no Homebrew, no
//! `~/.cargo/bin`, ...). The daemon inherits it, so every bash command the agent runs would
//! miss the user's tools. At start-up, before anything else, Pled Harness runs the user's
//! shell as `-l -i -c '<env -0>'` and applies the result to its own environment: the GUI,
//! the daemon it spawns and the daemon's children all see the profile. Same idea as Zed.
//! Only on macOS and only without a terminal (a terminal already carries the profile).
//!
//! Windows has no login shell: the user and machine environment lives in the registry
//! (`HKCU\Environment` and the machine's `Session Manager\Environment`). A daemon started
//! from an old console keeps that console's environment forever, so it would never see a
//! tool installed afterwards. Without a terminal, start-up reads both keys, expands
//! `REG_EXPAND_SZ` values, merges `Path` as a new process would get it (machine entries,
//! then the user's) and applies the result.
//!
//! Any failure keeps the inherited environment: a warning in the log, never an error,
//! never a hang longer than [`TIMEOUT`].

use std::ffi::{OsStr, OsString};
use std::io::IsTerminal;
use std::sync::OnceLock;

/// Set once the environment was applied; children (the daemon `serve --detach` spawns,
/// which still has no terminal) see it and do not load again.
const LOADED_MARKER: &str = "PLED_LOGIN_ENV";

type Vars = Vec<(OsString, OsString)>;

/// What start-up did, kept to be written to the log once the logger exists.
static OUTCOME: OnceLock<(log::Level, String)> = OnceLock::new();

/// Import the user's environment into this process when this start needs it.
///
/// Must run first thing in `main`, before the panic hook, the tokio runtime or any other
/// thread: `std::env::set_var` is unsafe because it races with concurrent readers of the
/// environment, and while this is the only thread there are none.
#[cfg(unix)]
pub fn apply_at_startup() {
    let term = std::env::var_os("TERM");
    if !should_load(
        cfg!(target_os = "macos"),
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        term.as_deref(),
        std::env::var_os(LOADED_MARKER).is_some(),
        std::os::unix::process::parent_id() == 1,
    ) {
        return;
    }
    let shell = pick_shell(std::env::var_os("SHELL"), passwd_shell());
    let cwd = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_dir())
        .unwrap_or_else(|| PathBuf::from("/"));
    let outcome = match load_from(&shell, &cwd, TIMEOUT) {
        Ok(vars) => {
            let vars = select_importable(vars, |name| std::env::var_os(name).is_some());
            let imported = vars.len();
            // SAFETY: this runs first in `main`; the process is single-threaded here (no
            // runtime, no logger, no panic hook, no worker threads) so nothing reads the
            // environment concurrently. The probe shell is a child that has already exited.
            unsafe {
                for (name, value) in vars {
                    std::env::set_var(name, value);
                }
                std::env::set_var(LOADED_MARKER, "1");
            }
            let path = std::env::var("PATH").unwrap_or_default();
            (
                log::Level::Info,
                format!(
                    "login environment imported from {}: {imported} variables, PATH={path}",
                    shell.display()
                ),
            )
        }
        Err(error) => (
            log::Level::Warn,
            format!(
                "login environment from {} skipped, keeping the launch environment: {error:#}",
                shell.display()
            ),
        ),
    };
    let _ = OUTCOME.set(outcome);
}

/// Windows: read the machine and user environment from the registry and apply it.
#[cfg(windows)]
pub fn apply_at_startup() {
    let term = std::env::var_os("TERM");
    if !should_load_windows(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        term.as_deref(),
        std::env::var_os(LOADED_MARKER).is_some(),
    ) {
        return;
    }
    let outcome = match registry::read() {
        Ok((system, user)) => {
            let vars = keep_explicit_overrides(merge_registry_env(system, user), |name| {
                std::env::var_os(name).is_some()
            });
            let imported = vars.len();
            // SAFETY: this runs first in `main`, on the only thread.
            unsafe {
                for (name, value) in vars {
                    std::env::set_var(name, value);
                }
                std::env::set_var(LOADED_MARKER, "1");
            }
            let path = std::env::var("PATH").unwrap_or_default();
            (
                log::Level::Info,
                format!(
                    "environment imported from the registry: {imported} variables, PATH={path}"
                ),
            )
        }
        Err(error) => (
            log::Level::Warn,
            format!("registry environment skipped, keeping the inherited one: {error}"),
        ),
    };
    let _ = OUTCOME.set(outcome);
}

/// Other platforms have neither a login shell nor a registry environment.
#[cfg(not(any(unix, windows)))]
pub fn apply_at_startup() {}

/// Write what [`apply_at_startup`] did to the log; call right after the logger is installed.
pub fn log_outcome() {
    if let Some((level, message)) = OUTCOME.get() {
        log::log!(*level, "{message}");
    }
}

/// Whether this start needs the registry environment: Windows, no terminal on stdin or
/// stdout, no `TERM` (a terminal sets it) and not already done by a parent Pled Harness.
///
/// Pure so the rule is tested everywhere; only [`apply_at_startup`] calls it on Windows.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn should_load_windows(
    stdin_tty: bool,
    stdout_tty: bool,
    term: Option<&OsStr>,
    already_loaded: bool,
) -> bool {
    !stdin_tty && !stdout_tty && term.is_none_or(OsStr::is_empty) && !already_loaded
}

/// Merge the machine environment with the user's the way Windows builds a new process's
/// environment: names compare case-insensitively and the user's value wins, except
/// `Path`, which is the machine's entries followed by the user's.
///
/// The machine's `USERNAME` is the account the services run as (`SYSTEM`), not the person
/// at the console; it is dropped so the logon's own name survives.
///
/// Pure: the registry reading is Windows-only, this rule is tested everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn merge_registry_env(system: Vars, user: Vars) -> Vars {
    let mut merged: Vars = Vec::new();
    for (name, value) in system {
        if name.eq_ignore_ascii_case("USERNAME") {
            continue;
        }
        match position(&merged, &name) {
            Some(i) => merged[i].1 = value,
            None => merged.push((name, value)),
        }
    }
    for (name, value) in user {
        match position(&merged, &name) {
            // Windows appends the user's Path to the machine's, so a tool installed
            // for one user is found after the system ones, as in a fresh console.
            Some(i) if name.eq_ignore_ascii_case("PATH") => {
                merged[i].1 = join_path(&merged[i].1, &value);
            }
            Some(i) => merged[i].1 = value,
            None => merged.push((name, value)),
        }
    }
    merged
}

/// Drop `PLED_*` variables that are already set: an explicit override given to this process
/// wins over the registry, as it does over the login shell's profile on macOS.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keep_explicit_overrides(vars: Vars, is_set: impl Fn(&OsStr) -> bool) -> Vars {
    vars.into_iter()
        .filter(|(name, _)| {
            let pled = name
                .to_str()
                .and_then(|n| n.get(..5))
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("PLED_"));
            !(pled && is_set(name))
        })
        .collect()
}

fn position(vars: &Vars, name: &OsStr) -> Option<usize> {
    vars.iter()
        .position(|(key, _)| key.eq_ignore_ascii_case(name))
}

fn join_path(system: &OsStr, user: &OsStr) -> OsString {
    let mut out = OsString::from(system);
    if !system.is_empty() {
        out.push(";");
    }
    out.push(user);
    out
}

// ─── Windows: the registry ─────────────────────────────────────────────────────

#[cfg(windows)]
mod registry {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RegType};

    use super::Vars;

    /// The machine-wide environment a service session starts from.
    const MACHINE: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    /// The per-user environment, what `setx` and the installer's PATH change write.
    const USER: &str = "Environment";

    /// The machine and user environment as the registry holds them, `REG_EXPAND_SZ`
    /// values already expanded.
    pub(super) fn read() -> std::io::Result<(Vars, Vars)> {
        Ok((
            read_key(HKEY_LOCAL_MACHINE, MACHINE)?,
            read_key(HKEY_CURRENT_USER, USER)?,
        ))
    }

    fn read_key(root: winreg::HKEY, path: &str) -> std::io::Result<Vars> {
        let key = RegKey::predef(root).open_subkey(path)?;
        let mut vars = Vars::new();
        for value in key.enum_values() {
            let (name, value) = value?;
            // Only strings are environment variables; a number or a blob is not.
            if !matches!(value.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ) {
                continue;
            }
            let raw = OsString::from_wide(&utf16(&value.bytes));
            let text = if value.vtype == RegType::REG_EXPAND_SZ {
                expand(&raw)
            } else {
                raw
            };
            vars.push((OsString::from(name), text));
        }
        Ok(vars)
    }

    /// The UTF-16 code units of a registry value, without its trailing NUL.
    fn utf16(bytes: &[u8]) -> Vec<u16> {
        let mut units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        while units.last() == Some(&0) {
            units.pop();
        }
        units
    }

    /// `%NAME%` references resolved as Windows does, against the process's environment
    /// (`%SystemRoot%`, `%USERPROFILE%`, ...); an unknown name is left as written.
    fn expand(value: &OsStr) -> OsString {
        let source: Vec<u16> = value.encode_wide().chain(std::iter::once(0)).collect();
        // SAFETY: `source` is NUL-terminated and outlives both calls; a null output
        // buffer only asks for the required length.
        let needed = unsafe {
            windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW(
                source.as_ptr(),
                std::ptr::null_mut(),
                0,
            )
        };
        if needed == 0 {
            return value.to_os_string();
        }
        let mut out = vec![0u16; needed as usize];
        // SAFETY: `out` has the length the previous call asked for.
        let written = unsafe {
            windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW(
                source.as_ptr(),
                out.as_mut_ptr(),
                needed,
            )
        };
        if written == 0 || written > needed {
            return value.to_os_string();
        }
        // `written` counts the terminating NUL.
        out.truncate(written.saturating_sub(1) as usize);
        OsString::from_wide(&out)
    }
}

// ─── macOS / Unix: the login shell ─────────────────────────────────────────────

#[cfg(unix)]
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use anyhow::{Context, bail};

/// How long the shell may take (rc files can be slow) before it is killed and skipped.
#[cfg(unix)]
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// Printed by the probe before `env -0`, so whatever the rc files print to stdout (a banner,
/// `neofetch`) is dropped instead of gluing itself to the first variable.
#[cfg(unix)]
const SENTINEL: &[u8] = b"\0__PLED_ENV__\0";

/// Single quotes keep this literal in sh, bash, zsh and fish alike.
#[cfg(unix)]
const PROBE: &str = r"/usr/bin/printf '\0__PLED_ENV__\0'; /usr/bin/env -0";

/// Variables describing the process, its terminal or its launch rather than the user's
/// profile: the shell's values would be wrong for Pled Harness.
#[cfg(unix)]
const NEVER_IMPORTED: &[&str] = &[
    "PWD",
    "OLDPWD",
    "SHLVL",
    "_",
    "TERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "TERM_SESSION_ID",
    "COLUMNS",
    "LINES",
    "XPC_FLAGS",
    "XPC_SERVICE_NAME",
    "LaunchInstanceID",
    "SECURITYSESSIONID",
    LOADED_MARKER,
];

/// Whether this start needs the login environment: macOS, no terminal on stdin or stdout, no
/// `TERM` (a terminal sets it; launchd does not) and not already done by a parent Pled Harness.
///
/// Independent of the GUI/TUI choice (`has_graphical_display`): a start from a terminal never
/// loads, a start without one always does, whichever front end follows.
#[cfg(unix)]
pub fn should_load(
    macos: bool,
    stdin_tty: bool,
    stdout_tty: bool,
    term: Option<&OsStr>,
    already_loaded: bool,
    parent_is_launchd: bool,
) -> bool {
    // launchd (pid 1) is the parent of an app opened from the Dock, Finder, Launchpad or
    // Spotlight; `ssh mac pled run …` or a pipe has a shell or sshd as parent and already
    // carries an environment it chose, so it never pays for a login shell.
    macos
        && parent_is_launchd
        && !stdin_tty
        && !stdout_tty
        && term.is_none_or(OsStr::is_empty)
        && !already_loaded
}

/// `$SHELL`, else the account's shell, else `/bin/zsh`; only absolute paths count.
#[cfg(unix)]
pub fn pick_shell(env_shell: Option<OsString>, passwd_shell: Option<PathBuf>) -> PathBuf {
    env_shell
        .map(PathBuf::from)
        .into_iter()
        .chain(passwd_shell)
        .find(|shell| shell.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"))
}

/// The account's login shell from the user database (what `dscl` reports on macOS).
#[cfg(unix)]
fn passwd_shell() -> Option<PathBuf> {
    // SAFETY: `getpwuid` returns a pointer into static storage; it is read right here, on the
    // only thread, before anything else can call into the user database.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr((*entry).pw_shell);
        Some(PathBuf::from(OsStr::from_bytes(shell.to_bytes())))
    }
}

/// Run `shell -l -i -c <probe>` from `cwd` and parse the environment it printed.
///
/// stdin is `/dev/null`, stderr is discarded, stdout goes to an anonymous file (a pipe would
/// stall a big environment until the deadline, and a daemon an rc file leaves behind could keep
/// it open forever). After `timeout` the shell's whole process group is killed.
#[cfg(unix)]
pub fn load_from(shell: &Path, cwd: &Path, timeout: Duration) -> anyhow::Result<Vars> {
    let mut out = tempfile::tempfile().context("cannot create a scratch file")?;
    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c", PROBE])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(out.try_clone().context("cannot share the scratch file")?)
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .with_context(|| format!("cannot start {}", shell.display()))?;
    let deadline = Instant::now() + timeout;
    while child.try_wait().context("waiting for the shell")?.is_none() {
        if Instant::now() >= deadline {
            // SAFETY: plain syscall; the child leads its own group (`process_group(0)`), so
            // `-pid` reaches the shell and everything it started, nothing of ours.
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = child.wait();
            bail!("the shell did not finish within {}s", timeout.as_secs_f32());
        }
        // ponytail: start-up only and bounded by `timeout`; a wait thread if this ever matters.
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut bytes = Vec::new();
    out.seek(SeekFrom::Start(0))
        .and_then(|_| out.read_to_end(&mut bytes))
        .context("cannot read the shell's output")?;
    parse_env_output(&bytes).context("the shell printed no environment")
}

/// Parse what the probe printed: the sentinel, then NUL-terminated `NAME=value` entries.
/// Values may hold newlines and `=`. `None` when the sentinel is missing.
#[cfg(unix)]
pub fn parse_env_output(output: &[u8]) -> Option<Vars> {
    let start = output
        .windows(SENTINEL.len())
        .rposition(|w| w == SENTINEL)?
        + SENTINEL.len();
    let vars = output[start..]
        .split(|&b| b == 0)
        .filter_map(|entry| {
            let eq = entry.iter().position(|&b| b == b'=')?;
            (eq > 0).then(|| {
                (
                    OsString::from_vec(entry[..eq].to_vec()),
                    OsString::from_vec(entry[eq + 1..].to_vec()),
                )
            })
        })
        .collect();
    Some(vars)
}

/// Keep what is worth importing: drop [`NEVER_IMPORTED`] (and `__CF*` Core Foundation launch
/// state), non-UTF-8 names, and `PLED_*` that is already set (an explicit override wins over
/// the profile). `is_set` answers for the current process.
#[cfg(unix)]
pub fn select_importable(vars: Vars, is_set: impl Fn(&str) -> bool) -> Vars {
    vars.into_iter()
        .filter(|(name, _)| {
            let Some(name) = name.to_str() else {
                return false;
            };
            !NEVER_IMPORTED.contains(&name)
                && !name.starts_with("__CF")
                && !(name.starts_with("PLED_") && is_set(name))
        })
        .collect()
}

#[cfg(all(test, unix))]
#[path = "login_env_tests.rs"]
mod login_env_tests;

#[cfg(test)]
#[path = "login_env_merge_tests.rs"]
mod login_env_merge_tests;

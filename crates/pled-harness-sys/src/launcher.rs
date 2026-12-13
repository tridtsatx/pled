//! Which file a program name starts, the way Windows' own shell finds it.
//!
//! `CreateProcess`, and so std, appends only `.exe` to a bare name. What a package manager
//! installs (`npx`, an npm-installed `claude`) is a `.cmd` shim beside a shell script of the
//! same name, and only the shim can run. [`resolve`] walks `PATH` the way `cmd.exe` does,
//! directory by directory and, in each, the `PATHEXT` extensions in their order. Everything it
//! returns can be handed to `Command::new`: std starts a `.cmd`/`.bat` through `cmd.exe /d /c`
//! and refuses an argument it cannot quote for it ([`is_batch_file`] tells the two apart, so
//! that refusal can be reported as what it is).
//!
//! The search takes `PATH` and `PATHEXT` as values, the environment the program will run in
//! rather than this process's, and is the same on every OS so it is tested everywhere. Only a
//! Windows caller has a use for it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// `PATHEXT` of a Windows that sets none.
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// The extensions `CreateProcess` can start, lowercase: `.exe` and `.com` themselves,
/// `.bat` and `.cmd` through `cmd.exe`. The rest of `PATHEXT` (`.vbs`, `.js`, `.msc`) needs a
/// host program and is not a program for `Command`.
const STARTABLE: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// Whether `path` is a `.cmd`/`.bat` file, which std runs through `cmd.exe`.
pub fn is_batch_file(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

/// The file `program` starts, looked up in `path` (a `PATH` value) with the extensions of
/// `pathext` (a `PATHEXT` value; `None` is Windows' default). `None` when there is no such file.
///
/// - A bare name is searched in every `path` directory. The current directory is not searched:
///   neither std nor this code runs what a project directory happens to contain.
/// - A name with a directory part is looked up only there, `path` ignored.
/// - A name that already ends in a startable extension (`agy.cmd`) is tried as written first;
///   then each `pathext` extension is appended (`python3.11` → `python3.11.exe`).
/// - A file with no extension never matches: it is the shell script beside the shim.
pub fn resolve(program: &Path, path: Option<&OsStr>, pathext: Option<&OsStr>) -> Option<PathBuf> {
    resolve_with(program, path, pathext, Path::is_file)
}

/// [`resolve`] with the file test given, so a search can run against data.
pub fn resolve_with(
    program: &Path,
    path: Option<&OsStr>,
    pathext: Option<&OsStr>,
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let name = program.file_name()?;
    let dirs: Vec<PathBuf> = match program.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => vec![dir.to_path_buf()],
        _ => std::env::split_paths(path?)
            .filter(|dir| !dir.as_os_str().is_empty())
            .collect(),
    };
    let extensions = startable_extensions(pathext);
    let written = Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| STARTABLE.iter().any(|s| s.eq_ignore_ascii_case(ext)));
    for dir in dirs {
        if written {
            let candidate = dir.join(name);
            if is_file(&candidate) {
                return Some(candidate);
            }
        }
        for extension in &extensions {
            let mut file = OsString::from(name);
            file.push(".");
            file.push(extension);
            let candidate = dir.join(file);
            if is_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// [`resolve`] in the environment `env` describes: its `PATH` and `PATHEXT`, names compared
/// as Windows does (case-insensitively), the last entry of a name winning.
pub fn resolve_in<'a>(
    program: &Path,
    env: impl IntoIterator<Item = (&'a OsStr, &'a OsStr)>,
) -> Option<PathBuf> {
    let (mut path, mut pathext) = (None, None);
    for (name, value) in env {
        if name.eq_ignore_ascii_case("PATH") {
            path = Some(value);
        } else if name.eq_ignore_ascii_case("PATHEXT") {
            pathext = Some(value);
        }
    }
    resolve(program, path, pathext)
}

/// The startable extensions of `pathext`, lowercase, without the dot, in its order.
fn startable_extensions(pathext: Option<&OsStr>) -> Vec<String> {
    let pathext = pathext
        .map(OsStr::to_string_lossy)
        .unwrap_or_else(|| DEFAULT_PATHEXT.into());
    let mut found: Vec<String> = Vec::new();
    for entry in pathext.split(';') {
        let extension = entry.trim().trim_start_matches('.').to_ascii_lowercase();
        if STARTABLE.contains(&extension.as_str()) && !found.contains(&extension) {
            found.push(extension);
        }
    }
    found
}

#[cfg(test)]
#[path = "launcher_tests.rs"]
mod launcher_tests;

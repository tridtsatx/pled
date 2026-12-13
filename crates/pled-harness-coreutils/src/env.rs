//! Environment utilities: `pwd`, `env`, `printenv`, `which`.

use std::path::Path;

use crate::args::{Flag, parse, sw, val};
use crate::io::resolve;
use crate::platform::display;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "env_tests.rs"]
mod env_tests;

// ------------------------------------------------------------------ pwd

/// `pwd [-P]` (`-P` resolves symlinks; both forms print forward slashes).
pub fn pwd(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("P", 'P', "physical"), sw("L", 'L', "logical")];
    let p = parse(args, SPEC, false)?;
    let absolute = if cwd.is_absolute() {
        cwd.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| UtilError::failed(format!("{e}")))?
            .join(cwd)
    };
    let base: std::path::PathBuf = absolute
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect();
    let path = if p.has("P") {
        base.canonicalize()
            .map_err(|e| UtilError::failed(format!("{e}")))?
    } else {
        base
    };
    Ok(UtilOutput::ok(format!("{}\n", display(&path))))
}

// ------------------------------------------------------------ env / printenv

/// `printenv [NAME...]`
pub fn printenv(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    let p = parse(args, &[], false)?;
    let mut out = String::new();
    if p.operands.is_empty() {
        let mut vars: Vec<(String, String)> = crate::environ::vars();
        vars.sort();
        for (name, value) in vars {
            out.push_str(&format!("{name}={value}\n"));
        }
        return Ok(UtilOutput::ok(out));
    }
    let mut missing = false;
    for name in &p.operands {
        match crate::environ::var(name) {
            Some(value) => out.push_str(&format!("{value}\n")),
            None => missing = true,
        }
    }
    Ok(UtilOutput::with_code(out, if missing { 1 } else { 0 }))
}

/// `env [-i] [-u NAME] [NAME=VALUE...] [COMMAND [ARG...]]`
///
/// `COMMAND` must be a utility of this crate (the shell dispatches builtins itself); it sees
/// the changed environment through [`crate::with_env`].
pub fn env(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("i", 'i', "ignore-environment"), val("u", 'u', "unset")];
    let p = parse(args, SPEC, false)?;
    let mut vars: Vec<(String, String)> = if p.has("i") {
        Vec::new()
    } else {
        crate::environ::vars()
    };
    for name in p.all("u") {
        vars.retain(|(n, _)| n != name);
    }
    let mut rest = p.operands.iter();
    let mut assignments: Vec<(String, String)> = Vec::new();
    let mut command: Option<&String> = None;
    for operand in rest.by_ref() {
        if let Some((name, value)) = operand.split_once('=') {
            assignments.push((name.to_string(), value.to_string()));
        } else {
            command = Some(operand);
            break;
        }
    }
    for (name, value) in &assignments {
        vars.retain(|(n, _)| n != name);
        vars.push((name.clone(), value.clone()));
    }
    let Some(command) = command else {
        let mut out = String::new();
        for (name, value) in &vars {
            out.push_str(&format!("{name}={value}\n"));
        }
        return Ok(UtilOutput::ok(out));
    };
    if !crate::is_supported(command) {
        return Err(UtilError::usage(format!(
            "unsupported command `{command}` (only this crate's utilities run without a process)"
        )));
    }
    let rest_args: Vec<String> = rest.cloned().collect();
    Ok(crate::environ::with_env(vars, || {
        crate::run(command, &rest_args, stdin, cwd)
    }))
}

// ----------------------------------------------------------------- which

pub(crate) fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_file() && std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.is_file()
    }
}

fn which_in(name: &str, path_var: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    let path_var = path_var?;
    let exts: Vec<String> = if cfg!(windows) {
        let mut exts = vec![String::new()];
        if let Some(pathext) = crate::environ::var("PATHEXT") {
            for ext in pathext.split(';') {
                if !ext.is_empty() {
                    exts.push(ext.to_lowercase());
                }
            }
        }
        exts
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// `which [-a] NAME...`: search `PATH` for an executable.
pub fn which(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("a", 'a', "all")];
    let p = parse(args, SPEC, false)?;
    if p.operands.is_empty() {
        return Err(UtilError::usage("missing operand"));
    }
    let path_var = crate::environ::var("PATH").map(std::ffi::OsString::from);
    let mut out = String::new();
    let mut missing = false;
    for name in &p.operands {
        if name.contains(['/', '\\']) {
            let path = resolve(cwd, name);
            if is_executable(&path) {
                out.push_str(&format!("{}\n", display(&path)));
            } else {
                missing = true;
            }
            continue;
        }
        match which_in(name, path_var.clone()) {
            Some(found) => out.push_str(&format!("{}\n", display(&found))),
            None => missing = true,
        }
    }
    Ok(UtilOutput::with_code(out, if missing { 1 } else { 0 }))
}

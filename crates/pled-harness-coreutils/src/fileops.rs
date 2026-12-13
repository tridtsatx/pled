//! File-changing utilities: `mkdir`, `cp`, `mv`, `rm`, `tee`.
//!
//! These are only reachable through [`crate::run`] (the shell wiring); the read-only
//! `util` tool offers only [`crate::READ_ONLY_UTILS`]. Symlink handling matches the POSIX
//! defaults: `cp` follows a source link (`fs::copy` semantics), `rm` and `mv` act on the
//! link itself, and `find -type l` / `ls -l` show it as a link.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::args::{Flag, parse, sw};
use crate::io::{io_error, resolve};
use crate::platform::display;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "fileops_tests.rs"]
mod fileops_tests;

const MAX_COPY_ENTRIES: usize = 200_000;

// ---------------------------------------------------------------- mkdir

/// `mkdir [-p] [-v] DIR...`
pub fn mkdir(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("p", 'p', "parents"), sw("v", 'v', "verbose")];
    let p = parse(args, SPEC, false)?;
    if p.operands.is_empty() {
        return Err(UtilError::usage("missing operand"));
    }
    let mut out = String::new();
    for name in &p.operands {
        let path = resolve(cwd, name);
        if p.has("p") {
            // create_dir_all accepts an existing directory; a file in the way still errors.
            fs::create_dir_all(&path).map_err(|e| io_error(name, &e))?;
        } else {
            fs::create_dir(&path).map_err(|e| io_error(name, &e))?;
        }
        if p.has("v") {
            out.push_str(&format!("mkdir: created directory '{}'\n", display(&path)));
        }
    }
    Ok(UtilOutput::ok(out))
}

// ------------------------------------------------------------------- rm

pub(crate) fn remove(path: &Path, recursive: bool, force: bool) -> Result<bool, std::io::Error> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if force && e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    // `rm -f` removes read-only files. Unix unlinks a 0444 file as it is (the directory's
    // mode decides); Windows refuses until the read-only attribute is cleared.
    #[cfg(windows)]
    if force && meta.permissions().readonly() {
        let mut perms = meta.permissions();
        #[allow(
            clippy::permissions_set_readonly_false,
            reason = "Windows: clears only the read-only attribute"
        )]
        perms.set_readonly(false);
        fs::set_permissions(path, perms)?;
    }
    if meta.is_dir() {
        if !recursive {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Is a directory",
            ));
        }
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(true)
}

/// `rm [-f] [-r|-R] [-d] [-v] FILE...`
pub fn rm(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("f", 'f', "force"),
        sw("r", 'r', "recursive"),
        sw("R", 'R', "recursive"),
        sw("d", 'd', "dir"),
        sw("v", 'v', "verbose"),
    ];
    let p = parse(args, SPEC, false)?;
    let force = p.has("f");
    let recursive = p.has("r") || p.has("d");
    if p.operands.is_empty() {
        if force {
            return Ok(UtilOutput::ok(""));
        }
        return Err(UtilError::usage("missing operand"));
    }
    let mut out = String::new();
    let mut errors = Vec::new();
    for name in &p.operands {
        // Refuse the roots: `rm -rf /` (or a drive) is never what anyone means.
        let path = resolve(cwd, name);
        if path.parent().is_none() {
            errors.push(format!("{name}: refusing to remove a file system root"));
            continue;
        }
        match remove(&path, recursive, force) {
            Ok(true) => {
                if p.has("v") {
                    out.push_str(&format!("removed '{}'\n", display(&path)));
                }
            }
            Ok(false) => {}
            Err(e) => errors.push(format!("{name}: {}", io_error(name, &e))),
        }
    }
    if errors.is_empty() {
        Ok(UtilOutput::ok(out))
    } else {
        Err(UtilError::failed(errors.join("\n")))
    }
}

// ------------------------------------------------------------------- cp

fn copy_file(
    from: &Path,
    to: &Path,
    force: bool,
    verbose: bool,
    out: &mut String,
) -> Result<(), String> {
    if !force && to.exists() {
        return Err(format!("{}: File exists", display(to)));
    }
    if let (Ok(a), Ok(b)) = (from.canonicalize(), to.canonicalize())
        && crate::platform::same_file(&a, &b)
    {
        return Err(format!(
            "{} and {} are the same file",
            display(from),
            display(to)
        ));
    }
    fs::copy(from, to).map_err(|e| format!("{}: {e}", display(from)))?;
    if verbose {
        out.push_str(&format!("'{}' -> '{}'\n", display(from), display(to)));
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path, force: bool, budget: &mut usize) -> Result<(), String> {
    if *budget == 0 {
        return Err("too many entries".to_string());
    }
    *budget -= 1;
    let meta = fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", display(from)))?;
    if meta.is_dir() {
        if to.exists() && !to.is_dir() {
            return Err(format!("{}: Not a directory", display(to)));
        }
        fs::create_dir_all(to).map_err(|e| format!("{}: {e}", display(to)))?;
        let mut names: Vec<String> = fs::read_dir(from)
            .map_err(|e| format!("{}: {e}", display(from)))?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        crate::platform::sort_names(&mut names);
        for name in names {
            copy_tree(&from.join(&name), &to.join(&name), force, budget)?;
        }
    } else {
        copy_file(from, to, force, false, &mut String::new())?;
    }
    Ok(())
}

/// `cp [-r|-R] [-f] [-v] SRC... DEST`
pub fn cp(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("r", 'r', "recursive"),
        sw("R", 'R', "recursive"),
        sw("f", 'f', "force"),
        sw("v", 'v', "verbose"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() < 2 {
        return Err(UtilError::usage("expected SRC... DEST"));
    }
    let (sources, dest) = p.operands.split_at(p.operands.len() - 1);
    let dest_path = resolve(cwd, &dest[0]);
    let recursive = p.has("r");
    let force = p.has("f");
    let verbose = p.has("v");
    if sources.len() > 1 && !dest_path.is_dir() {
        return Err(UtilError::failed(format!(
            "{}: target is not a directory",
            display(&dest_path)
        )));
    }
    let mut out = String::new();
    let mut budget = MAX_COPY_ENTRIES;
    for source in sources {
        let from = resolve(cwd, source);
        let meta = fs::symlink_metadata(&from).map_err(|e| io_error(source, &e))?;
        if meta.is_dir() && !recursive {
            return Err(UtilError::failed(format!(
                "{source}: omitting directory (use -r)"
            )));
        }
        let to = if dest_path.is_dir() {
            match from.file_name() {
                Some(name) => dest_path.join(name),
                None => dest_path.clone(),
            }
        } else {
            dest_path.clone()
        };
        if meta.is_dir() {
            copy_tree(&from, &to, force, &mut budget).map_err(UtilError::failed)?;
        } else {
            copy_file(&from, &to, force, verbose, &mut out).map_err(UtilError::failed)?;
        }
    }
    Ok(UtilOutput::ok(out))
}

// ------------------------------------------------------------------- mv

fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Across file systems rename fails: copy then delete.
            if e.kind() == std::io::ErrorKind::CrossesDevices || (e.raw_os_error() == Some(18)) {
                copy_then_remove(from, to)
            } else {
                Err(e)
            }
        }
    }
}

fn copy_then_remove(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        let mut budget = MAX_COPY_ENTRIES;
        copy_tree(from, to, true, &mut budget).map_err(std::io::Error::other)?;
        fs::remove_dir_all(from)
    } else {
        fs::copy(from, to)?;
        fs::remove_file(from)
    }
}

/// `mv [-f] [-v] SRC... DEST`
pub fn mv(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("f", 'f', "force"), sw("v", 'v', "verbose")];
    let p = parse(args, SPEC, false)?;
    if p.operands.len() < 2 {
        return Err(UtilError::usage("expected SRC... DEST"));
    }
    let (sources, dest) = p.operands.split_at(p.operands.len() - 1);
    let dest_path = resolve(cwd, &dest[0]);
    let force = p.has("f");
    let verbose = p.has("v");
    if sources.len() > 1 && !dest_path.is_dir() {
        return Err(UtilError::failed(format!(
            "{}: target is not a directory",
            display(&dest_path)
        )));
    }
    let mut out = String::new();
    for source in sources {
        let from = resolve(cwd, source);
        fs::symlink_metadata(&from).map_err(|e| io_error(source, &e))?;
        let to = if dest_path.is_dir() {
            match from.file_name() {
                Some(name) => dest_path.join(name),
                None => dest_path.clone(),
            }
        } else {
            dest_path.clone()
        };
        if !force && to.exists() {
            return Err(UtilError::failed(format!(
                "{}: Destination exists (use -f)",
                display(&to)
            )));
        }
        if force && to.exists() {
            let meta = fs::symlink_metadata(&to).map_err(|e| io_error(&dest[0], &e))?;
            if meta.is_dir() {
                fs::remove_dir_all(&to).map_err(|e| io_error(&dest[0], &e))?;
            } else {
                fs::remove_file(&to).map_err(|e| io_error(&dest[0], &e))?;
            }
        }
        move_path(&from, &to).map_err(|e| io_error(source, &e))?;
        if verbose {
            out.push_str(&format!(
                "renamed '{}' -> '{}'\n",
                display(&from),
                display(&to)
            ));
        }
    }
    Ok(UtilOutput::ok(out))
}

// ------------------------------------------------------------------ tee

/// `tee [-a] [FILE...]`
pub fn tee(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[sw("a", 'a', "append")];
    let p = parse(args, SPEC, false)?;
    let Some(data) = stdin else {
        return Err(UtilError::usage("tee reads piped input only"));
    };
    let mut errors = Vec::new();
    for name in &p.operands {
        // A file the caller has open for this name (a shell's `/dev/fd/N`, `>(cmd)`).
        let written = crate::open_files::with_open(name, |file| {
            file.write_all(data).and_then(|()| file.flush())
        });
        if let Some(written) = written {
            if let Err(e) = written {
                errors.push(format!("{name}: {e}"));
            }
            continue;
        }
        let path = resolve(cwd, name);
        let opened = if p.has("a") {
            fs::OpenOptions::new().create(true).append(true).open(&path)
        } else {
            fs::File::create(&path)
        };
        match opened {
            Ok(mut file) => {
                if let Err(e) = file.write_all(data) {
                    errors.push(format!("{name}: {e}"));
                }
            }
            Err(e) => errors.push(format!("{name}: {}", io_error(name, &e))),
        }
    }
    let mut result = UtilOutput::ok(data.to_vec());
    if !errors.is_empty() {
        result.stderr = errors.join("\n") + "\n";
        result.code = 1;
    }
    Ok(result)
}

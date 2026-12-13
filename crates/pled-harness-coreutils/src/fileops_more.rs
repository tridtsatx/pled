//! `rmdir`, `ln` and `mktemp`: the remaining small file-system utilities.
//!
//! Like [`crate::fileops`] they change the file system and are not offered by the read-only
//! `util` tool.

use std::fs;
use std::path::{Path, PathBuf};

use crate::args::{Flag, parse, sw, val};
use crate::io::{reason, resolve};
use crate::platform::display;
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "fileops_more_tests.rs"]
mod fileops_more_tests;

// ---------------------------------------------------------------- rmdir

/// `rmdir [-p] [-v] [--ignore-fail-on-non-empty] DIR...`
pub fn rmdir(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("p", 'p', "parents"),
        sw("v", 'v', "verbose"),
        sw("ignore", '\0', "ignore-fail-on-non-empty"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.is_empty() {
        return Err(UtilError::usage("missing operand"));
    }
    let mut out = String::new();
    let mut errors = Vec::new();
    for operand in &p.operands {
        let mut name = operand.trim_end_matches(['/', '\\']).to_string();
        if name.is_empty() {
            name = operand.clone();
        }
        loop {
            if p.has("v") {
                out.push_str(&format!("rmdir: removing directory, '{name}'\n"));
            }
            if let Err(e) = fs::remove_dir(resolve(cwd, &name)) {
                let non_empty = e.kind() == std::io::ErrorKind::DirectoryNotEmpty;
                if !(non_empty && p.has("ignore")) {
                    errors.push(format!("failed to remove '{name}': {}", reason(&e)));
                }
                break;
            }
            if !p.has("p") {
                break;
            }
            match Path::new(&name).parent().and_then(Path::to_str) {
                Some(parent) if !parent.is_empty() && parent != "/" => name = parent.to_string(),
                _ => break,
            }
        }
    }
    finish("rmdir", out, errors)
}

/// Output plus per-item errors: stdout stays, each error becomes a `name: message` line
/// and the exit status is 1.
fn finish(name: &str, out: String, errors: Vec<String>) -> UtilResult {
    if errors.is_empty() {
        return Ok(UtilOutput::ok(out));
    }
    let mut result = UtilOutput::with_code(out, 1);
    result.stderr = errors.iter().map(|e| format!("{name}: {e}\n")).collect();
    Ok(result)
}

// ------------------------------------------------------------------- ln

#[cfg(unix)]
fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    // A Windows link is a file or a directory link; the target decides (relative to the link).
    let base = link.parent().unwrap_or(Path::new("."));
    if base.join(target).is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// `ln [-s] [-f] [-v] TARGET [LINK_NAME]` or `ln [-s] [-f] [-v] TARGET... DIRECTORY`
pub fn ln(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("s", 's', "symbolic"),
        sw("f", 'f', "force"),
        sw("v", 'v', "verbose"),
    ];
    let p = parse(args, SPEC, false)?;
    let Some((last, rest)) = p.operands.split_last() else {
        return Err(UtilError::usage("missing file operand"));
    };
    let dest_is_dir = resolve(cwd, last).is_dir();
    // (target as given, link path as given)
    let pairs: Vec<(String, String)> = if rest.is_empty() {
        vec![(last.clone(), base_name(last))]
    } else if rest.len() == 1 && !dest_is_dir {
        vec![(rest[0].clone(), last.clone())]
    } else if dest_is_dir {
        rest.iter()
            .map(|t| {
                (
                    t.clone(),
                    format!("{}/{}", last.trim_end_matches('/'), base_name(t)),
                )
            })
            .collect()
    } else {
        return Err(UtilError::failed(format!(
            "target '{last}' is not a directory"
        )));
    };
    let mut out = String::new();
    let mut errors = Vec::new();
    for (target, link) in pairs {
        let link_path = resolve(cwd, &link);
        if p.has("f")
            && fs::symlink_metadata(&link_path).is_ok_and(|m| !m.is_dir())
            && let Err(e) = fs::remove_file(&link_path)
        {
            errors.push(format!("cannot remove '{link}': {}", reason(&e)));
            continue;
        }
        let (result, kind) = if p.has("s") {
            (symlink(&target, &link_path), "symbolic link")
        } else {
            (
                fs::hard_link(resolve(cwd, &target), &link_path),
                "hard link",
            )
        };
        match result {
            Ok(()) if p.has("v") => out.push_str(&format!(
                "'{link}' {} '{target}'\n",
                if p.has("s") { "->" } else { "=>" }
            )),
            Ok(()) => {}
            Err(e) => errors.push(format!(
                "failed to create {kind} '{link}' -> '{target}': {}",
                reason(&e)
            )),
        }
    }
    finish("ln", out, errors)
}

fn base_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_string()
}

// --------------------------------------------------------------- mktemp

const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const DEFAULT_TEMPLATE: &str = "tmp.XXXXXXXXXX";
const ATTEMPTS: usize = 100;

/// `n` random characters. Not cryptographic: the name only has to be unlikely to clash,
/// because the file is created exclusively and a clash just retries.
fn random_name(n: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.write_u128(nanos);
    (0..n)
        .map(|i| {
            hasher.write_usize(i);
            char::from(ALPHABET[(hasher.finish() % ALPHABET.len() as u64) as usize])
        })
        .collect()
}

fn create(path: &Path, directory: bool) -> std::io::Result<()> {
    if directory {
        #[cfg_attr(not(unix), allow(unused_mut, reason = "only Unix sets a mode"))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        return builder.create(path);
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(drop)
}

/// `mktemp [-d] [-u] [-q] [-t] [-p DIR | --tmpdir[=DIR]] [--suffix=SUFFIX] [TEMPLATE]`
///
/// TEMPLATE ends in at least three `X` (before SUFFIX) and is relative to the working
/// directory, unless `-p`/`--tmpdir`/`-t` place it in the temporary directory (`$TMPDIR`
/// or the OS default). Files get mode 0600, directories 0700 (Unix).
pub fn mktemp(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("d", 'd', "directory"),
        sw("u", 'u', "dry-run"),
        sw("q", 'q', "quiet"),
        sw("t", 't', ""),
        val("p", 'p', ""),
        val("suffix", '\0', "suffix"),
    ];
    // `--tmpdir` takes its value only after `=`, which the generic parser cannot express.
    let mut tmpdir_flag = false;
    let mut rewritten = Vec::new();
    for arg in args {
        if arg == "--tmpdir" {
            tmpdir_flag = true;
        } else if let Some(dir) = arg.strip_prefix("--tmpdir=") {
            rewritten.push("-p".to_string());
            rewritten.push(dir.to_string());
        } else {
            rewritten.push(arg.clone());
        }
    }
    let p = parse(&rewritten, SPEC, false)?;
    if p.operands.len() > 1 {
        return Err(UtilError::usage(format!(
            "too many templates: '{}'",
            p.operands[1]
        )));
    }
    let template = p.operands.first().map_or(DEFAULT_TEMPLATE, String::as_str);
    let suffix = p.get("suffix").unwrap_or("");
    if suffix.contains(['/', '\\']) {
        return Err(UtilError::usage(format!(
            "invalid suffix '{suffix}', contains directory separator"
        )));
    }
    let xs = template.chars().rev().take_while(|c| *c == 'X').count();
    if xs < 3 {
        return Err(UtilError::usage(format!(
            "too few X's in template '{template}'"
        )));
    }
    let in_tmpdir = tmpdir_flag || p.has("p") || p.has("t") || p.operands.is_empty();
    let tmpdir: Option<PathBuf> = in_tmpdir.then(|| match p.get("p") {
        Some(dir) => PathBuf::from(dir),
        None => crate::environ::var("TMPDIR")
            .map(PathBuf::from)
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(std::env::temp_dir),
    });
    if tmpdir.is_some() && template.contains(['/', '\\']) {
        return Err(UtilError::usage(format!(
            "invalid template, '{template}', contains directory separator"
        )));
    }
    let stem = &template[..template.len() - xs];
    let template_shown = match &tmpdir {
        Some(dir) => format!("{}/{template}{suffix}", display(dir).trim_end_matches('/')),
        None => format!("{template}{suffix}"),
    };
    for _ in 0..ATTEMPTS {
        let name = format!("{stem}{}{suffix}", random_name(xs));
        let shown = match &tmpdir {
            Some(dir) => format!("{}/{name}", display(dir).trim_end_matches('/')),
            None => name.clone(),
        };
        let path = match &tmpdir {
            Some(dir) => resolve(cwd, &display(dir)).join(&name),
            None => resolve(cwd, &name),
        };
        if p.has("u") {
            return Ok(UtilOutput::ok(format!("{shown}\n")));
        }
        match create(&path, p.has("d")) {
            Ok(()) => return Ok(UtilOutput::ok(format!("{shown}\n"))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                let what = if p.has("d") { "directory" } else { "file" };
                return Err(UtilError::failed(format!(
                    "failed to create {what} via template '{template_shown}': {}",
                    reason(&e)
                )));
            }
        }
    }
    Err(UtilError::failed("could not find an unused name"))
}

//! `chmod [-R] [-v] [-c] [-f] MODE FILE...` with octal (`755`, `0644`) and symbolic
//! (`u+x`, `go-w`, `a=r,u+w`, `+X`, `g=u`) modes.
//!
//! Assumption: with no who letters (`+x`, `-w`, `=r`) the usual umask 022 applies to `+`
//! and `=` (so `+w` adds user write only) and `-` clears for everyone.
//! On Windows (NTFS) only the read-only attribute exists, as in Git Bash: a file is read-only
//! when the new mode has no write bit at all (`-w`, `a-w`, `444`), writable otherwise (`+w`,
//! `u+w`, `644`), and every other bit (execute, group, other, setuid) is accepted and changes
//! nothing. `-v` and `-c` describe what the file system keeps: a change that only touches
//! such bits reads as retained, from and to the modes `stat` shows there ([`derived_mode`]).

use std::fs;
use std::path::Path;

use crate::io::{reason, resolve};
use crate::platform::{derived_mode, display, file_mode};
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "chmod_tests.rs"]
mod chmod_tests;

const UMASK: u32 = 0o022;
const MAX_ENTRIES: usize = 200_000;

/// What a mode argument does to a current mode.
enum Change {
    Absolute(u32),
    Symbolic(Vec<Clause>),
}

struct Clause {
    /// The classes named (`u`, `g`, `o`, `a`) as bit masks; 0 when none were.
    who: u32,
    actions: Vec<(char, Perms)>,
}

enum Perms {
    Bits {
        r: bool,
        w: bool,
        x: bool,
        cap_x: bool,
        s: bool,
        t: bool,
    },
    /// Copy the current permissions of a class (`g=u`).
    Copy(char),
}

fn class_mask(c: char) -> u32 {
    match c {
        'u' => 0o4700,
        'g' => 0o2070,
        'o' => 0o1007,
        _ => 0o7777,
    }
}

fn parse_mode(text: &str) -> Result<Change, UtilError> {
    let bad = || UtilError::usage(format!("invalid mode: '{text}'"));
    if !text.is_empty() && text.chars().all(|c| c.is_digit(8)) {
        if text.len() > 4 {
            return Err(bad());
        }
        return u32::from_str_radix(text, 8)
            .map(Change::Absolute)
            .map_err(|_| bad());
    }
    let mut clauses = Vec::new();
    for part in text.split(',') {
        let mut chars = part.chars().peekable();
        let mut who = 0;
        while let Some(c) = chars.next_if(|c| matches!(c, 'u' | 'g' | 'o' | 'a')) {
            who |= class_mask(c);
        }
        let mut actions = Vec::new();
        while let Some(op) = chars.next_if(|c| matches!(c, '+' | '-' | '=')) {
            let perms = if let Some(c) = chars.next_if(|c| matches!(c, 'u' | 'g' | 'o')) {
                Perms::Copy(c)
            } else {
                let mut p = Perms::Bits {
                    r: false,
                    w: false,
                    x: false,
                    cap_x: false,
                    s: false,
                    t: false,
                };
                if let Perms::Bits {
                    r,
                    w,
                    x,
                    cap_x,
                    s,
                    t,
                } = &mut p
                {
                    while let Some(c) =
                        chars.next_if(|c| matches!(c, 'r' | 'w' | 'x' | 'X' | 's' | 't'))
                    {
                        match c {
                            'r' => *r = true,
                            'w' => *w = true,
                            'x' => *x = true,
                            'X' => *cap_x = true,
                            's' => *s = true,
                            _ => *t = true,
                        }
                    }
                }
                p
            };
            actions.push((op, perms));
        }
        if actions.is_empty() || chars.next().is_some() {
            return Err(bad());
        }
        clauses.push(Clause { who, actions });
    }
    Ok(Change::Symbolic(clauses))
}

/// The mode after `change`; `is_dir` and the current execute bits decide `X`.
fn apply(change: &Change, current: u32, is_dir: bool) -> u32 {
    let clauses = match change {
        Change::Absolute(mode) => return *mode,
        Change::Symbolic(clauses) => clauses,
    };
    let mut mode = current & 0o7777;
    for clause in clauses {
        for (op, perms) in &clause.actions {
            let who = if clause.who != 0 {
                clause.who
            } else if *op == '-' {
                0o7777
            } else {
                0o7777 & !UMASK
            };
            let bits = match perms {
                Perms::Copy(c) => {
                    let shift = match c {
                        'u' => 6,
                        'g' => 3,
                        _ => 0,
                    };
                    let p = (mode >> shift) & 0o7;
                    (p << 6 | p << 3 | p) & who
                }
                Perms::Bits {
                    r,
                    w,
                    x,
                    cap_x,
                    s,
                    t,
                } => {
                    let mut b = 0;
                    if *r {
                        b |= 0o444;
                    }
                    if *w {
                        b |= 0o222;
                    }
                    if *x || (*cap_x && (is_dir || mode & 0o111 != 0)) {
                        b |= 0o111;
                    }
                    if *s {
                        b |= 0o6000;
                    }
                    if *t {
                        b |= 0o1000;
                    }
                    b & who
                }
            };
            // `=` without who clears every class and sets only what the umask allows.
            let cleared = if clause.who == 0 { 0o7777 } else { who };
            mode = match op {
                '+' => mode | bits,
                '-' => mode & !bits,
                _ => (mode & !cleared) | bits,
            };
        }
    }
    mode
}

/// `rwxr-xr-x` for the permission bits of `mode`.
fn rwx(mode: u32) -> String {
    let mut s = String::new();
    for shift in [6u32, 3, 0] {
        let t = (mode >> shift) & 7;
        s.push(if t & 4 != 0 { 'r' } else { '-' });
        s.push(if t & 2 != 0 { 'w' } else { '-' });
        s.push(if t & 1 != 0 { 'x' } else { '-' });
    }
    s
}

#[cfg(unix)]
fn set_mode(path: &Path, _meta: &fs::Metadata, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(path: &Path, meta: &fs::Metadata, mode: u32) -> std::io::Result<()> {
    let mut permissions = meta.permissions();
    permissions.set_readonly(mode & 0o222 == 0);
    fs::set_permissions(path, permissions)
}

struct Run<'a> {
    change: &'a Change,
    verbose: bool,
    changes_only: bool,
    out: String,
    errors: Vec<String>,
    budget: usize,
}

impl Run<'_> {
    fn one(&mut self, path: &Path, shown: &str, recursive: bool) {
        if self.budget == 0 {
            self.errors.push("too many entries".to_string());
            return;
        }
        self.budget -= 1;
        // chmod follows symlinks; a link inside a recursive walk is skipped, as GNU does.
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) => {
                self.errors
                    .push(format!("cannot access '{shown}': {}", reason(&e)));
                return;
            }
        };
        let old = file_mode(&meta);
        let mut new = apply(self.change, old, meta.is_dir());
        if !cfg!(unix) {
            // What the file system keeps of it.
            new = derived_mode(meta.is_dir(), new & 0o222 == 0);
        }
        match set_mode(path, &meta, new) {
            Ok(()) => {
                let line = if new != old {
                    Some(format!(
                        "mode of '{shown}' changed from {:04o} ({}) to {new:04o} ({})\n",
                        old & 0o7777,
                        rwx(old),
                        rwx(new)
                    ))
                } else if self.verbose && !self.changes_only {
                    Some(format!(
                        "mode of '{shown}' retained as {old:04o} ({})\n",
                        rwx(old)
                    ))
                } else {
                    None
                };
                if let Some(line) = line.filter(|_| self.verbose || self.changes_only) {
                    self.out.push_str(&line);
                }
            }
            Err(e) => self
                .errors
                .push(format!("changing permissions of '{shown}': {}", reason(&e))),
        }
        if recursive
            && meta.is_dir()
            && let Ok(entries) = fs::read_dir(path)
        {
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            crate::platform::sort_names(&mut names);
            for name in names {
                let child = path.join(&name);
                if fs::symlink_metadata(&child).is_ok_and(|m| m.file_type().is_symlink()) {
                    continue;
                }
                let child_shown = crate::platform::join_display(shown, &name);
                self.one(&child, &child_shown, true);
            }
        }
    }
}

pub fn chmod(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    let (mut recursive, mut verbose, mut changes_only, mut quiet) = (false, false, false, false);
    let mut i = 0;
    // Options come first; the first other word is the mode (it may itself begin with `-`).
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "--" => {
                i += 1;
                break;
            }
            "--recursive" => recursive = true,
            "--verbose" => verbose = true,
            "--changes" => changes_only = true,
            "--quiet" | "--silent" => quiet = true,
            short
                if short.len() > 1
                    && short.starts_with('-')
                    && short[1..].chars().all(|c| "Rvcf".contains(c)) =>
            {
                for c in short[1..].chars() {
                    match c {
                        'R' => recursive = true,
                        'v' => verbose = true,
                        'c' => changes_only = true,
                        _ => quiet = true,
                    }
                }
            }
            _ => break,
        }
        i += 1;
    }
    let (Some(mode), files) = (args.get(i), args.get(i + 1..).unwrap_or_default()) else {
        return Err(UtilError::usage("missing operand"));
    };
    if files.is_empty() {
        return Err(UtilError::usage(format!("missing operand after '{mode}'")));
    }
    let change = parse_mode(mode)?;
    let mut run = Run {
        change: &change,
        verbose,
        changes_only,
        out: String::new(),
        errors: Vec::new(),
        budget: MAX_ENTRIES,
    };
    for file in files {
        run.one(&resolve(cwd, file), &display(Path::new(file)), recursive);
    }
    let mut result = UtilOutput::ok(run.out);
    if !run.errors.is_empty() && !quiet {
        result.stderr = run.errors.iter().map(|e| format!("chmod: {e}\n")).collect();
    }
    if !run.errors.is_empty() {
        result.code = 1;
    }
    Ok(result)
}

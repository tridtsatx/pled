//! `ls [-a] [-A] [-l] [-1] [-d] [-F] [-h] [-R] [-t] [-r] [-S] [PATH...]`.
//!
//! Output paths use forward slashes (`C:/Users/x`, `/home/x`). Hidden means a leading dot
//! plus the Windows hidden attribute. Sorts by name (case-insensitively on Windows).

use std::path::Path;

use crate::args::{Flag, parse, sw};
use crate::io::{io_error, resolve};
use crate::platform::{display, is_hidden, join_display, sort_names};
use crate::{UtilOutput, UtilResult};

#[cfg(test)]
#[path = "ls_tests.rs"]
mod ls_tests;

const MAX_ENTRIES: usize = 100_000;

struct Entry {
    name: String,
    path: std::path::PathBuf,
}

#[derive(Clone, Copy)]
struct Opts {
    all: bool,
    almost_all: bool,
    long: bool,
    directory: bool,
    classify: bool,
    human: bool,
    recursive: bool,
    by_time: bool,
    reverse: bool,
    by_size: bool,
    /// More than one operand: print `dir:` headers.
    headers: bool,
}

fn read_entries(path: &Path, opts: &Opts) -> Result<Vec<Entry>, std::io::Error> {
    let mut entries: Vec<Entry> = Vec::new();
    if opts.all {
        // read_dir never yields these two; `-a` lists them like GNU ls.
        for name in [".", ".."] {
            entries.push(Entry {
                name: name.to_string(),
                path: path.join(name),
            });
        }
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !opts.all && !opts.almost_all && is_hidden(path, entry.file_name().as_ref()) {
            continue;
        }
        entries.push(Entry {
            name,
            path: entry.path(),
        });
        if entries.len() > MAX_ENTRIES {
            break;
        }
    }
    Ok(entries)
}

fn sort_entries(entries: &mut [Entry], opts: &Opts) {
    let mut names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    sort_names(&mut names);
    let rank: std::collections::HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    entries.sort_by_key(|e| rank.get(e.name.as_str()).copied().unwrap_or(usize::MAX));
    if opts.by_size {
        entries.sort_by_key(|e| {
            std::cmp::Reverse(
                std::fs::symlink_metadata(&e.path)
                    .map(|m| m.len())
                    .unwrap_or(0),
            )
        });
    }
    if opts.by_time {
        entries.sort_by_key(|e| {
            std::cmp::Reverse(
                std::fs::symlink_metadata(&e.path)
                    .and_then(|m| m.modified())
                    .ok(),
            )
        });
    }
    if opts.reverse {
        entries.reverse();
    }
}

fn suffix(meta: &std::fs::Metadata, classify: bool) -> &'static str {
    if !classify {
        ""
    } else if meta.is_dir() {
        "/"
    } else if meta.file_type().is_symlink() {
        "@"
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 != 0 {
                return "*";
            }
        }
        ""
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    if bytes < 1024 {
        return bytes.to_string();
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < 4 {
        value /= 1024.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1}{}", UNITS[unit])
    } else {
        format!("{:.0}{}", value.ceil(), UNITS[unit])
    }
}

fn long_line(entry: &Entry, opts: &Opts) -> String {
    let meta = std::fs::symlink_metadata(&entry.path);
    let (mode, size, target) = match &meta {
        Ok(m) => {
            let target = if m.file_type().is_symlink() {
                std::fs::read_link(&entry.path)
                    .map(|t| format!(" -> {}", display(&t)))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            (crate::platform::mode_string(m), m.len(), target)
        }
        Err(_) => ("??????????".to_string(), 0, String::new()),
    };
    let size_text = if opts.human {
        human_size(size)
    } else {
        size.to_string()
    };
    format!("{mode} {size_text:>8} {}{target}\n", entry.name)
}

/// Returns whether any directory listing was cut short by the entry limit.
fn list_dir(
    path: &Path,
    shown: &str,
    opts: &Opts,
    out: &mut String,
    errors: &mut Vec<String>,
) -> bool {
    let mut entries = match read_entries(path, opts) {
        Ok(e) => e,
        Err(e) => {
            errors.push(format!("{shown}: {}", io_error(shown, &e)));
            return false;
        }
    };
    let mut truncated = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    sort_entries(&mut entries, opts);
    if opts.headers {
        out.push_str(&format!("{shown}:\n"));
    }
    let mut dirs: Vec<(std::path::PathBuf, String)> = Vec::new();
    if opts.long {
        let total: u64 = entries
            .iter()
            .filter_map(|e| std::fs::symlink_metadata(&e.path).ok())
            .map(|m| m.len().div_ceil(4096))
            .sum();
        out.push_str(&format!("total {total}\n"));
    }
    for entry in &entries {
        let meta = std::fs::symlink_metadata(&entry.path);
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let shown_entry = join_display(shown, &entry.name);
        if opts.long {
            out.push_str(&long_line(entry, opts));
        } else {
            out.push_str(&entry.name);
            if let Ok(m) = &meta {
                out.push_str(suffix(m, opts.classify));
            }
            out.push('\n');
        }
        if opts.recursive && is_dir && entry.name != "." && entry.name != ".." {
            dirs.push((entry.path.clone(), shown_entry));
        }
    }
    if opts.headers && !entries.is_empty() && !opts.long {
        out.push('\n');
    }
    for (dir, dir_shown) in dirs {
        out.push('\n');
        truncated |= list_dir(&dir, &dir_shown, opts, out, errors);
    }
    truncated
}

/// `ls`: list directory contents.
pub fn ls(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("a", 'a', "all"),
        sw("A", 'A', "almost-all"),
        sw("l", 'l', "long"),
        sw("1", '1', ""),
        sw("d", 'd', "directory"),
        sw("F", 'F', "classify"),
        sw("h", 'h', "human-readable"),
        sw("R", 'R', "recursive"),
        sw("t", 't', "sort-time"),
        sw("r", 'r', "reverse"),
        sw("S", 'S', "sort-size"),
    ];
    let p = parse(args, SPEC, false)?;
    let operands: Vec<String> = if p.operands.is_empty() {
        vec![".".to_string()]
    } else {
        p.operands.clone()
    };
    let opts = Opts {
        all: p.has("a"),
        almost_all: p.has("A") && !p.has("a"),
        long: p.has("l"),
        directory: p.has("d"),
        classify: p.has("F"),
        human: p.has("h"),
        recursive: p.has("R"),
        by_time: p.has("t"),
        reverse: p.has("r"),
        by_size: p.has("S"),
        headers: operands.len() > 1 || p.has("R"),
    };

    let mut out = String::new();
    let mut errors: Vec<String> = Vec::new();
    let mut files: Vec<Entry> = Vec::new();
    let mut dirs: Vec<(std::path::PathBuf, String)> = Vec::new();
    for operand in &operands {
        let path = resolve(cwd, operand);
        match std::fs::symlink_metadata(&path) {
            Err(e) => errors.push(format!("{operand}: {}", io_error(operand, &e))),
            Ok(meta) => {
                let is_dir = meta.is_dir() && !opts.directory;
                if is_dir {
                    dirs.push((path, operand.clone()));
                } else {
                    files.push(Entry {
                        name: operand.clone(),
                        path,
                    });
                }
            }
        }
    }
    sort_entries(&mut files, &opts);
    for entry in &files {
        if opts.long {
            out.push_str(&long_line(entry, &opts));
        } else {
            out.push_str(&entry.name);
            if let Ok(m) = std::fs::symlink_metadata(&entry.path) {
                out.push_str(suffix(&m, opts.classify));
            }
            out.push('\n');
        }
    }
    if !files.is_empty() && !dirs.is_empty() {
        out.push('\n');
    }
    let mut first = true;
    let mut truncated = false;
    for (path, shown) in dirs {
        if !first {
            out.push('\n');
        }
        first = false;
        truncated |= list_dir(&path, &shown, &opts, &mut out, &mut errors);
    }
    let mut result = UtilOutput::ok(out);
    if !errors.is_empty() {
        result.code = 2;
        result.stderr = errors.join("\n") + "\n";
    }
    if truncated {
        result.truncated = true;
        result
            .stderr
            .push_str("ls: directory entry limit reached\n");
    }
    Ok(result)
}

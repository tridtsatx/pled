//! Shell commands that edit files in place: `sed -i`, `perl -pi`, `ruby -i`,
//! `awk -i inplace`, `ed`/`ex` scripts, inline interpreter code that writes
//! files, `cat`/`echo`/`printf`/`tee`/`sponge` onto a file that exists, and
//! `cmd > tmp && mv tmp file`. Only files that may be in the workspace count:
//! when every file a command names lies outside it (a log in `/tmp`), that is
//! the shell's business, not a change `edit` should have made.
//!
//! Not a gate — the gate judges blast radius, this only answers "was a file
//! edited behind the editing tools' back?", so the `bash` tool can point the
//! model at `edit` (lenient matching, diffs the user can review). Recall over
//! precision is fine for a one-line hint; a missed case costs nothing.

use std::path::Path;

use crate::Platform;
use crate::shell::{self, SimpleCommand};
use crate::tokenize::Token;
use crate::windows::Dialect;
use crate::wrappers::{self, Inner};

/// Inline shells (`sh -c "..."`) followed this deep.
const MAX_DEPTH: usize = 4;
/// Suffixes of an opaque runner's words tried as its command.
const MAX_OPAQUE_STARTS: usize = 8;

/// Source markers of inline interpreter code that writes a file.
const WRITE_MARKERS: &[&str] = &[
    ".write(",
    "write_text(",
    "write_bytes(",
    "writeFile",
    "appendFile",
    "createWriteStream",
    "File.write",
    "file_put_contents",
    "fileinput",
    "os.replace(",
    "os.rename(",
    "shutil.move(",
];

/// Whether `command`, run in `cwd`, edits a file in place (see the module doc).
pub fn edits_files_in_place(command: &str, cwd: &Path) -> bool {
    edits_files_in_place_on(Platform::host(), command, cwd)
}

/// [`edits_files_in_place`] for a command line of `platform`. The files are
/// looked up on this host, so only the way the line names its programs
/// depends on `platform`.
pub fn edits_files_in_place_on(platform: Platform, command: &str, cwd: &Path) -> bool {
    script(platform, command, cwd, 0)
}

fn script(platform: Platform, source: &str, cwd: &Path, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let parsed = shell::parse(source);
    parsed
        .commands
        .iter()
        .any(|c| command(platform, c, &c.words, cwd, depth))
        || replaced_by_mv(platform, &parsed.commands, cwd)
}

fn command(
    platform: Platform,
    c: &SimpleCommand,
    words: &[Token],
    cwd: &Path,
    depth: usize,
) -> bool {
    let Some(first) = words.first() else {
        return false;
    };
    if let Some(unwrapped) = wrappers::unwrap_on(platform, words) {
        let is_shell = wrappers::SHELLS.contains(&unwrapped.name.as_str());
        return match unwrapped.inner {
            Inner::Argv(rest) => command(platform, c, rest, cwd, depth),
            Inner::Scripts(scripts) => {
                scripts.iter().any(|s| script(platform, s, cwd, depth + 1))
                    || (is_shell
                        && heredoc(c).is_some_and(|body| script(platform, body, cwd, depth + 1)))
            }
            // `cmd` and PowerShell lines have no in-place editor; a Linux line
            // run by `wsl` does.
            Inner::Payloads(payloads) => payloads.iter().any(|payload| {
                payload.dialect == Dialect::Posix
                    && script(payload.platform, &payload.source, cwd, depth + 1)
            }),
            Inner::Opaque(rest) => (0..rest.len().min(MAX_OPAQUE_STARTS)).any(|start| {
                !rest[start].is_flag() && command(platform, c, &rest[start..], cwd, depth)
            }),
            Inner::Nothing | Inner::Unknown(_) => false,
        };
    }
    let name = first.command_name(platform);
    let args: Vec<&str> = words[1..].iter().map(|t| t.text.as_str()).collect();
    match name.as_str() {
        "sed" | "gsed" => {
            sed_in_place(&args) && in_workspace(script_files(&args, "efl", "ef"), cwd)
        }
        "perl" | "ruby" => {
            (in_place_switch(&name, &args) && in_workspace(operands(&args, "eE"), cwd))
                || inline_writes(&name, words, cwd)
                || heredoc_writes(c, cwd)
        }
        "awk" | "gawk" => awk_in_place(&args) && in_workspace(script_files(&args, "fiv", "f"), cwd),
        // `ex -c CMD file`: the value of a bundle ending in `c` is a command.
        "ed" | "ex" => in_workspace(operands(&args, "c"), cwd),
        // `find … -exec sed -i {} +`: the command after each `-exec`.
        "find" => words.iter().enumerate().any(|(i, w)| {
            matches!(w.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                && command(platform, c, &words[i + 1..], cwd, depth)
        }),
        "node" | "nodejs" | "bun" | "deno" | "php" => {
            inline_writes(&name, words, cwd) || heredoc_writes(c, cwd)
        }
        n if n.starts_with("python") => inline_writes(&name, words, cwd) || heredoc_writes(c, cwd),
        "cat" | "echo" | "printf" => c
            .redirects
            .iter()
            .any(|r| r.writes() && r.target.as_ref().is_some_and(|t| existing(&t.text, cwd))),
        "tee" | "sponge" => args.iter().any(|a| !a.starts_with('-') && existing(a, cwd)),
        _ => false,
    }
}

/// A short option bundle (`-ni`, not `--long` or `-`).
fn bundle(arg: &str) -> Option<&str> {
    (arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--")).then(|| &arg[1..])
}

/// `-i`, `-i.bak`, `-Ei`, `--in-place`; the scan of a bundle stops at an
/// option whose value is the rest of it (`-e SCRIPT`, `-f FILE`, `-l N`).
fn sed_in_place(args: &[&str]) -> bool {
    args.iter().take_while(|a| **a != "--").any(|arg| {
        arg.starts_with("--in-place")
            || bundle(arg).is_some_and(|b| {
                b.chars()
                    .take_while(|c| !"efl".contains(*c))
                    .any(|c| c == 'i')
            })
    })
}

/// `-i`, `-pi`, `-0pi`, `-lpi -e`, `-i.bak` (perl and ruby). Digits after
/// `-0`/`-l` are their optional value; switches whose value is the rest of
/// the bundle end the scan: perl's `-e`, `-M`, `-I`, …; ruby's also `-r`
/// (`-rtime` loads a library), `-K`, `-T`, `-W`.
fn in_place_switch(program: &str, args: &[&str]) -> bool {
    let takes_rest: &str = if program == "ruby" {
        "eErIxCFKTWd"
    } else {
        "eEMmIxCdDF"
    };
    args.iter().take_while(|a| **a != "--").any(|arg| {
        bundle(arg).is_some_and(|b| {
            b.chars()
                .take_while(|c| !takes_rest.contains(*c))
                .any(|c| c == 'i')
        })
    })
}

/// gawk's in-place extension: `-i inplace`, `-iinplace`, `--include[=]inplace`.
fn awk_in_place(args: &[&str]) -> bool {
    args.iter().enumerate().any(|(i, arg)| {
        let next = args.get(i + 1).copied().unwrap_or_default();
        let named = |value: &str| value.starts_with("inplace");
        (matches!(*arg, "-i" | "--include") && named(next))
            || arg.strip_prefix("-i").is_some_and(named)
            || arg.strip_prefix("--include=").is_some_and(named)
    })
}

fn writes_files(code: &str) -> bool {
    let code = code
        .replace("stdout.write(", "")
        .replace("stderr.write(", "");
    WRITE_MARKERS.iter().any(|marker| code.contains(marker))
}

/// Inline code (`-c`, `-e`) that writes a file that may be in the workspace (the
/// paths it quotes).
fn inline_writes(name: &str, words: &[Token], cwd: &Path) -> bool {
    let name = if name.starts_with("python") {
        "python3"
    } else {
        name
    };
    crate::sinks::inline_code(name, words)
        .iter()
        .any(|code| writes_files(code) && in_workspace(quoted(code), cwd))
}

fn heredoc(c: &SimpleCommand) -> Option<&str> {
    c.redirects
        .iter()
        .find(|r| r.is_heredoc())
        .and_then(|r| r.heredoc_body.as_deref())
}

/// `python3 - <<'EOF' … EOF`: the script comes from a here-document.
fn heredoc_writes(c: &SimpleCommand, cwd: &Path) -> bool {
    heredoc(c).is_some_and(|body| writes_files(body) && in_workspace(quoted(body), cwd))
}

/// `cmd > f.tmp && mv f.tmp f`: a rewrite through a temporary file.
fn replaced_by_mv(platform: Platform, commands: &[SimpleCommand], cwd: &Path) -> bool {
    let written: Vec<&str> = commands
        .iter()
        .flat_map(|c| &c.redirects)
        .filter(|r| r.writes())
        .filter_map(|r| r.target.as_ref().map(|t| t.text.as_str()))
        .collect();
    commands.iter().any(|c| {
        let operands: Vec<&str> = c
            .words
            .iter()
            .skip(1)
            .filter(|t| !t.is_flag())
            .map(|t| t.text.as_str())
            .collect();
        c.words.first().is_some_and(|w| w.command_name(platform) == "mv")
            && matches!(operands.as_slice(), [from, to] if written.contains(from) && existing(to, cwd))
    })
}

/// Where a file operand of an in-place editor points.
enum Place {
    /// An existing regular file inside the workspace.
    Inside,
    /// Outside the workspace: an absolute or `..` path that resolves elsewhere,
    /// or a device.
    Outside,
    /// Not a path we can judge: a script, a computed name (`{}`, `$f`), a
    /// relative name that does not exist.
    Unknown,
}

fn place(target: &str, cwd: &Path) -> Place {
    if target.starts_with("/dev/") {
        return Place::Outside;
    }
    if target.is_empty() || target.contains(['$', '`', '*', '{', '}', '\n']) {
        return Place::Unknown;
    }
    let Ok(root) = cwd.canonicalize() else {
        return Place::Unknown;
    };
    let full = cwd.join(target);
    // The file itself, or (for one about to be created) its directory.
    let resolved = full.canonicalize().ok().or_else(|| {
        let dir = full.parent()?.canonicalize().ok()?;
        Some(dir.join(full.file_name()?))
    });
    match resolved {
        Some(path) if path.starts_with(&root) && path.is_file() => Place::Inside,
        Some(path) if path.starts_with(&root) => Place::Unknown,
        Some(_) => Place::Outside,
        None if Path::new(target).is_absolute() => Place::Outside,
        None => Place::Unknown,
    }
}

/// Whether the files an in-place editor names may be workspace files: yes when
/// one is, no when every one we can place is outside (a log in `/tmp`), yes when
/// none can be placed (`xargs`, `find -exec {}`: the files come from elsewhere).
fn in_workspace<'a>(candidates: impl IntoIterator<Item = &'a str>, cwd: &Path) -> bool {
    let mut outside = false;
    for candidate in candidates {
        match place(candidate, cwd) {
            Place::Inside => return true,
            Place::Outside => outside = true,
            Place::Unknown => {}
        }
    }
    !outside
}

/// Non-option arguments; a short bundle ending in one of `takes_value`
/// (`-e SCRIPT`, `-pe CODE`) also consumes the argument after it.
fn operands<'a>(args: &[&'a str], takes_value: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    let mut options = true;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if options && *arg == "--" {
            options = false;
            continue;
        }
        if options && arg.len() > 1 && arg.starts_with('-') {
            skip = bundle(arg).is_some_and(|b| b.ends_with(|c| takes_value.contains(c)));
            continue;
        }
        out.push(*arg);
    }
    out
}

/// The file operands of `sed`/`awk`: the first operand is the script unless one
/// came with an option (a short bundle ending in one of `script_flags`, or
/// `--expression`/`--file`).
fn script_files<'a>(args: &[&'a str], takes_value: &str, script_flags: &str) -> Vec<&'a str> {
    let given = args.iter().any(|a| {
        a.starts_with("--expression")
            || a.starts_with("--file")
            || bundle(a).is_some_and(|b| b.ends_with(|c| script_flags.contains(c)))
    });
    let mut files = operands(args, takes_value);
    if !given && !files.is_empty() {
        files.remove(0);
    }
    files
}

/// The quoted string literals of inline code: the paths it may write.
fn quoted(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(start) = rest.find(['\'', '"']) {
        let quote = rest[start..].chars().next().unwrap_or('"');
        let body = &rest[start + 1..];
        let Some(end) = body.find(quote) else {
            break;
        };
        out.push(&body[..end]);
        rest = &body[end + 1..];
    }
    out
}

/// An existing regular file inside the workspace, not a device or a
/// computed name: a log in `/tmp` is not a file `edit` should have changed.
fn existing(target: &str, cwd: &Path) -> bool {
    if target.starts_with("/dev/") || target.contains(['$', '`', '*']) {
        return false;
    }
    let (Ok(file), Ok(root)) = (cwd.join(target).canonicalize(), cwd.canonicalize()) else {
        return false;
    };
    file.is_file() && file.starts_with(root)
}

#[cfg(test)]
#[path = "inplace_tests.rs"]
mod inplace_tests;

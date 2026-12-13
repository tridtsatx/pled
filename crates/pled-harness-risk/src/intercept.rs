//! Plain shell calls a dedicated tool does better: `cat`/`head`/`tail`/`sed -n` on a file,
//! `grep`/`rg` searches, `find`/`fd`/`ls -R` listings. The `bash` tool runs a plain
//! `cat FILE` as `read` ([`plain_cat`]) and the others as written with a pointer to the
//! tool appended, so the model learns to read with line ranges, search with `.gitignore`
//! awareness and list with globs without losing a request to a refusal.
//!
//! Only a line that is exactly one simple command qualifies. A pipe, a chain, a redirect, a
//! heredoc, a substitution, a subshell, a loop or an unreadable construct means the shell is
//! doing something the tools cannot express (`cat a | wc -l` counts, `cat x > y` writes), so
//! the call runs untouched. A wrong match costs one pointer line.
//! (Unlike a per-segment scan, a stage of a longer line is never intercepted.)

use crate::Platform;
use crate::shell::{self, is_assignment};
use crate::tokenize::tokenize;

#[cfg(test)]
#[path = "intercept_tests.rs"]
mod intercept_tests;

/// The tool that does a shell call better, and what to say about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interception {
    /// The tool that does it better.
    pub tool: &'static str,
    /// Model-facing text (without the original command).
    pub message: &'static str,
}

const READ: Interception = Interception {
    tool: "read",
    message: "Use the `read` tool instead of cat/head/tail/sed -n: pass `offset` and `limit` for a \
              line range. It also handles binary and very large files.",
};
const GREP: Interception = Interception {
    tool: "grep",
    message: "Use the `grep` tool instead of grep/rg: it respects .gitignore and returns \
              structured matches with context.",
};
const GLOB: Interception = Interception {
    tool: "glob",
    message: "Use the `glob` tool instead of find/fd/ls -R: it respects .gitignore and takes \
              glob patterns.",
};

/// The interception for `command`, when it is a lone plain read, search or listing and
/// `has_tool` says the dedicated tool is available to the caller.
pub fn intercept(command: &str, has_tool: impl Fn(&str) -> bool) -> Option<Interception> {
    intercept_on(Platform::host(), command, has_tool)
}

/// [`intercept`] for a command line of `platform`.
pub fn intercept_on(
    platform: Platform,
    command: &str,
    has_tool: impl Fn(&str) -> bool,
) -> Option<Interception> {
    let found = classify(platform, command)?;
    has_tool(found.tool).then_some(found)
}

/// The file of a lone `cat FILE` (one plain operand, no flag, no quoting or expansion):
/// `bash` runs it as `read`, which records the read and outlines a big file.
pub fn plain_cat(command: &str) -> Option<String> {
    let (name, args) = lone_command(Platform::host(), command)?;
    let [file] = args.as_slice() else {
        return None;
    };
    let plain = !file.is_empty()
        && !file.starts_with('-')
        && is_literal(file)
        && !file.contains(['\'', '"', '\\', '$', '*', '?', '[', '{', '~']);
    (name == "cat" && plain).then(|| file.clone())
}

fn classify(platform: Platform, command: &str) -> Option<Interception> {
    let (name, args) = lone_command(platform, command)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match name.as_str() {
        "cat" | "head" | "tail" | "bat" | "nl" => read_files(&name, &args),
        "less" | "more" => has_file(&args).then_some(READ),
        "sed" => sed_range(&args),
        "grep" | "egrep" | "fgrep" => grep_search(&args, false),
        "rg" | "ag" | "ack" => rg_search(&args),
        "find" => find_listing(&args),
        "fd" | "fdfind" | "locate" | "plocate" => (!args.is_empty()).then_some(GLOB),
        "ls" => recursive_ls(&args).then_some(GLOB),
        _ => None,
    }
}

/// The program name and arguments of a line that is exactly one simple command.
fn lone_command(platform: Platform, command: &str) -> Option<(String, Vec<String>)> {
    let tokens = tokenize(command);
    // Any control or redirection operator (`|`, `&&`, `;`, `>`, `<<`, a newline, a paren)
    // means more than one simple command or a data flow no tool replaces.
    if tokens.is_empty() || tokens.iter().any(|t| t.is_operator) {
        return None;
    }
    let script = shell::parse(command);
    if script.substitutions > 0 || !script.unresolved.is_empty() {
        return None;
    }
    let [only] = script.commands.as_slice() else {
        return None;
    };
    if !only.redirects.is_empty() || only.receives_pipe {
        return None;
    }
    // The program is the first word after leading `NAME=value` prefixes; if the parser saw a
    // different one, grammar (`for`, `if`, `{`) came first.
    let first = tokens.iter().find(|t| !is_assignment(&t.text))?;
    let program = only.words.first()?;
    if first.text != program.text {
        return None;
    }
    let name = program.command_name(platform);
    let args = only.words[1..].iter().map(|t| t.text.clone()).collect();
    Some((name, args))
}

fn is_literal(word: &str) -> bool {
    !crate::is_computed_word(word)
}

/// Positional operands: neither flags nor bare numbers (the `20` of `head -n 20`).
fn operands<'a>(args: &[&'a str]) -> Vec<&'a str> {
    args.iter()
        .copied()
        .filter(|a| !(a.starts_with('-') && a.len() > 1) && !a.chars().all(|c| c.is_ascii_digit()))
        .collect()
}

fn has_file(args: &[&str]) -> bool {
    let files = operands(args);
    !files.is_empty() && files.iter().all(|f| *f != "-" && is_literal(f))
}

/// `cat`/`head`/`tail`/`nl` of literal files; `tail -f` follows a stream, which `read` cannot.
fn read_files(name: &str, args: &[&str]) -> Option<Interception> {
    if name == "tail"
        && args.iter().any(|a| {
            *a == "--follow"
                || a.starts_with("--follow=")
                || (a.starts_with('-') && !a.starts_with("--") && a.contains(['f', 'F']))
        })
    {
        return None;
    }
    has_file(args).then_some(READ)
}

/// `sed -n '10,20p' file`: a numeric line range read. Other scripts (`-i`, substitutions,
/// pattern ranges) do real editing work.
fn sed_range(args: &[&str]) -> Option<Interception> {
    let quiet = args
        .iter()
        .any(|a| *a == "-n" || *a == "--quiet" || *a == "--silent");
    let editing = args.iter().any(|a| {
        a.starts_with("-i") || a.starts_with("--in-place") || *a == "-e" || *a == "-f" || *a == "-s"
    });
    if !quiet || editing {
        return None;
    }
    let rest: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| !a.starts_with('-'))
        .collect();
    let (script, files) = rest.split_first()?;
    let script = script.strip_suffix('p')?;
    let numeric = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let is_range = match script.split_once(',') {
        Some((from, to)) => numeric(from) && (numeric(to) || to == "$"),
        None => numeric(script) || script == "$",
    };
    (is_range && !files.is_empty() && files.iter().all(|f| is_literal(f))).then_some(READ)
}

/// `grep` over named paths or a tree (`-r`); with neither it reads stdin, which a lone
/// call has none of.
fn grep_search(args: &[&str], searches_cwd: bool) -> Option<Interception> {
    let recursive = args.iter().any(|a| {
        *a == "--recursive" || a.starts_with('-') && !a.starts_with("--") && a.contains(['r', 'R'])
    });
    // A pattern and at least one path: `-e PATTERN` and the bare pattern both count once.
    let wants = 2;
    let named = operands(args).len() >= wants;
    (searches_cwd || recursive || named).then_some(GREP)
}

/// `rg`/`ag`/`ack` search the working tree by default. `rg --files` lists it instead.
fn rg_search(args: &[&str]) -> Option<Interception> {
    if args.contains(&"--files") {
        return Some(GLOB);
    }
    if operands(args).is_empty() {
        return None;
    }
    grep_search(args, true)
}

/// `find` that only filters by name, type or path. `-exec`/`-delete`/`-print0`… act on the
/// matches, which a listing tool does not.
fn find_listing(args: &[&str]) -> Option<Interception> {
    const FILTERS: &[&str] = &[
        "-name",
        "-iname",
        "-type",
        "-path",
        "-ipath",
        "-regex",
        "-iregex",
        "-maxdepth",
        "-mindepth",
    ];
    const ACTIONS: &[&str] = &[
        "-exec", "-execdir", "-ok", "-okdir", "-delete", "-print0", "-fprint", "-fprint0", "-fls",
        "-printf",
    ];
    if args.iter().any(|a| ACTIONS.contains(a)) {
        return None;
    }
    args.iter().any(|a| FILTERS.contains(a)).then_some(GLOB)
}

fn recursive_ls(args: &[&str]) -> bool {
    args.iter().any(|a| {
        *a == "--recursive" || a.starts_with('-') && !a.starts_with("--") && a.contains('R')
    })
}

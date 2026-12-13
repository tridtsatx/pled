//! Best-effort extraction of the file operands of a utility invocation, so callers can gate
//! reads outside the workspace. Over-approximating is safe (it only asks more often).

/// Short options of `name` that consume the following argument.
fn value_short(name: &str) -> &'static [char] {
    match name {
        "head" | "tail" => &['n', 'c'],
        "cut" => &['d', 'f', 'c'],
        "sort" => &['k', 't'],
        "nl" => &['b', 'n', 'w', 's', 'v', 'i'],
        "paste" => &['d'],
        "join" => &['t', '1', '2'],
        "du" => &['d'],
        "tree" => &['L'],
        "diff" => &['U'],
        "base64" => &['w'],
        "xxd" => &['l', 's', 'c'],
        "touch" => &['t', 'd'],
        "seq" => &['s', 'f'],
        "cmp" => &['n', 'i'],
        "od" => &['A', 'j', 'N', 't', 'w'],
        "mktemp" => &['p'],
        "stat" => &['c'],
        "printf" => &[],
        "ls" => &[],
        "find" => &[],
        "xargs" => &['n', 'L', 'I', 'd'],
        "env" => &['u'],
        "awk" => &['F', 'v', 'f'],
        _ => &[],
    }
}

/// Long options that consume the following argument when written without `=`.
const VALUE_LONG: &[&str] = &[
    "lines",
    "bytes",
    "delimiter",
    "fields",
    "characters",
    "key",
    "field-separator",
    "wrap",
    "max-depth",
    "format",
    "level",
    "suffix",
    "delimiters",
    "expression",
    "number-format",
    "number-width",
    "body-numbering",
    "number-separator",
    "starting-line-number",
    "line-increment",
    "unified",
    "output-delimiter",
    "len",
    "seek",
    "cols",
    "max-args",
    "max-count",
];

/// Utilities that read standard input when they get no file operand, or `-`.
pub const STDIN_FILTERS: &[&str] = &[
    "wc",
    "head",
    "tail",
    "sort",
    "uniq",
    "cut",
    "tr",
    "nl",
    "tac",
    "rev",
    "paste",
    "join",
    "awk",
    "sed",
    "grep",
    "cat",
    "diff",
    "jq",
    "sha256sum",
    "md5sum",
    "base64",
    "xxd",
    "od",
    "cmp",
    "comm",
];

/// Utilities that read standard input whatever their operands.
pub const STDIN_ALWAYS: &[&str] = &["xargs", "tee"];

/// Utilities that never read standard input. With [`STDIN_FILTERS`] and [`STDIN_ALWAYS`]
/// it covers [`crate::UTILS`] (a test checks), so a new utility has to be placed.
pub const STDIN_NEVER: &[&str] = &[
    "echo", "printf", "basename", "dirname", "realpath", "stat", "du", "tree", "ls", "find",
    "mkdir", "cp", "mv", "rm", "touch", "chmod", "ln", "mktemp", "rmdir", "pwd", "which", "date",
    "true", "false", "test", "[", "expr", "seq", "uname", "yes", "sleep", "env", "printenv",
];

/// Whether `name args...` reads its standard input: a filter given no file operand (or
/// `-`), or [`STDIN_ALWAYS`]. A shell gives a utility its input only then, or `rm "$f"` in a
/// `while read f` loop would eat the loop's input.
pub fn reads_stdin(name: &str, args: &[String]) -> bool {
    STDIN_ALWAYS.contains(&name)
        || (STDIN_FILTERS.contains(&name)
            && (args.iter().any(|arg| arg == "-") || path_operands(name, args).is_empty()))
}

/// Operands of `name args...` that may name files or directories.
pub fn path_operands(name: &str, args: &[String]) -> Vec<String> {
    if matches!(
        name,
        "basename" | "dirname" | "tr" | "echo" | "expr" | "seq" | "yes" | "uname"
    ) {
        return Vec::new();
    }
    if name == "find" {
        return find_operands(args);
    }
    if name == "printf" {
        return Vec::new();
    }
    if matches!(name, "grep" | "sed") {
        // An attached or grouped -e makes the first positional word a file.
        let parsed = if name == "grep" {
            crate::grep::options(args)
        } else {
            crate::sed::options(args).map(|(parsed, _)| parsed)
        };
        let Ok(parsed) = parsed else {
            return Vec::new();
        };
        let implicit_script = usize::from(!parsed.has("e"));
        let recursive = parsed.has("r");
        let mut files: Vec<_> = parsed.operands.into_iter().skip(implicit_script).collect();
        if files.is_empty() && recursive {
            files.push(".".to_owned());
        }
        return files;
    }
    let script_first =
        (name == "awk" && !args.iter().any(|a| a == "-f" || a.starts_with("-f"))) || name == "jq";
    let mut out = Vec::new();
    let mut skip = 0usize;
    let mut after_dashdash = false;
    let mut script_skipped = false;
    for arg in args {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if !after_dashdash && arg == "--" {
            after_dashdash = true;
            continue;
        }
        if !after_dashdash && arg.starts_with('-') && arg.len() > 1 {
            if let Some(long) = arg.strip_prefix("--") {
                if long == "arg" || long == "argjson" {
                    skip = 2;
                } else if !long.contains('=') && VALUE_LONG.contains(&long) {
                    skip = 1;
                }
            } else {
                let mut chars = arg.chars().skip(1);
                if let (Some(c), None) = (chars.next(), chars.next())
                    && value_short(name).contains(&c)
                {
                    skip = 1;
                }
            }
            continue;
        }
        if script_first && !script_skipped {
            script_skipped = true;
            continue;
        }
        // `awk 'prog' n=1 file`: an assignment, not a file.
        let assignment = name == "awk"
            && arg.split_once('=').is_some_and(|(var, _)| {
                var.chars()
                    .next()
                    .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
                    && var.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
            });
        if arg != "-" && !assignment {
            out.push(arg.clone());
        }
    }
    out
}

/// `find` walks START (default `.`) and also stats `-newer` references.
fn find_operands(args: &[String]) -> Vec<String> {
    let mut paths: Vec<_> = args
        .iter()
        .take_while(|a| !a.starts_with('-') && !matches!(a.as_str(), "!" | "(" | ")"))
        .cloned()
        .collect();
    if paths.is_empty() {
        paths.push(".".to_owned());
    }
    for pair in args.windows(2) {
        if pair[0] == "-newer" {
            paths.push(pair[1].clone());
        }
    }
    paths
}

#[cfg(test)]
#[path = "argscan_tests.rs"]
mod argscan_tests;

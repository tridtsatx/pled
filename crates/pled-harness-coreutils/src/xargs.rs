//! `xargs`: feeds batches of arguments to one utility from this crate (the same `run`).

use std::path::Path;

use crate::args::{Flag, parse, parse_usize, sw, val};
use crate::{MAX_OUTPUT_BYTES, UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "xargs_tests.rs"]
mod xargs_tests;

/// How the input turns into arguments.
enum Mode {
    /// Blank-separated words (quotes and backslashes group), `chunk` words per run.
    Words { chunk: usize },
    /// Blank-separated words, `lines` input lines per run (`-L`).
    Lines { lines: usize },
    /// Each input line is one argument, substituted for `replace` (`-I`).
    Replace { replace: String },
    /// Items split on one delimiter, no quote processing (`-0`, `-d`).
    Delimited { delim: char, chunk: usize },
}

/// What `xargs` runs: `command` once per entry of `runs` (its arguments, base arguments
/// first), echoing each command line to stderr when `verbose` (`-t`).
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub command: String,
    pub runs: Vec<Vec<String>>,
    pub verbose: bool,
}

/// `xargs`'s options and input as the runs they make, for a runner of any command (the
/// shell's `xargs`, which runs functions, builtins and programs). Input is split on blanks
/// and newlines (quotes and backslashes group words), on `NUL` with `-0`, or on one
/// character with `-d`; with no input the command runs once unless `-r` (or `-I`).
pub fn plan(args: &[String], stdin: Option<&[u8]>) -> Result<Plan, UtilError> {
    const SPEC: &[Flag] = &[
        val("n", 'n', "max-args"),
        val("L", 'L', "max-lines"),
        val("I", 'I', ""),
        val("d", 'd', "delimiter"),
        sw("0", '0', "null"),
        sw("r", 'r', "no-run-if-empty"),
        sw("t", 't', "verbose"),
    ];
    // Options end at the command: `xargs grep -n x` gives `-n` to grep.
    let split = options_end(args);
    let p = parse(&args[..split], SPEC, false)?;
    let Some(data) = stdin else {
        return Err(UtilError::usage("xargs reads piped input only"));
    };
    let words = match args.get(split).map(String::as_str) {
        Some("--") => &args[split + 1..],
        _ => &args[split..],
    };
    let (command, base): (String, Vec<String>) = match words.split_first() {
        Some((command, rest)) => (command.clone(), rest.to_vec()),
        None => ("echo".to_string(), Vec::new()),
    };
    let count = |what: &str, text: &str| -> Result<usize, UtilError> {
        match parse_usize(what, text)? {
            0 => Err(UtilError::usage(format!("{what} must be greater than 0"))),
            n => Ok(n),
        }
    };
    let chunk = match p.get("n") {
        Some(n) => count("max args", n)?,
        None => usize::MAX,
    };
    let delim = match (p.get("d"), p.has("0")) {
        (Some(_), true) => return Err(UtilError::usage("-0 and -d cannot be combined")),
        (Some(d), false) => Some(parse_delimiter(d)?),
        (None, true) => Some('\0'),
        (None, false) => None,
    };
    let mode = match (p.get("I"), p.get("L"), delim) {
        (Some(replace), _, None) => Mode::Replace {
            replace: replace.to_string(),
        },
        (Some(_), _, Some(_)) => {
            return Err(UtilError::usage("-I cannot be combined with -0 or -d"));
        }
        (None, Some(n), None) => Mode::Lines {
            lines: count("max lines", n)?,
        },
        (None, Some(_), Some(_)) => {
            return Err(UtilError::usage("-L cannot be combined with -0 or -d"));
        }
        (None, None, Some(delim)) => Mode::Delimited { delim, chunk },
        (None, None, None) => Mode::Words { chunk },
    };
    let text = String::from_utf8_lossy(data);
    let runs = build_runs(&text, &mode, &base, p.has("r"))?;
    Ok(Plan {
        command,
        runs,
        verbose: p.has("t"),
    })
}

/// Where xargs' own options end: at `--` or the first word that is not an option or an
/// option's value.
fn options_end(args: &[String]) -> usize {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-n" | "-L" | "-I" | "-d" | "--max-args" | "--max-lines" | "--delimiter" => i += 2,
            "--" => return i,
            other if other.starts_with('-') && other.len() > 1 => i += 1,
            _ => return i,
        }
    }
    args.len()
}

/// `xargs [-n N] [-L N] [-I STR] [-d DELIM] [-0] [-r] [-t] [UTILITY [ARG...]]`
///
/// The utility must be one of this crate's and runs with empty standard input (see
/// [`plan`]). Like GNU xargs, a utility that exits 1-125 makes xargs exit 123 after the
/// remaining runs.
pub fn xargs(args: &[String], stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    let plan = plan(args, stdin)?;
    if !crate::is_supported(&plan.command) {
        return Err(UtilError::usage(format!(
            "unsupported utility `{}` (only this crate's utilities run without a process)",
            plan.command
        )));
    }
    let mut state = Runs {
        command: &plan.command,
        cwd,
        verbose: plan.verbose,
        stdout: Vec::new(),
        stderr: String::new(),
        failed: false,
        stopped: false,
        truncated: false,
    };
    for argv in &plan.runs {
        state.run(argv);
        if state.stopped {
            break;
        }
    }
    let code = if state.stopped {
        124
    } else if state.failed {
        123
    } else {
        0
    };
    let mut result = UtilOutput::with_code(state.stdout, code);
    result.stderr = state.stderr;
    result.truncated = state.truncated;
    Ok(result)
}

/// The argument vector of every run.
fn build_runs(
    text: &str,
    mode: &Mode,
    base: &[String],
    no_run_if_empty: bool,
) -> Result<Vec<Vec<String>>, UtilError> {
    let with = |extra: &[String]| -> Vec<String> {
        let mut argv = base.to_vec();
        argv.extend_from_slice(extra);
        argv
    };
    let runs: Vec<Vec<String>> = match mode {
        Mode::Words { chunk } => {
            let words = split_words(text, true)?;
            words.chunks((*chunk).max(1)).map(with).collect()
        }
        Mode::Delimited { delim, chunk } => {
            let mut items: Vec<String> = text.split(*delim).map(String::from).collect();
            // The delimiter ends the last item; what follows it is not one.
            if items.last().is_some_and(String::is_empty) {
                items.pop();
            }
            items.chunks((*chunk).max(1)).map(with).collect()
        }
        Mode::Lines { lines } => {
            let mut per_line = Vec::new();
            for line in text.split('\n') {
                let words = split_words(line, true)?;
                if !words.is_empty() {
                    per_line.push(words);
                }
            }
            per_line
                .chunks(*lines)
                .map(|group| with(&group.concat()))
                .collect()
        }
        Mode::Replace { replace } => {
            let mut runs = Vec::new();
            for line in text.split('\n') {
                let item = split_words(line, false)?;
                let Some(item) = item.first() else { continue };
                runs.push(base.iter().map(|a| a.replace(replace, item)).collect());
            }
            // With -I no input means no run, whatever -r says.
            return Ok(runs);
        }
    };
    if runs.is_empty() && !no_run_if_empty {
        return Ok(vec![base.to_vec()]);
    }
    Ok(runs)
}

fn parse_delimiter(text: &str) -> Result<char, UtilError> {
    let mut chars = text.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(c), None, _) => Ok(c),
        (Some('\\'), Some(e), None) => match e {
            'n' => Ok('\n'),
            't' => Ok('\t'),
            'r' => Ok('\r'),
            '0' => Ok('\0'),
            '\\' => Ok('\\'),
            other => Err(UtilError::usage(format!("invalid delimiter '\\{other}'"))),
        },
        _ => Err(UtilError::usage(format!(
            "delimiter '{text}' must be a single character"
        ))),
    }
}

struct Runs<'a> {
    command: &'a str,
    cwd: &'a Path,
    verbose: bool,
    stdout: Vec<u8>,
    stderr: String,
    failed: bool,
    stopped: bool,
    truncated: bool,
}

impl Runs<'_> {
    fn run(&mut self, argv: &[String]) {
        if self.verbose {
            let mut line = self.command.to_string();
            for arg in argv {
                line.push(' ');
                line.push_str(arg);
            }
            self.stderr.push_str(&line);
            self.stderr.push('\n');
        }
        // Like xargs, the utility reads an empty standard input, not ours.
        let out = crate::run(self.command, argv, Some(&[]), self.cwd);
        self.stderr.push_str(&out.stderr);
        self.truncated |= out.truncated;
        if self.stdout.len() + out.stdout.len() > MAX_OUTPUT_BYTES {
            self.truncated = true;
            self.stderr
                .push_str("xargs: output limit reached, remaining runs skipped\n");
            self.stopped = true;
            return;
        }
        self.stdout.extend_from_slice(&out.stdout);
        match out.code {
            0 => {}
            255 => self.stopped = true,
            _ => self.failed = true,
        }
    }
}

/// Split on blanks (or, without `split_on_blank`, trim leading blanks only), honouring
/// quotes and backslashes.
fn split_words(text: &str, split_on_blank: bool) -> Result<Vec<String>, UtilError> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if split_on_blank {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                } else if !current.is_empty() {
                    current.push(c);
                }
            }
            '\'' => loop {
                match chars.next() {
                    Some('\'') => break,
                    Some(q) => current.push(q),
                    None => return Err(UtilError::usage("unmatched single quote in input")),
                }
            },
            '"' => loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => {
                        if let Some(&n) = chars.peek()
                            && matches!(n, '"' | '\\')
                        {
                            current.push(n);
                            chars.next();
                        } else {
                            current.push('\\');
                        }
                    }
                    Some(q) => current.push(q),
                    None => return Err(UtilError::usage("unmatched double quote in input")),
                }
            },
            '\\' => {
                if let Some(n) = chars.next() {
                    current.push(n);
                }
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

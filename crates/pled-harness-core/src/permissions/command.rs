//! Shell-command side of the permission rules: what a `bash:` pattern is and
//! how it meets a command line.
//!
//! Allow is strict: the line is parsed with `pled_harness_risk::shell`, and every
//! simple command it runs must be plain (no assignments in front, no
//! redirection other than descriptor copies and `/dev/null`, no
//! here-documents) and start with the words of some allow rule, compared
//! literally (`/usr/bin/x` is not `x`). A line with a substitution or grammar
//! the parser cannot follow is never allowed by a rule, and a command prefix
//! never lifts a line that hands a command to another program (the shared
//! [`pled_harness_risk::runners`] table) or has a computed word. Grants offer a
//! prefix only for the allowlisted subcommands in [`PREFIX_ALLOWLIST`], the
//! exact command otherwise.
//!
//! Deny is loose: it looks at every argv `pled_harness_risk::invocations` finds
//! (wrappers, `sh -c`, here-documents fed to a shell, `xargs`, `find -exec`,
//! substitutions; version-control calls also as their resolved subcommand),
//! compares the program by basename (or by file, for a rule program with
//! `/`), and answers "maybe" for anything it cannot rule out: arguments
//! supplied at runtime (`xargs`), aliases, computed words, options before the
//! subcommand, and any line that hands a command to another program. Deny
//! rules are a best-effort guard rail that fails closed to a prompt; they are
//! not a sandbox (see [`super::rules`]).

use std::path::Path;

use pled_harness_risk::shell::{Redirect, Script, SimpleCommand};
use pled_harness_risk::tokenize::Token;
use pled_harness_risk::{Argv, Invocations, is_computed_word};

use super::rules::{Hit, Pattern, RuleError, fold_parents};

/// Characters a rule word may not contain: quoting, expansion, glob and
/// grammar syntax. A rule word stands for one literal shell word.
const SHELL_SYNTAX: &[char] = &[
    '$', '`', ';', '&', '|', '<', '>', '(', ')', '{', '}', '[', ']', '*', '?', '\'', '"', '\\',
    '#', '!', '~',
];

/// `WORD WORD … [*]`.
pub(crate) fn pattern(text: &str) -> Result<Pattern, RuleError> {
    let mut words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let rest = words.last().is_some_and(|last| last == "*");
    if rest {
        words.pop();
    }
    if words.is_empty() {
        return if rest {
            Ok(Pattern::Any)
        } else {
            Err(RuleError::EmptyPattern)
        };
    }
    for (index, word) in words.iter().enumerate() {
        // `NAME=value` in front of a program is an assignment, not a program.
        if !literal_word(word) || (index == 0 && word.contains('=')) {
            return Err(RuleError::Word(word.clone()));
        }
    }
    Ok(Pattern::Command { words, rest })
}

fn literal_word(word: &str) -> bool {
    !word.is_empty()
        && !word
            .chars()
            .any(|c| SHELL_SYNTAX.contains(&c) || c.is_control() || c.is_whitespace())
}

/// Every simple command of `command` is plain and matches one of `prefixes`.
/// A command prefix (`rest`) lifts only a line it can vouch for
/// ([`prefix_may_lift`]); an exact rule still matches the exact line it names
/// (its words are literal, so it never matches a computed word).
pub(crate) fn allowed(command: &str, prefixes: &[(&[String], bool)]) -> bool {
    let script = pled_harness_risk::shell::parse(command);
    if !script.unresolved.is_empty() || script.substitutions > 0 || script.commands.is_empty() {
        return false;
    }
    let no_prefix = prefixes.iter().any(|(_, rest)| *rest) && !prefix_may_lift(command, &script);
    script.commands.iter().all(|simple| {
        plain(simple)
            && prefixes
                .iter()
                .filter(|(_, rest)| !(no_prefix && *rest))
                .any(|(words, rest)| starts_with(&simple.words, words, *rest))
    })
}

/// Whether a command prefix may cover `command` (parsed as `script`): the
/// prefix's `*` stands for arguments the user never saw, so it never covers
/// - an opaque line, one that hands a command to another program or splices
///   words in at run time (`git grep -O…`, `docker compose exec`, `cargo test
///   --config …`);
/// - a word the shell computes (an expansion, `$IFS`, a glob, a brace
///   pattern): `git push origin ${U:---receive-pack=x}` expands to an option
///   that names a command, which no reading of the line sees.
fn prefix_may_lift(command: &str, script: &Script) -> bool {
    let computed = script
        .commands
        .iter()
        .flat_map(|simple| &simple.words)
        .any(|word| is_computed_word(&word.text));
    !computed && !pled_harness_risk::invocations(command).opaque
}

/// No assignment in front, a program, and only redirections that neither
/// open a file nor feed standard input.
fn plain(simple: &SimpleCommand) -> bool {
    simple.assignments.is_empty() && !simple.words.is_empty() && simple.redirects.iter().all(quiet)
}

fn quiet(redirect: &Redirect) -> bool {
    match &redirect.target {
        // A descriptor copy (`2>&1`, `>&2`, `<&-`).
        None => true,
        Some(target) => {
            redirect.writes()
                && !redirect.reads_stdin()
                && pled_harness_risk::paths::is_safe_redirect_sink(&target.text)
        }
    }
}

/// `words` begins with `prefix`, literally; `rest` lets any arguments follow.
fn starts_with(words: &[Token], prefix: &[String], rest: bool) -> bool {
    let length_ok = if rest {
        words.len() >= prefix.len()
    } else {
        words.len() == prefix.len()
    };
    length_ok
        && words
            .iter()
            .zip(prefix)
            .all(|(word, want)| word.text == *want)
}

/// The deny hit of `words`/`rest` over every argv of every command; relative
/// program paths in the rule resolve against `cwd`.
pub(crate) fn deny_hit(words: &[String], rest: bool, lines: &[Invocations], cwd: &Path) -> Hit {
    let mut hit = Hit::No;
    for line in lines {
        for argv in &line.argvs {
            match argv_hit(words, rest, argv, cwd) {
                Hit::Yes => return Hit::Yes,
                Hit::Maybe => hit = Hit::Maybe,
                Hit::No => {}
            }
        }
        if line.opaque {
            hit = Hit::Maybe;
        }
    }
    hit
}

fn argv_hit(words: &[String], rest: bool, argv: &Argv, cwd: &Path) -> Hit {
    let (Some(program), Some(want_program)) = (argv.words.first(), words.first()) else {
        return Hit::No;
    };
    match program_hit(want_program, program, cwd) {
        Hit::Yes => {}
        other @ (Hit::Maybe | Hit::No) => return other,
    }
    let args = &argv.words[1..];
    let want = &words[1..];
    let length_ok = if rest {
        args.len() >= want.len()
    } else {
        args.len() == want.len()
    };
    if length_ok && args.iter().zip(want).all(|(arg, w)| arg == w) {
        return Hit::Yes;
    }
    // Words may be added at runtime (`xargs`, an alias); a computed argument
    // may expand to the denied words; options may sit between the program and
    // its subcommand.
    let computed = args.iter().any(|arg| is_computed_word(arg));
    if argv.loose || (computed && (!want.is_empty() || !rest)) || is_subsequence(want, args) {
        return Hit::Maybe;
    }
    Hit::No
}

/// Whether `program` (as the line has it) is the rule's program. A rule
/// program without `/` names a command and matches by basename; one with `/`
/// names a file, matched by path (relative to `cwd`, symlinks resolved).
fn program_hit(want: &str, program: &str, cwd: &Path) -> Hit {
    if is_computed_word(program) {
        return Hit::Maybe;
    }
    let base = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    if !want.contains('/') {
        return if base(program) == want {
            Hit::Yes
        } else {
            Hit::No
        };
    }
    if !program.contains('/') {
        // Looked up on PATH, which may lead to the rule's file.
        return if program == base(want) {
            Hit::Maybe
        } else {
            Hit::No
        };
    }
    let resolve = |path: &str| fold_parents(&cwd.join(path));
    let (want_path, path) = (resolve(want), resolve(program));
    let same = want_path == path
        || pled_harness_tools::canonicalize_best_effort(&want_path)
            == pled_harness_tools::canonicalize_best_effort(&path);
    if same {
        Hit::Yes
    } else if base(want) == base(program) {
        // A `cd` earlier on the line may make them one file.
        Hit::Maybe
    } else {
        Hit::No
    }
}

fn is_subsequence(want: &[String], args: &[String]) -> bool {
    let mut args = args.iter();
    want.iter().all(|w| args.any(|arg| arg == w))
}

/// The only `(program, subcommand)` pairs offered a command-prefix grant
/// (`bash:PROGRAM SUBCOMMAND *`): subcommands that do not run a command, file
/// or code the caller names on the line. Everything else is offered the exact
/// command only. Kept conservative on purpose:
/// - left out are subcommands that run a handed-over command (`docker exec`,
///   `npm exec`, `git rebase`), wrap or group other subcommands (`docker
///   compose`, `docker container`, `podman machine`), run a project script or
///   binary by name (`cargo run`, `go run`, `npm run`, `yarn <script>`), or
///   persist settings that run later (`git config`);
/// - left out are tools without subcommands (`pytest`, `eslint`, `mypy`,
///   `prettier`): their options load caller-chosen config, plugins or modules,
///   which are code;
/// - left out are subcommands whose operands name what runs: `make GOAL`
///   (`make test deploy` runs the `deploy` recipe too) and `npm|pnpm install`
///   (`npm install PKG` fetches PKG and runs its lifecycle scripts);
/// - an option of an allowlisted subcommand that names a command (`git grep
///   -O`, `cargo test --config`, `go test -exec`, `npm test --script-shell`,
///   `npm test --prefix DIR`) is caught by the shared [`pled_harness_risk::runners`]
///   table: such a line is opaque, and a prefix rule never lifts an opaque
///   line, nor one with a computed word (see [`prefix_may_lift`]).
pub(crate) const PREFIX_ALLOWLIST: &[(&str, &str)] = &[
    ("git", "status"),
    ("git", "log"),
    ("git", "diff"),
    ("git", "show"),
    ("git", "add"),
    ("git", "commit"),
    ("git", "switch"),
    ("git", "checkout"),
    ("git", "restore"),
    ("git", "fetch"),
    ("git", "pull"),
    ("git", "push"),
    ("git", "branch"),
    ("git", "tag"),
    ("git", "stash"),
    ("git", "blame"),
    ("git", "grep"),
    ("git", "reset"),
    ("cargo", "build"),
    ("cargo", "check"),
    ("cargo", "test"),
    ("cargo", "fmt"),
    ("cargo", "clippy"),
    ("cargo", "doc"),
    ("cargo", "bench"),
    ("cargo", "tree"),
    ("cargo", "metadata"),
    ("cargo", "clean"),
    ("go", "build"),
    ("go", "test"),
    ("go", "vet"),
    ("go", "fmt"),
    ("go", "mod"),
    ("npm", "test"),
    ("npm", "ci"),
    ("npm", "ls"),
    ("npm", "outdated"),
    ("pnpm", "test"),
    ("pnpm", "ls"),
    ("pnpm", "outdated"),
    ("yarn", "test"),
    ("yarn", "install"),
    ("yarn", "list"),
    ("yarn", "outdated"),
    ("uv", "sync"),
    ("uv", "lock"),
    ("ruff", "check"),
    ("ruff", "format"),
];

fn base_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// The grant offered for a plain one-command line: `bash:PROGRAM SUBCOMMAND *`
/// for a pair on [`PREFIX_ALLOWLIST`] when that prefix may cover the line
/// itself ([`prefix_may_lift`]), else the exact command. A line with a word
/// that is not literal gets none.
pub(crate) fn suggest(command: &str) -> Option<String> {
    let script = pled_harness_risk::shell::parse(command);
    if !script.unresolved.is_empty() || script.substitutions > 0 {
        return None;
    }
    let [simple] = script.commands.as_slice() else {
        return None;
    };
    if !plain(simple) {
        return None;
    }
    let words: Vec<&str> = simple.words.iter().map(|w| w.text.as_str()).collect();
    let program = words[0];
    if !literal_word(program) || program.contains('=') {
        return None;
    }
    let prefix = words.get(1).copied().filter(|subcommand| {
        PREFIX_ALLOWLIST.contains(&(base_name(program), *subcommand))
            && prefix_may_lift(command, &script)
    });
    match prefix {
        Some(subcommand) => Some(format!("bash:{program} {subcommand} *")),
        None => words
            .iter()
            .all(|word| literal_word(word))
            .then(|| format!("bash:{}", words.join(" "))),
    }
}

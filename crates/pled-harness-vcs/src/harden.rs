//! Keeping a repository's own configuration from starting programs while pled
//! reads it. Every `git` this crate runs goes through [`full_args`], and the
//! patch-making commands are built with [`subcommand`].

/// Config that stops a repository's own settings from starting a program while
/// pled reads it. The repository may not be ours (a checkout, an unpacked
/// archive, a directory someone else wrote): `core.fsmonitor` names a command
/// that `status`/`diff` run to ask which files changed, and `core.hooksPath` a
/// directory of hooks. Neither is wanted for a read; both are switched off for
/// every invocation. The program-running settings of `diff`/`show` are shut by
/// [`subcommand`]. Not covered, because git offers no switch: a `filter.<name>`
/// clean filter that `.gitattributes` assigns to a path being compared.
const NO_EXEC_CONFIG: &[&str] = &["core.hooksPath=/dev/null", "core.fsmonitor=false"];

/// `git <sub> --no-ext-diff --no-textconv <rest>`: the output of a patch-making
/// command must not come from `diff.external` or a `diff.<driver>.textconv`
/// program (both read from the repository's config).
pub(crate) fn subcommand(sub: &str, rest: impl IntoIterator<Item = String>) -> Vec<String> {
    [sub, "--no-ext-diff", "--no-textconv"]
        .map(String::from)
        .into_iter()
        .chain(rest)
        .collect()
}

/// `args` behind a `-c` for each of [`NO_EXEC_CONFIG`] (global options go first).
pub(crate) fn full_args(args: &[String]) -> Vec<String> {
    NO_EXEC_CONFIG
        .iter()
        .flat_map(|setting| ["-c".to_string(), (*setting).to_string()])
        .chain(args.iter().cloned())
        .collect()
}

// The tripwire is a POSIX sh script with an exec bit, so these run on Unix only.
#[cfg(all(test, unix))]
#[path = "harden_tests.rs"]
mod harden_tests;

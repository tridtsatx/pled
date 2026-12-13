//! Word lists of the JavaScript package managers: npm-style options that name
//! a command or another package directory, and the subcommands pnpm, yarn and
//! bun know (any other name runs a command, a script or a dependency's
//! binary; see `Runner::known_subs`).

use super::Takes;

/// npm-style config options that name a command, a program or code.
pub(super) const NPM_COMMAND_OPTIONS: &[(&str, Takes)] = &[
    ("script-shell", Takes::Program),
    ("shell", Takes::Program),
    ("editor", Takes::Program),
    ("browser", Takes::Program),
    ("git", Takes::Program),
    ("viewer", Takes::Program),
    ("node-gyp", Takes::Program),
    ("call", Takes::Grammar),
    ("node-options", Takes::Code),
    ("onload-script", Takes::Code),
];

/// npm-style options that pick another package directory or config file.
pub(super) const NPM_PLACES: &[&str] = &[
    "prefix",
    "dir",
    "cwd",
    "userconfig",
    "globalconfig",
    "use-yarnrc",
];

/// pnpm commands that neither run a handed-over command nor fall back to one.
pub(super) const PNPM_KNOWN: &[&str] = &[
    "add",
    "audit",
    "bin",
    "cache",
    "config",
    "c",
    "dedupe",
    "deploy",
    "doctor",
    "env",
    "fetch",
    "help",
    "import",
    "init",
    "install",
    "i",
    "install-test",
    "it",
    "licenses",
    "link",
    "ln",
    "list",
    "ls",
    "la",
    "ll",
    "outdated",
    "pack",
    "patch",
    "patch-commit",
    "patch-remove",
    "prune",
    "publish",
    "rebuild",
    "rb",
    "remove",
    "rm",
    "uninstall",
    "un",
    "uni",
    "root",
    "run",
    "run-script",
    "start",
    "store",
    "test",
    "t",
    "tst",
    "unlink",
    "update",
    "up",
    "upgrade",
    "why",
];

/// yarn commands that neither run a handed-over command nor a binary. `run`
/// and an unknown name run a script *or a dependency's binary*, so they are
/// left out.
pub(super) const YARN_KNOWN: &[&str] = &[
    "add",
    "audit",
    "autoclean",
    "bin",
    "cache",
    "check",
    "dedupe",
    "help",
    "import",
    "info",
    "install",
    "licenses",
    "link",
    "list",
    "login",
    "logout",
    "outdated",
    "owner",
    "pack",
    "publish",
    "rebuild",
    "remove",
    "tag",
    "team",
    "test",
    "unlink",
    "upgrade",
    "up",
    "version",
    "why",
];

/// bun commands that neither run a handed-over command nor a file, script or
/// binary (`run` and an unknown name do).
pub(super) const BUN_KNOWN: &[&str] = &[
    "add",
    "a",
    "audit",
    "build",
    "help",
    "info",
    "install",
    "i",
    "link",
    "outdated",
    "patch",
    "patch-commit",
    "pm",
    "publish",
    "remove",
    "rm",
    "test",
    "unlink",
    "update",
    "upgrade",
    "why",
];

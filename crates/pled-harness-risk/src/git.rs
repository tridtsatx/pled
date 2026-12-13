//! `git [global options] <subcommand> [args]`: where the subcommand is.
//!
//! Global options come before the subcommand and some take a value (`-C
//! <path>`, `-c <name>=<value>`), so "the first word that is not a flag" is not
//! the subcommand: in `git -C log commit -am x` it is `commit`.

use crate::handover::{self, Handed};

mod config;

use config::key_runs_command;
pub(crate) use config::{command_in_config, config_writes};

/// Global options that take a value, attached with `=` or as the next word.
const VALUE_OPTIONS: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
    "--config-env",
    "--list-cmds",
];

/// Global options without a value (`--exec-path` takes an optional `=path`).
const FLAG_OPTIONS: &[&str] = &[
    "-p",
    "-P",
    "--paginate",
    "--no-pager",
    "--bare",
    "--no-replace-objects",
    "--no-lazy-fetch",
    "--no-optional-locks",
    "--no-advice",
    "--literal-pathspecs",
    "--glob-pathspecs",
    "--noglob-pathspecs",
    "--icase-pathspecs",
    "--exec-path",
    "--html-path",
    "--man-path",
    "--info-path",
    "--version",
    "-v",
    "--help",
    "-h",
];

/// Subcommands built into the version-control tool. A name outside this list
/// may be an alias from the user's own config (aliases cannot shadow these)
/// or a `git-<name>` program from `PATH`, so its real command is unknown.
pub(crate) const GIT_BUILTINS: &[&str] = &[
    "add",
    "am",
    "annotate",
    "apply",
    "archive",
    "bisect",
    "blame",
    "branch",
    "bugreport",
    "bundle",
    "cat-file",
    "check-attr",
    "check-ignore",
    "check-mailmap",
    "check-ref-format",
    "checkout",
    "checkout-index",
    "cherry",
    "cherry-pick",
    "citool",
    "clean",
    "clone",
    "column",
    "commit",
    "commit-graph",
    "commit-tree",
    "config",
    "count-objects",
    "credential",
    "describe",
    "diagnose",
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "difftool",
    "fast-export",
    "fast-import",
    "fetch",
    "fetch-pack",
    "filter-branch",
    "fmt-merge-msg",
    "for-each-ref",
    "for-each-repo",
    "format-patch",
    "fsck",
    "gc",
    "get-tar-commit-id",
    "grep",
    "gui",
    "hash-object",
    "help",
    "hook",
    "index-pack",
    "init",
    "instaweb",
    "interpret-trailers",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "maintenance",
    "merge",
    "merge-base",
    "merge-file",
    "merge-index",
    "merge-tree",
    "mergetool",
    "mktag",
    "mktree",
    "multi-pack-index",
    "mv",
    "name-rev",
    "notes",
    "pack-objects",
    "pack-refs",
    "prune",
    "prune-packed",
    "pull",
    "push",
    "range-diff",
    "read-tree",
    "rebase",
    "reflog",
    "remote",
    "repack",
    "replace",
    "request-pull",
    "rerere",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "rm",
    "send-email",
    "send-pack",
    "shortlog",
    "show",
    "show-branch",
    "show-index",
    "show-ref",
    "sparse-checkout",
    "stage",
    "stash",
    "status",
    "stripspace",
    "submodule",
    "switch",
    "symbolic-ref",
    "tag",
    "unpack-file",
    "unpack-objects",
    "update-index",
    "update-ref",
    "update-server-info",
    "var",
    "verify-commit",
    "verify-pack",
    "verify-tag",
    "version",
    "whatchanged",
    "worktree",
    "write-tree",
];

/// filter-branch options whose value is a shell command line.
const FILTERS: &[&str] = &[
    "tree-filter",
    "index-filter",
    "msg-filter",
    "env-filter",
    "commit-filter",
    "parent-filter",
    "tag-name-filter",
];

/// A parsed `git` invocation (the words after `git`).
#[derive(Debug, Default)]
pub(crate) struct GitCall<'a> {
    /// `(option, value)` for each global option, values included.
    pub(crate) globals: Vec<(&'a str, Option<&'a str>)>,
    pub(crate) subcommand: Option<&'a str>,
    /// The words after the subcommand.
    pub(crate) args: Vec<&'a str>,
    /// A global option this table does not know.
    pub(crate) unknown: Option<&'a str>,
}

impl<'a> GitCall<'a> {
    pub(crate) fn parse(words: &[&'a str]) -> Self {
        let mut call = GitCall::default();
        let mut index = 0;
        while let Some(&word) = words.get(index) {
            index += 1;
            if !word.starts_with('-') {
                call.subcommand = Some(word);
                call.args = words[index..].to_vec();
                return call;
            }
            let (name, attached) = match word.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value)),
                _ => (word, None),
            };
            if VALUE_OPTIONS.contains(&name) {
                let value = attached.or_else(|| {
                    index += 1;
                    words.get(index - 1).copied()
                });
                call.globals.push((name, value));
            } else if FLAG_OPTIONS.contains(&name) {
                call.globals.push((name, attached));
            } else {
                // `-C<path>` / `-c<name=value>` attached forms.
                match (word.get(..2), word.get(2..)) {
                    (Some(short @ ("-C" | "-c")), Some(value)) if !value.is_empty() => {
                        call.globals.push((short, Some(value)));
                    }
                    _ => {
                        call.unknown = Some(word);
                        return call;
                    }
                }
            }
        }
        call
    }

    /// Values of `-c name=value` overrides.
    pub(crate) fn config_overrides(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.globals
            .iter()
            .filter(|(option, _)| *option == "-c")
            .filter_map(|(_, value)| *value)
    }

    /// Whether the call is only `--version` / `--help`.
    pub(crate) fn only_asks_version(&self) -> bool {
        self.subcommand.is_none()
            && self.unknown.is_none()
            && self
                .globals
                .iter()
                .any(|(option, _)| matches!(*option, "--version" | "-v" | "--help" | "-h"))
    }
}

/// What a `git` call (the words after `git`) hands over, for the risk gate:
/// `None` when it runs no command handed to it, else what it runs
/// ([`Handed::Unreadable`] where the command is not on the line). The single
/// place git's rows of [`crate::runners`] live:
/// - a subcommand that is no builtin (an alias, or `git-<name>` from `PATH`);
/// - `submodule foreach`, `bisect run`, `send-email` and `instaweb` (they
///   take sendmail / smtp / httpd / browser commands), any `filter-branch`
///   filter;
/// - an option that takes a command line, in any spelling git accepts:
///   `rebase -x/--exec`, `difftool -x/--extcmd`, `difftool|mergetool
///   -t/--tool` (the tool's command comes from config), `grep
///   -O/--open-files-in-pager`, `fetch|pull|ls-remote|clone --upload-pack`
///   (`clone -u`), `clone --template|-c/--config`, `push
///   --receive-pack|--exec`, `archive --exec`;
/// - a `-c include.path=…` (a config file of its own) or a `--config-env`
///   command setting (its value comes from the environment at run time).
///
/// git resolves abbreviated long options and splits clustered short options,
/// so the match does too (`--exe` is `--exec`, `-ix` carries `-x`).
pub(crate) fn handover(args: &[&str]) -> Option<Vec<Handed>> {
    let call = GitCall::parse(args);
    let mut handed = Vec::new();
    let mut hands_over = false;
    if call
        .globals
        .iter()
        .any(|(option, value)| config_hands_over(option, *value))
    {
        hands_over = true;
        handed.push(Handed::Unreadable);
    }
    if let Some(subcommand) = call.subcommand
        && let Some(more) = subcommand_handover(subcommand, &call.args)
    {
        hands_over = true;
        handed.extend(more);
    }
    hands_over.then_some(handed)
}

fn subcommand_handover(subcommand: &str, args: &[&str]) -> Option<Vec<Handed>> {
    if !GIT_BUILTINS.contains(&subcommand) {
        return Some(vec![Handed::Unreadable]);
    }
    let after = |word: &str| {
        args.iter()
            .position(|arg| *arg == word)
            .map(|at| &args[at + 1..])
    };
    match subcommand {
        // `submodule [--quiet] foreach [--recursive] COMMAND…`: one shell line.
        "submodule" => after("foreach").map(|rest| {
            let skip = rest
                .iter()
                .take_while(|arg| matches!(**arg, "--recursive" | "-q" | "--quiet"))
                .count();
            handover::joined(&rest[skip..])
        }),
        "bisect" => after("run").map(handover::argv),
        "send-email" | "instaweb" => Some(vec![Handed::Unreadable]),
        "filter-branch" => option_commands(args, FILTERS, "", false),
        "rebase" => option_commands(args, &["exec"], "x", false),
        // The tool's command line comes from config.
        "difftool" if has_option(args, &["tool"], "t") => Some(vec![Handed::Unreadable]),
        "difftool" => option_commands(args, &["extcmd"], "x", true),
        "mergetool" | "grep" => {
            let (longs, short) = match subcommand {
                "mergetool" => (&["tool"][..], "t"),
                _ => (&["open-files-in-pager"][..], "O"),
            };
            has_option(args, longs, short).then(|| vec![Handed::Unreadable])
        }
        "fetch" | "pull" | "ls-remote" => option_commands(args, &["upload-pack"], "", true),
        // A template's hooks, or settings that persist in the new repository.
        "clone" if has_option(args, &["template", "config"], "c") => Some(vec![Handed::Unreadable]),
        "clone" => option_commands(args, &["upload-pack"], "u", true),
        "push" => option_commands(args, &["receive-pack", "exec"], "", true),
        "archive" => option_commands(args, &["exec"], "", true),
        _ => None,
    }
}

/// The command lines given to the options `longs` / `shorts` (see
/// [`has_option`]), each as a script (`fed`: git appends arguments to it);
/// `None` when no such option is present. An option whose value cannot be
/// found is unreadable.
fn option_commands(args: &[&str], longs: &[&str], shorts: &str, fed: bool) -> Option<Vec<Handed>> {
    let mut handed = Vec::new();
    for (at, arg) in args.iter().enumerate() {
        let next = args.get(at + 1).copied();
        let value = match arg.strip_prefix("--") {
            Some(long) => {
                let (name, attached) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (long, None),
                };
                if name.is_empty() || !longs.iter().any(|full| full.starts_with(name)) {
                    continue;
                }
                attached.or(next)
            }
            None => {
                let Some(cluster) = arg.strip_prefix('-') else {
                    continue;
                };
                let Some(offset) = cluster.find(|c: char| shorts.contains(c)) else {
                    continue;
                };
                let attached = &cluster[offset + 1..];
                if attached.is_empty() {
                    next
                } else {
                    Some(attached)
                }
            }
        };
        handed.push(value.map_or(Handed::Unreadable, |v| handover::script(v, fed)));
    }
    (!handed.is_empty()).then_some(handed)
}

/// A global `-c` / `--config-env` setting that runs something no static
/// reading sees: an included config file, or a command setting whose value is
/// read from the environment at run time.
fn config_hands_over(option: &str, value: Option<&str>) -> bool {
    let Some(setting) = value else {
        return false;
    };
    let key = setting
        .split_once('=')
        .map_or(setting, |(key, _)| key)
        .to_ascii_lowercase();
    let includes = key == "include.path" || key.starts_with("includeif.");
    match option {
        "-c" => includes,
        "--config-env" => includes || key_runs_command(&key),
        _ => false,
    }
}

/// An option among `args` named by `longs` (a long option whose name is a
/// prefix of one: git's unique-prefix matching, `--exe`, `--ex=` → `--exec`)
/// or by `shorts` (a short-option cluster carrying one of these letters:
/// `-x`, `-ix`, `-yx`).
fn has_option(args: &[&str], longs: &[&str], shorts: &str) -> bool {
    args.iter().any(|arg| match arg.strip_prefix("--") {
        Some(long) => {
            let name = long.split('=').next().unwrap_or(long);
            !name.is_empty() && longs.iter().any(|full| full.starts_with(name))
        }
        None => arg.strip_prefix('-').is_some_and(|cluster| {
            !cluster.is_empty() && cluster.chars().any(|c| shorts.contains(c))
        }),
    })
}

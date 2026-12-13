//! Programs that run a command handed to them: package runners (`npx`,
//! `uv run`), container and remote shells (`docker exec`, `ssh`),
//! multiplexers (`tmux`), and tools with an option or argument that names a
//! command line (`cargo --config`, `go test -exec`, `make CC=…`).
//!
//! One table, read by both sides of the permission rules and by the risk
//! gate, so they cannot drift:
//! - [`runs_handed_over_command`]: the deny side ([`crate::invocations`])
//!   marks such a line opaque, so a deny rule can never call it clear (fail
//!   closed); the allow side (`pled_harness_core::permissions::command`) never lets
//!   a command-prefix rule lift such a line, and checks its prefix-grant
//!   allowlist against it. Options that pick another project, config or
//!   recipe file (`npm --prefix DIR`, `make -f FILE`) count too: a prefix
//!   would cover code the user never saw;
//! - [`handover`]: the gate rates what such a call runs — the inner command
//!   when the runner's grammar is modelled ([`crate::handover`]), else at
//!   least `Confirm`. Those location options hand no command over, so the
//!   gate rates their lines as usual.
//!
//! `git` rows live in [`crate::git::handover`] (its exec-capable options need
//! git's own option grammar); this module delegates to it, so that function
//! is the single place to edit for git.

use crate::handover::{self, Grammar, Handed};

/// What the value of a command-taking option is, for the risk gate.
#[derive(Clone, Copy)]
enum Takes {
    /// A program, run with arguments added at run time (`rg --pre PROG`,
    /// `go test -exec PROG`, `npm --script-shell PROG`).
    Program,
    /// Code or settings the gate cannot read (`cargo --config`, `make
    /// --eval`, `npm --node-options`).
    Code,
    /// Read by the runner subcommand's own grammar (`npm exec --call CMD`);
    /// on any other subcommand the tool ignores it.
    Grammar,
    /// Go's `-ldflags`: a command only when it names an external linker or
    /// archiver (`-extld=PROG`, `-extar=PROG`, `-extldflags=…`).
    ExtLinker,
}

/// One program's ways of running a handed-over command. Every trigger field
/// is separate; any one makes the call hand a command over.
struct Runner {
    program: &'static str,
    /// Every call runs one (`npx`, `ssh`).
    always: bool,
    /// Subcommands that run one, matched anywhere among the words so global
    /// options or a grouping subcommand before them (`docker compose exec`)
    /// cannot hide them.
    subs: &'static [&'static str],
    /// The tool resolves abbreviated subcommands (`npm exe` runs `npm exec`):
    /// `subs` then match as a non-empty prefix of a subcommand candidate (see
    /// [`subcommand_candidates`], which looks past global options).
    abbrev_subs: bool,
    /// The tool runs a subcommand it does not know as a command or a binary
    /// (`pnpm git push` falls back to `pnpm exec`): unless every subcommand
    /// candidate is one of these, the call hands a command over. Such a tool's
    /// `subs` are matched where its subcommand can stand, like `abbrev_subs`.
    known_subs: Option<&'static [&'static str]>,
    /// Global options known to take a value, so the word after one is not a
    /// subcommand candidate (`bun -e CODE`).
    value_options: &'static [&'static str],
    /// What `always` or a runner subcommand runs, for the gate.
    grammar: Grammar,
    /// Long options whose value is a command line, a program or code.
    options: &'static [(&'static str, Takes)],
    /// Long options and places also match as a unique prefix (getopt_long,
    /// nopt: `--ev` is `--eval`).
    abbrev_options: bool,
    /// Long options may be spelt with one dash (`go test -exec`); the tool has
    /// no short-option clusters.
    single_dash: bool,
    /// Short options (letters of a `-abc` cluster) that take one.
    shorts: &'static [(char, Takes)],
    /// Long options that pick the project, config or recipe file the tool
    /// runs (`npm --prefix DIR`, `make --file FILE`, `go -C DIR`).
    places: &'static [&'static str],
    /// Short options that do (`pnpm -C DIR`, `make -f FILE`).
    place_shorts: &'static str,
    /// A `NAME=value` argument overrides a variable the tool runs as a
    /// command (`make test CC='…'`).
    assignments: bool,
}

const NONE: Runner = Runner {
    program: "",
    always: false,
    subs: &[],
    abbrev_subs: false,
    known_subs: None,
    value_options: &[],
    grammar: handover::unreadable,
    options: &[],
    abbrev_options: false,
    single_dash: false,
    shorts: &[],
    places: &[],
    place_shorts: "",
    assignments: false,
};

const fn always(program: &'static str, grammar: Grammar) -> Runner {
    Runner {
        program,
        always: true,
        grammar,
        ..NONE
    }
}

const fn subs(program: &'static str, subs: &'static [&'static str], grammar: Grammar) -> Runner {
    Runner {
        program,
        subs,
        grammar,
        ..NONE
    }
}

/// Option names that are a prefix of a place yet name an option of their own:
/// an exact name wins over an abbreviation (`npm --global` is not
/// `--globalconfig`).
const EXACT_NAMES: &[&str] = &["global"];

mod js;

use js::{BUN_KNOWN, NPM_COMMAND_OPTIONS, NPM_PLACES, PNPM_KNOWN, YARN_KNOWN};

/// The one table. Programs are matched by basename; `git` is delegated.
const RUNNERS: &[Runner] = &[
    // Package binary runners, process spawners, remote shells, multiplexers.
    always("npx", handover::package_exec),
    always("bunx", handover::package_exec),
    always("pnpx", handover::package_exec),
    always("uvx", handover::uv),
    always("sem", handover::unreadable),
    always("parallel", handover::unreadable),
    always("ssh", handover::ssh),
    always("mosh", handover::unreadable),
    always("sshpass", handover::sshpass),
    always("autossh", handover::ssh),
    always("screen", handover::unreadable),
    always("tmux", handover::unreadable),
    always("nix-shell", handover::nix_shell),
    // JavaScript package managers.
    Runner {
        program: "npm",
        subs: &["exec", "x", "explore"],
        abbrev_subs: true,
        grammar: handover::npm,
        options: NPM_COMMAND_OPTIONS,
        abbrev_options: true,
        places: NPM_PLACES,
        place_shorts: "C",
        ..NONE
    },
    Runner {
        program: "pnpm",
        subs: &["exec", "dlx", "create"],
        known_subs: Some(PNPM_KNOWN),
        grammar: handover::js_runner,
        options: NPM_COMMAND_OPTIONS,
        abbrev_options: true,
        places: NPM_PLACES,
        place_shorts: "C",
        ..NONE
    },
    Runner {
        program: "yarn",
        subs: &["dlx", "exec", "node", "create", "workspace", "workspaces"],
        known_subs: Some(YARN_KNOWN),
        grammar: handover::js_runner,
        options: NPM_COMMAND_OPTIONS,
        abbrev_options: true,
        places: NPM_PLACES,
        ..NONE
    },
    Runner {
        program: "bun",
        subs: &["x", "exec", "create"],
        known_subs: Some(BUN_KNOWN),
        value_options: &["-e", "--eval", "-p", "--print"],
        grammar: handover::js_runner,
        ..NONE
    },
    // Environment / dependency runners.
    Runner {
        program: "uv",
        subs: &["run"],
        grammar: handover::uv,
        options: &[("python", Takes::Program)],
        shorts: &[('p', Takes::Program)],
        places: &["directory", "project", "config-file"],
        ..NONE
    },
    subs("poetry", &["run"], handover::env_run),
    subs("pipenv", &["run"], handover::env_run),
    subs("pdm", &["run"], handover::env_run),
    subs("hatch", &["run"], handover::env_run),
    subs("rye", &["run"], handover::env_run),
    subs("conda", &["run"], handover::env_run),
    subs("mamba", &["run"], handover::env_run),
    subs("micromamba", &["run"], handover::env_run),
    subs("pixi", &["run", "exec"], handover::env_run),
    subs("pipx", &["run"], handover::env_run),
    // Bundler resolves `e`, `ex`, `exe` to `exec`.
    subs("bundle", &["exec", "e", "ex", "exe"], handover::env_run),
    subs("nix", &["run", "shell", "develop"], handover::nix),
    // Containers and orchestration.
    subs(
        "docker",
        &["exec", "run", "create", "debug"],
        handover::container,
    ),
    subs(
        "podman",
        // `ssh` covers `podman machine ssh`; `unshare` runs on the host.
        &["exec", "run", "create", "unshare", "ssh", "runlabel"],
        handover::container,
    ),
    subs("nerdctl", &["exec", "run", "create"], handover::container),
    subs(
        "kubectl",
        &["exec", "run", "debug"],
        handover::after_double_dash,
    ),
    subs(
        "oc",
        &["exec", "run", "debug", "rsh"],
        handover::after_double_dash,
    ),
    subs(
        "vagrant",
        &["ssh", "winrm", "powershell", "docker-exec", "docker-run"],
        handover::unreadable,
    ),
    subs("lxc", &["exec"], handover::after_double_dash),
    subs("incus", &["exec"], handover::after_double_dash),
    // Build tools whose options name a command line, or a project, config or
    // recipe file chosen by the caller.
    Runner {
        program: "cargo",
        options: &[("config", Takes::Code)],
        places: &["manifest-path"],
        ..NONE
    },
    Runner {
        program: "go",
        options: &[
            ("exec", Takes::Program),
            ("toolexec", Takes::Program),
            ("vettool", Takes::Program),
            ("ldflags", Takes::ExtLinker),
        ],
        single_dash: true,
        places: &["overlay", "C"],
        ..NONE
    },
    MAKE,
    Runner {
        program: "gmake",
        ..MAKE
    },
    Runner {
        program: "rg",
        options: &[("pre", Takes::Program)],
        ..NONE
    },
];

const MAKE: Runner = Runner {
    program: "make",
    options: &[("eval", Takes::Code)],
    abbrev_options: true,
    shorts: &[('E', Takes::Code)],
    places: &["file", "makefile", "directory", "include-dir"],
    place_shorts: "fCI",
    assignments: true,
    ..NONE
};

/// Whether `program` (a basename) with `args` runs a command handed to it,
/// which no static reading of the line can see, or runs a project, config or
/// recipe file the line picks. See [`Runner`] for the triggers; `git` is
/// answered by [`crate::git::handover`].
pub fn runs_handed_over_command(program: &str, args: &[&str]) -> bool {
    handover(program, args).is_some()
        || RUNNERS
            .iter()
            .find(|runner| runner.program == program)
            .is_some_and(|runner| names_place(runner, args))
}

/// What `program` with `args` hands over, for the risk gate: `None` when it
/// hands no command over; otherwise each command it runs, as far as the
/// runner's grammar is modelled.
pub(crate) fn handover(program: &str, args: &[&str]) -> Option<Vec<Handed>> {
    if program == "git" {
        return crate::git::handover(args);
    }
    let runner = RUNNERS.iter().find(|runner| runner.program == program)?;
    let mut handed = Vec::new();
    let mut hands_over = runner.always;
    if runner.always {
        handed.extend((runner.grammar)(program, "", args));
    } else if let Some((sub, at)) = runner_subcommand(runner, args) {
        hands_over = true;
        handed.extend(match sub {
            Some(sub) => (runner.grammar)(program, sub, &args[at + 1..]),
            // An abbreviation of more than one runner subcommand.
            None => vec![Handed::Unreadable],
        });
    }
    if let Some(known) = runner.known_subs {
        for at in subcommand_candidates(runner, args) {
            if !known.contains(&args[at]) && !runner.subs.contains(&args[at]) {
                hands_over = true;
                handed.extend(handover::fallback(&args[at..]));
            }
        }
    }
    for (takes, value) in command_options(runner, args) {
        let more = match takes {
            Takes::Program => Some(vec![
                value.map_or(Handed::Unreadable, |v| handover::script(v, true)),
            ]),
            Takes::Code => Some(vec![Handed::Unreadable]),
            Takes::Grammar => Some(Vec::new()),
            Takes::ExtLinker => value
                .filter(|v| v.contains("-ext"))
                .map(|_| vec![Handed::Unreadable]),
        };
        if let Some(more) = more {
            hands_over = true;
            handed.extend(more);
        }
    }
    if runner.assignments {
        for arg in args {
            if let Some((_, value)) = arg.split_once('=')
                && crate::shell::is_assignment(arg)
            {
                hands_over = true;
                // A `$` is a make reference: `$(shell …)` runs code.
                handed.push(if value.contains('$') {
                    Handed::Unreadable
                } else {
                    handover::script(value, false)
                });
            }
        }
    }
    hands_over.then_some(handed)
}

/// The runner subcommand among `args` and where it is; `None` for the name
/// when an abbreviation matches more than one.
fn runner_subcommand(runner: &Runner, args: &[&str]) -> Option<(Option<&'static str>, usize)> {
    // A tool that abbreviates (npm) or falls back to running a binary (pnpm)
    // is matched where its subcommand can stand, found failing closed past
    // global options (a bare `x` later on the line is a package name, not
    // `npm x`); any other tool's subcommand anywhere, so a second-level one
    // (`docker compose exec`) is found.
    if runner.abbrev_subs || runner.known_subs.is_some() {
        return subcommand_candidates(runner, args)
            .into_iter()
            .find_map(|at| {
                let word = args[at];
                let mut matching = runner
                    .subs
                    .iter()
                    .filter(|sub| **sub == word || (runner.abbrev_subs && is_prefix(word, sub)));
                let first = matching.next()?;
                Some((matching.next().is_none().then_some(*first), at))
            });
    }
    args.iter().enumerate().find_map(|(at, arg)| {
        runner
            .subs
            .iter()
            .find(|sub| *sub == arg)
            .map(|sub| (Some(*sub), at))
    })
}

/// `word` is a non-empty prefix of `full`.
fn is_prefix(word: &str, full: &str) -> bool {
    !word.is_empty() && full.starts_with(word)
}

/// The long-option name `arg` spells, if any (`--name`, or `-name` for a
/// single-dash tool), value included.
fn long_option<'a>(runner: &Runner, arg: &'a str) -> Option<&'a str> {
    arg.strip_prefix("--")
        .or_else(|| arg.strip_prefix('-').filter(|_| runner.single_dash))
}

/// Whether option name `name` (as written) spells `option` for `runner`.
fn spells(runner: &Runner, name: &str, option: &str) -> bool {
    name == option
        || (runner.abbrev_options && !EXACT_NAMES.contains(&name) && is_prefix(name, option))
}

/// Every command-taking option among `args`, in any spelling the tool
/// accepts, with its value (attached, or the next word).
fn command_options<'a>(runner: &Runner, args: &[&'a str]) -> Vec<(Takes, Option<&'a str>)> {
    let mut found = Vec::new();
    for (at, arg) in args.iter().enumerate() {
        let next = args.get(at + 1).copied();
        if let Some(long) = long_option(runner, arg) {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            if let Some((_, takes)) = runner
                .options
                .iter()
                .find(|(option, _)| spells(runner, name, option))
            {
                found.push((*takes, attached.or(next)));
            }
        } else if let Some(cluster) = arg.strip_prefix('-').filter(|c| !c.is_empty()) {
            let short = cluster.char_indices().find_map(|(offset, letter)| {
                let (_, takes) = runner.shorts.iter().find(|(s, _)| *s == letter)?;
                Some((*takes, &cluster[offset + letter.len_utf8()..]))
            });
            if let Some((takes, attached)) = short {
                found.push((takes, Some(attached).filter(|a| !a.is_empty()).or(next)));
            }
        }
    }
    found
}

/// Whether `args` carries one of `runner`'s place options.
fn names_place(runner: &Runner, args: &[&str]) -> bool {
    args.iter().any(|arg| match long_option(runner, arg) {
        Some(long) => {
            let name = long.split('=').next().unwrap_or(long);
            runner
                .places
                .iter()
                .any(|place| spells(runner, name, place))
        }
        None => arg.strip_prefix('-').is_some_and(|cluster| {
            !cluster.is_empty() && cluster.chars().any(|c| runner.place_shorts.contains(c))
        }),
    })
}

/// Indices of the words that may be the subcommand, failing closed: the
/// first word that is not an option, and, while the word before may have been
/// an option taking a value (`pnpm --filter app build`), the next one too.
/// The value of one of `runner`'s `value_options` is never a candidate.
fn subcommand_candidates(runner: &Runner, args: &[&str]) -> Vec<usize> {
    let mut candidates = Vec::new();
    let mut maybe_value = false;
    let mut value = false;
    for (at, &arg) in args.iter().enumerate() {
        if std::mem::take(&mut value) {
            continue;
        }
        if arg.starts_with('-') && arg != "-" {
            value = runner.value_options.contains(&arg);
            maybe_value = !value && !arg.contains('=');
            continue;
        }
        candidates.push(at);
        if !maybe_value {
            break;
        }
        maybe_value = false;
    }
    candidates
}

#[cfg(test)]
#[path = "runners_tests.rs"]
mod runners_tests;

//! What a program of the runner table ([`crate::runners`]) runs, for the risk
//! gate: the inner command when the runner's grammar is modelled here, else
//! [`Handed::Unreadable`], which the gate rates at least `Confirm`.
//!
//! Permission rules do not read this: a line that hands a command over is
//! opaque to them whatever it runs. An option a grammar does not know may take
//! a value, so it makes the inner command unreadable instead of guessed.

use crate::wrappers::{self, NO_OPTIONS, Spec};

mod env;

pub(crate) use env::{env_run, uv};

/// One thing a runner call runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Handed {
    /// These words, as a command (`uv run pytest -x`).
    Argv(Vec<String>),
    /// A shell command line. `fed`: the runner adds arguments to it at run
    /// time (`rg --pre CMD`, `git difftool -x CMD`, `go test -exec CMD`).
    Script { source: String, fed: bool },
    /// What runs is not on the line: an interactive shell, a config or a
    /// grammar not modelled here.
    Unreadable,
}

/// A runner's grammar: what `program` runs, given the words after its runner
/// subcommand (`sub`, resolved to its full name) or, for a program that
/// always runs one, after the program (`sub` is empty).
pub(crate) type Grammar = fn(program: &str, sub: &str, after: &[&str]) -> Vec<Handed>;

pub(crate) fn script(source: &str, fed: bool) -> Handed {
    Handed::Script {
        source: source.to_string(),
        fed,
    }
}

/// `words` as a command; none is unreadable (an interactive shell, or a
/// command the runner reads from elsewhere).
pub(crate) fn argv(words: &[&str]) -> Vec<Handed> {
    if words.is_empty() {
        vec![Handed::Unreadable]
    } else {
        vec![Handed::Argv(words.iter().map(|w| w.to_string()).collect())]
    }
}

/// `words` joined as one shell command line (`ssh`, `git submodule foreach`).
pub(crate) fn joined(words: &[&str]) -> Vec<Handed> {
    if words.is_empty() {
        vec![Handed::Unreadable]
    } else {
        vec![script(&words.join(" "), false)]
    }
}

/// The grammar of a runner whose command line is not modelled.
pub(crate) fn unreadable(_: &str, _: &str, _: &[&str]) -> Vec<Handed> {
    vec![Handed::Unreadable]
}

/// `[options] [OPERAND…] COMMAND ARGS…` under `spec` (`--` ends the options).
fn after_options(spec: &Spec, operands: usize, words: &[&str]) -> Vec<Handed> {
    match wrappers::options(spec, words) {
        Ok(parsed) => argv(words.get(parsed.rest + operands..).unwrap_or_default()),
        Err(_) => vec![Handed::Unreadable],
    }
}

/// `… -- COMMAND ARGS…` (`kubectl exec POD -- CMD`, `lxc exec C -- CMD`): the
/// command is only certain after `--`.
pub(crate) fn after_double_dash(_: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    match words.iter().position(|w| *w == "--") {
        Some(at) => argv(&words[at + 1..]),
        None => vec![Handed::Unreadable],
    }
}

// --- remote shells -------------------------------------------------------

/// OpenSSH's getopt string.
const SSH: Spec = Spec {
    short_values: "BbcDEeFIiJLlmOoPpQRSWw",
    short_flags: "1246afgknqstvxACGKMNTVXYy",
    ..NO_OPTIONS
};

/// `autossh -M PORT [-f] [ssh options]`: ssh's grammar, `-M` with a value.
const AUTOSSH: Spec = Spec {
    short_values: "BbcDEeFIiJLlMmOoPpQRSWw",
    short_flags: "1246afgknqstvxACGKNTVXYy",
    ..NO_OPTIONS
};

/// `ssh -o` settings whose value is a command line (run locally, or as the
/// remote command).
const SSH_COMMAND_SETTINGS: &[&str] = &[
    "proxycommand",
    "localcommand",
    "knownhostscommand",
    "remotecommand",
];

/// `ssh -o` settings that load code or more settings from a file.
const SSH_CODE_SETTINGS: &[&str] = &["include", "pkcs11provider", "securitykeyprovider"];

/// `ssh [options] DESTINATION [options] [COMMAND …]` (and `autossh`): OpenSSH
/// parses options again after the destination, then joins the rest for the
/// remote shell.
pub(crate) fn ssh(program: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    let spec = if program == "autossh" { &AUTOSSH } else { &SSH };
    let Ok(first) = wrappers::options(spec, words) else {
        return vec![Handed::Unreadable];
    };
    let mut values = first.values;
    let terminated = first.rest > 0 && words[first.rest - 1] == "--";
    let command = match words.get(first.rest + 1..) {
        None => &[][..],
        Some(rest) if terminated => rest,
        Some(rest) => match wrappers::options(spec, rest) {
            Ok(second) => {
                values.extend(second.values);
                &rest[second.rest..]
            }
            Err(_) => return vec![Handed::Unreadable],
        },
    };
    let mut handed = Vec::new();
    for (option, value) in &values {
        match (option.as_str(), value) {
            // A config file or a PKCS#11 library chosen on the line.
            ("F" | "I", _) => handed.push(Handed::Unreadable),
            ("o", Some(setting)) => handed.extend(ssh_setting(setting)),
            _ => {}
        }
    }
    let no_shell = values
        .iter()
        .any(|(option, _)| matches!(option.as_str(), "N" | "W" | "O" | "G" | "V" | "Q"));
    if !command.is_empty() {
        handed.extend(joined(command));
    } else if !no_shell {
        // A login shell reading its commands from standard input.
        handed.push(Handed::Unreadable);
    }
    handed
}

/// `-o Key=Value` / `-o "Key Value"`.
fn ssh_setting(setting: &str) -> Option<Handed> {
    let (key, value) = setting
        .split_once(|c: char| c == '=' || c.is_whitespace())
        .map_or((setting, ""), |(key, value)| (key, value.trim()));
    let key = key.to_ascii_lowercase();
    if SSH_CODE_SETTINGS.contains(&key.as_str()) {
        return Some(Handed::Unreadable);
    }
    (SSH_COMMAND_SETTINGS.contains(&key.as_str()) && !value.eq_ignore_ascii_case("none"))
        .then(|| script(value, false))
}

/// `sshpass [-f FILE|-d FD|-p PASS|-e] [-P PROMPT] [-v] COMMAND …`.
pub(crate) fn sshpass(_: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    const SSHPASS: Spec = Spec {
        short_values: "dfpP",
        short_flags: "ehvV",
        ..NO_OPTIONS
    };
    after_options(&SSHPASS, 0, words)
}

// --- package runners -----------------------------------------------------

/// Options of `npx` / `npm exec` / `pnpm dlx` / `bunx` that take no value.
const PACKAGE_FLAGS: &[&str] = &[
    "-y",
    "--yes",
    "--no",
    "--no-install",
    "--ignore-existing",
    "-q",
    "--quiet",
    "--silent",
    "--bun",
];

/// `npx [options] COMMAND …`, `npm exec [options] [--] COMMAND …` and their
/// kin: the command after `--`, a `-c`/`--call` command line (pnpm's `-c`
/// shell mode runs the rest as one), else the first operand.
pub(crate) fn package_exec(_: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    let mut index = 0;
    while let Some(&word) = words.get(index) {
        if let Some(call) = word.strip_prefix("--call=") {
            return vec![script(call, false)];
        }
        match word {
            "--" => return argv(&words[index + 1..]),
            "-c" | "--call" | "--shell-mode" => return joined(&words[index + 1..]),
            "-p" | "--package" => index += 2,
            _ if PACKAGE_FLAGS.contains(&word)
                || (word.starts_with("--") && word.contains('=')) =>
            {
                index += 1;
            }
            _ if word.starts_with('-') => return vec![Handed::Unreadable],
            _ => return argv(&words[index..]),
        }
    }
    vec![Handed::Unreadable]
}

/// npm: `exec`/`x` run a package binary, `explore PKG -- CMD` a command.
pub(crate) fn npm(program: &str, sub: &str, words: &[&str]) -> Vec<Handed> {
    match sub {
        "explore" => after_double_dash(program, sub, words),
        _ => package_exec(program, sub, words),
    }
}

/// pnpm, yarn and bun runner subcommands (bun's `exec` runs a shell command
/// line).
pub(crate) fn js_runner(program: &str, sub: &str, words: &[&str]) -> Vec<Handed> {
    match sub {
        "exec" if program == "bun" => joined(words),
        "exec" | "dlx" | "x" => package_exec(program, sub, words),
        // `create NAME …` runs the `create-NAME` package's binary.
        "create" => argv(words),
        "node" => {
            let mut node = vec!["node"];
            node.extend_from_slice(words);
            argv(&node)
        }
        // `yarn workspace NAME COMMAND …` runs `yarn COMMAND …` there.
        "workspace" if words.len() > 1 => {
            let mut yarn = vec!["yarn"];
            yarn.extend_from_slice(&words[1..]);
            argv(&yarn)
        }
        _ => vec![Handed::Unreadable],
    }
}

/// A package manager running a subcommand it does not know (`pnpm build`,
/// `yarn eslint .`, `bun run dev`): a script or a dependency's binary. An
/// option before that name may take a value, so the name is unknown.
pub(crate) fn fallback(words: &[&str]) -> Vec<Handed> {
    let words = match words.split_first() {
        Some((&"run", rest)) => rest,
        _ => words,
    };
    match words.first() {
        Some(word) if word.starts_with('-') => vec![Handed::Unreadable],
        _ => argv(words),
    }
}

/// `nix shell|develop … -c COMMAND …`; `nix run` runs an installable's own
/// program, and a shell without `-c` reads its commands from standard input.
pub(crate) fn nix(_: &str, sub: &str, words: &[&str]) -> Vec<Handed> {
    match (
        sub,
        words.iter().position(|w| matches!(*w, "-c" | "--command")),
    ) {
        ("shell" | "develop", Some(at)) => argv(&words[at + 1..]),
        _ => vec![Handed::Unreadable],
    }
}

/// `nix-shell … --run CMD` / `--command CMD`; an inline `-E` expression is
/// Nix code, and without a command the shell reads standard input.
pub(crate) fn nix_shell(_: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    if words.iter().any(|w| matches!(*w, "-E" | "--expr")) {
        return vec![Handed::Unreadable];
    }
    match words
        .iter()
        .position(|w| matches!(*w, "--run" | "--command"))
    {
        Some(at) => words
            .get(at + 1)
            .map_or_else(|| vec![Handed::Unreadable], |cmd| vec![script(cmd, false)]),
        None => vec![Handed::Unreadable],
    }
}

// --- containers ------------------------------------------------------------

/// `docker|podman|nerdctl [compose] exec [options] CONTAINER COMMAND …`.
const CONTAINER_EXEC: Spec = Spec {
    short_values: "euw",
    short_flags: "ditT",
    long_values: &["env", "env-file", "user", "workdir", "detach-keys", "index"],
    long_flags: &[
        "detach",
        "interactive",
        "tty",
        "privileged",
        "no-TTY",
        "no-tty",
    ],
    ..NO_OPTIONS
};

/// Container runners: `exec` runs the command in a running container and
/// `podman unshare` on the host; `run`/`create` start an image whose mounts
/// and entrypoint decide what a command touches, so they are unreadable.
pub(crate) fn container(_: &str, sub: &str, words: &[&str]) -> Vec<Handed> {
    const UNSHARE: Spec = Spec {
        long_flags: &["rootless-netns", "help"],
        ..NO_OPTIONS
    };
    match sub {
        "exec" => after_options(&CONTAINER_EXEC, 1, words),
        "unshare" => after_options(&UNSHARE, 0, words),
        _ => vec![Handed::Unreadable],
    }
}

#[cfg(test)]
#[path = "handover_tests.rs"]
mod handover_tests;

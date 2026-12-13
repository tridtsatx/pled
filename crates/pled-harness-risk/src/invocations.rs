//! What a command line runs, as permission rules see it: every argv the gate
//! follows, and which of them may run with words that are not on the line.

use std::path::Path;

use crate::Platform;
use crate::assess;
use crate::git::GitCall;
use crate::tokenize::Token;
use crate::wrappers::{self, Inner};

/// One command a line runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argv {
    /// The shell's words (quotes removed, braces expanded); expansions are
    /// left as written.
    pub words: Vec<String>,
    /// The program may run with words that are not here: its arguments come
    /// from stdin (`xargs`), from a runner whose grammar is not modelled
    /// (`parallel`), or its subcommand is an alias whose expansion is unknown.
    pub loose: bool,
}

/// What a command line runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invocations {
    /// Every argv, at every level the gate follows: a `sudo env X=1 cmd` line
    /// lists the `sudo`, `env` and `cmd` argvs; `sh -c` and `eval` payloads,
    /// here-documents fed to a shell, `find -exec`, `xargs`, command settings
    /// of `-c` options and substitutions are included. A version-control call
    /// with global options is also listed as `PROGRAM SUBCOMMAND ARGS`.
    pub argvs: Vec<Argv>,
    /// Some of the line runs code that cannot be read statically (a computed
    /// program, inline interpreter code, a shell reading a script from stdin,
    /// an env hook, grammar the parser cannot follow): `argvs` may miss what
    /// that part runs.
    pub opaque: bool,
}

/// Every argv `command` runs; see [`Invocations`]. Walks the line exactly as
/// [`crate::classify`] does, so a rule sees what the gate judges.
pub fn invocations(command: &str) -> Invocations {
    invocations_on(Platform::host(), command)
}

/// [`invocations`] for a command line of `platform`.
pub fn invocations_on(platform: Platform, command: &str) -> Invocations {
    // The walk does not depend on cwd/home; they only shape findings, which
    // are dropped here.
    let root = Path::new("/");
    let mut assessor = assess::Assessor::new(root, root, platform).recording();
    assessor.script(command, false, 0);
    Invocations {
        argvs: assessor.argvs.unwrap_or_default(),
        opaque: assessor.opaque,
    }
}

/// A word whose value the shell computes when it runs (an expansion, a glob, a
/// brace pattern, zsh's `=cmd`), so it cannot be compared to a literal.
pub fn is_computed_word(word: &str) -> bool {
    assess::is_computed(&Token::word(word))
}

/// Record `words` (one argv the assessor reached); `loose` when its arguments
/// may be added at runtime.
pub(crate) fn record(argvs: &mut Vec<Argv>, words: &[Token], loose: bool, platform: Platform) {
    let texts: Vec<String> = words.iter().map(|word| word.text.clone()).collect();
    let Some(program) = words.first() else {
        return;
    };
    if program.command_name(platform) != "git" {
        argvs.push(Argv {
            words: texts,
            loose,
        });
        return;
    }
    let rest: Vec<&str> = texts[1..].iter().map(String::as_str).collect();
    let call = GitCall::parse(&rest);
    // An alias defined on the line (`-c alias.x=…`) names a subcommand that is
    // no builtin (aliases cannot shadow builtins), so the builtin check below
    // covers it.
    let uncertain = loose || call.unknown.is_some();
    let resolved = call.subcommand.map(|subcommand| {
        let mut argv = vec![texts[0].clone(), subcommand.to_string()];
        argv.extend(call.args.iter().map(|arg| arg.to_string()));
        (argv, !crate::git::GIT_BUILTINS.contains(&subcommand))
    });
    let not_builtin = resolved.as_ref().is_some_and(|(_, alias)| *alias);
    let has_globals = !call.globals.is_empty();
    argvs.push(Argv {
        words: texts,
        loose: uncertain || not_builtin,
    });
    if let Some((argv, alias)) = resolved
        && has_globals
    {
        argvs.push(Argv {
            words: argv,
            loose: uncertain || alias,
        });
    }
}

/// Whether `words` runs a command this walk cannot see, so a deny rule must
/// never call the line clear (fail closed):
/// - a program that runs a command handed to it
///   ([`crate::runners::runs_handed_over_command`], git included);
/// - `xargs -I/-i/--replace` (the replacement string may stand for any word,
///   the program included) and `env -S` (the string is split at run time),
///   both parsed getopt-style in [`wrappers::substitutes_at_runtime`];
/// - under `loose` (arguments supplied at run time: `xargs`, `find -exec`, an
///   unmodelled runner): any shell, any unmodelled runner, and a wrapper whose
///   command is not on the line.
pub(crate) fn hides_its_command(words: &[Token], loose: bool, platform: Platform) -> bool {
    let Some(program) = words.first() else {
        return false;
    };
    let name = program.command_name(platform);
    let args: Vec<&str> = words[1..].iter().map(|word| word.text.as_str()).collect();
    if crate::runners::runs_handed_over_command(&name, &args)
        || wrappers::substitutes_at_runtime(words)
    {
        return true;
    }
    if !loose {
        return false;
    }
    match wrappers::unwrap_on(platform, words).map(|unwrapped| unwrapped.inner) {
        None => false,
        Some(
            Inner::Nothing
            | Inner::Unknown(_)
            | Inner::Opaque(_)
            | Inner::Scripts(_)
            | Inner::Payloads(_),
        ) => true,
        Some(Inner::Argv(rest)) => rest.is_empty(),
    }
}

#[cfg(test)]
#[path = "invocations_tests.rs"]
mod invocations_tests;

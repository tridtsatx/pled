//! Blast-radius assessment of a parsed command line.
//!
//! [`crate::shell`] lists every simple command the line runs and
//! [`crate::wrappers`] finds the command behind `sudo`, `env`, `xargs`, `sh -c`
//! and the rest; this module judges each one: destructive programs and their
//! targets, every writing redirection, non-`rm` writers into protected paths,
//! a shell reading its program from stdin, environment assignments that run
//! code, inline interpreter code, secret reads, and known tools with dangerous
//! subcommands. What cannot be read statically — a computed program name, an
//! option a wrapper table does not know, grammar the parser cannot follow — is
//! a `Confirm` finding, never `Safe`.

use std::path::Path;

use crate::paths::{self, is_safe_redirect_sink_on};
use crate::shell::{self, Redirect, SimpleCommand, expand_braces, is_assignment};
use crate::tokenize::Token;
use crate::windows::Dialect;
use crate::wrappers::{self, Inner, SHELLS};
use crate::{Platform, RiskFinding, RiskLevel, readonly, runners, sinks};

mod foreign;
mod handed;
mod tools;

use handed::handed_over_finding;

/// Commands that destroy data as their primary purpose.
const DESTRUCTIVE_COMMANDS: &[&str] = &[
    "rm", "rmdir", "shred", "unlink", "truncate", "dd", "mkfs", "fdisk", "parted", "wipefs", "srm",
];

/// Commands destructive only with specific flags.
const CONDITIONALLY_DESTRUCTIVE: &[(&str, &[&str])] = &[
    ("find", &["-delete", "-exec", "-execdir", "-ok", "-okdir"]),
    ("git", &["clean"]),
    ("chmod", &["-R", "--recursive"]),
    ("chown", &["-R", "--recursive"]),
];

/// Wrappers that run their command with someone else's privileges.
const ELEVATING: &[&str] = &["sudo", "doas", "su", "pkexec", "runuser"];

/// Commands that read a file operand's contents (not just its name), so a
/// credential or secret operand means the secret is pulled into context.
/// `printf`/`echo`/`ls` only print or list a name, so they are left out.
const SECRET_READERS: &[&str] = &[
    "cat",
    "head",
    "tail",
    "less",
    "more",
    "od",
    "hexdump",
    "xxd",
    "strings",
    "base64",
    "nl",
    "tac",
    "rev",
    "fold",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "cut",
    "wc",
    "diff",
    "cmp",
    "comm",
    "join",
    "paste",
    "column",
    "fmt",
    "sort",
    "uniq",
    "jq",
    "sed",
    "awk",
    "gawk",
    "mawk",
    "md5sum",
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "b2sum",
    "cksum",
    "sum",
];

/// Inline shells (`sh -c "sh -c '...'"`) are followed this deep.
const MAX_DEPTH: usize = 8;

/// Words a brace expansion may produce before the target set counts as unknown.
const MAX_BRACE_WORDS: usize = 64;

/// Suffixes of an opaque runner's words tried as its command.
const MAX_OPAQUE_STARTS: usize = 16;

/// How a command was reached.
#[derive(Clone, Copy, Default)]
struct Via<'a> {
    elevated: bool,
    /// `xargs`, `find -exec`: the command's arguments are produced at runtime.
    fed_by: Option<&'a str>,
    /// Reached through a runner whose grammar is not modelled (`parallel`,
    /// `strace`, ...): it may add words to the command at runtime.
    appended: bool,
}

pub(crate) struct Assessor<'a> {
    cwd: &'a Path,
    home: &'a Path,
    /// Where the part of the line being walked runs: `wsl` and `cmd` payloads
    /// switch it for the length of their walk.
    platform: Platform,
    /// How the part being walked is written (see [`Dialect`]).
    dialect: Dialect,
    pub(crate) findings: Vec<RiskFinding>,
    /// Every argv the line runs (wrappers and what they run, each level), kept
    /// only when [`Self::recording`] asked for it: see [`crate::invocations`].
    pub(crate) argvs: Option<Vec<crate::Argv>>,
    /// Part of the line runs code that cannot be read statically: grammar the
    /// parser cannot follow, a computed program, inline interpreter code, a
    /// shell reading a script from stdin, an env hook, an unknown option.
    pub(crate) opaque: bool,
    /// While > 0, argvs are not recorded for [`crate::invocations`]: the walk
    /// is inside a payload whose split into words is only a guess (`env -S`),
    /// so its argvs must not match a deny rule. Risk findings are still
    /// collected. Nesting is possible, hence a counter.
    suppress: usize,
}

fn confirm(reason: String) -> RiskFinding {
    RiskFinding {
        level: RiskLevel::Confirm,
        reason,
        target: None,
    }
}

/// A word whose value the shell computes: an expansion, a glob, a brace
/// pattern left after expansion, zsh's `=cmd`. The whole word is read, not
/// its last path component: `${U#/}push` and `${X:-/bin/rm}` expand too.
pub(crate) fn is_computed(word: &Token) -> bool {
    let text = word.text.as_str();
    let glob_class = text
        .find('[')
        .is_some_and(|open| text[open..].contains(']'));
    text.starts_with('=') || text.contains(['$', '`', '*', '?', '{']) || glob_class
}

impl<'a> Assessor<'a> {
    pub(crate) fn new(cwd: &'a Path, home: &'a Path, platform: Platform) -> Self {
        Self {
            platform,
            dialect: Dialect::Posix,
            cwd,
            home,
            findings: Vec::new(),
            argvs: None,
            opaque: false,
            suppress: 0,
        }
    }

    /// Also collect every argv the line runs into [`Self::argvs`].
    pub(crate) fn recording(mut self) -> Self {
        self.argvs = Some(Vec::new());
        self
    }

    /// A finding for something whose effect cannot be read statically.
    fn unreadable(&mut self, finding: RiskFinding) {
        self.opaque = true;
        self.findings.push(finding);
    }

    pub(crate) fn script(&mut self, source: &str, elevated: bool, depth: usize) {
        let via = Via {
            elevated,
            fed_by: None,
            appended: false,
        };
        self.script_via(source, via, false, depth);
    }

    /// [`Self::script`] reached through `via`; `piped`: the program running
    /// it hands its own piped standard input on (`echo … | ssh host sh`).
    fn script_via(&mut self, source: &str, via: Via<'_>, piped: bool, depth: usize) {
        if depth > MAX_DEPTH {
            self.unreadable(confirm(
                "inline shells are nested too deeply to check".into(),
            ));
            return;
        }
        let script = shell::parse(source);
        let mut unresolved = script.unresolved.clone();
        unresolved.dedup();
        for reason in unresolved {
            self.unreadable(confirm(format!(
                "the command line contains {reason}, which cannot be checked statically"
            )));
        }
        self.download_to_shell(&script.commands);
        let dialect = std::mem::replace(&mut self.dialect, Dialect::Posix);
        for command in &script.commands {
            self.command(command, via, piped, depth);
        }
        self.dialect = dialect;
    }

    /// `curl ... | sh`: a remote script executed directly.
    fn download_to_shell(&mut self, commands: &[SimpleCommand]) {
        for pair in commands.windows(2) {
            let (Some(fetch), Some(shell)) = (
                program(self.platform, &pair[0].words),
                program(self.platform, &pair[1].words),
            ) else {
                continue;
            };
            if matches!(fetch.as_str(), "curl" | "wget" | "fetch")
                && pair[1].receives_pipe
                && SHELLS.contains(&shell.as_str())
            {
                self.findings.push(confirm(format!(
                    "`{fetch} | {shell}` downloads and executes a remote script directly in the shell"
                )));
            }
        }
    }

    fn command(&mut self, command: &SimpleCommand, via: Via<'_>, piped: bool, depth: usize) {
        let receives_pipe = command.receives_pipe || piped;
        let feeds_shell = bare_shell(self.platform, &command.words);
        for redirect in &command.redirects {
            if let Some(target) = &redirect.target {
                // A truncating redirect keeps every tier; a non-truncating
                // write (`>>`, `<>`, `&>>`) only flags a dangerous target, so
                // appends to an ordinary file stay Safe.
                if redirect.truncates() {
                    self.redirect_target(target, true);
                } else if redirect.writes() {
                    self.redirect_target(target, false);
                }
            }
            if redirect.reads_stdin() {
                if feeds_shell {
                    self.shell_reads(redirect, depth);
                } else if let Some(target) = &redirect.target
                    && !redirect.writes()
                {
                    self.protected_read(&target.text);
                }
            }
        }
        for assignment in &command.assignments {
            self.assignment(assignment, depth);
        }
        self.words(&command.words, receives_pipe, via, depth);
    }

    /// Check a redirection target. `keep_bounded` keeps a `Low` finding (a
    /// truncate inside cwd); an append passes `false`, so only a catastrophic
    /// or escaping target is flagged.
    fn redirect_target(&mut self, target: &Token, keep_bounded: bool) {
        if is_safe_redirect_sink_on(self.platform, &target.text) {
            return;
        }
        if let Some(finding) =
            paths::classify_write_target_on(self.platform, &target.text, self.cwd, self.home, true)
            && (keep_bounded || finding.level >= RiskLevel::Confirm)
        {
            self.findings.push(finding);
        }
    }

    /// A shell that reads its program from standard input runs whatever it
    /// reads. A static heredoc or here-string body is parsed and assessed like
    /// a `-c` payload; a file or a computed body cannot be read in advance.
    fn shell_reads(&mut self, redirect: &Redirect, depth: usize) {
        if redirect.is_heredoc() {
            if let Some(body) = &redirect.heredoc_body {
                self.script(body, false, depth + 1);
            }
            return;
        }
        if redirect.is_here_string() {
            if let Some(target) = &redirect.target {
                if target.text.contains(['$', '`']) {
                    self.unreadable(confirm(
                        "a shell runs a here-string computed at runtime, which cannot be \
                         checked before it runs"
                            .into(),
                    ));
                } else {
                    self.script(&target.text, false, depth + 1);
                }
            }
            return;
        }
        self.unreadable(confirm(
            "a shell runs a script read from its standard input, which cannot be checked \
             before it runs"
                .into(),
        ));
    }

    /// Flag a read of a credential or secret file (Build and Auto ask).
    fn protected_read(&mut self, raw: &str) {
        if readonly::is_protected_read_on(self.platform, raw) {
            self.findings.push(RiskFinding {
                level: RiskLevel::Confirm,
                reason: "reads a credential or secret file into the model's context".to_string(),
                target: Some(raw.to_string()),
            });
        }
    }

    /// An environment assignment that makes a later command run chosen code:
    /// flag it, and when its value is itself a command line, assess that too.
    fn assignment(&mut self, assignment: &Token, depth: usize) {
        if !readonly::assignment_runs_code(&assignment.text) {
            return;
        }
        let name = assignment
            .text
            .split_once('=')
            .map(|(name, _)| name)
            .unwrap_or(&assignment.text);
        self.unreadable(confirm(format!(
            "sets `{name}`, an environment variable that can make a later command run \
             attacker-chosen code"
        )));
        if let Some(value) = readonly::assignment_command_value(&assignment.text) {
            self.script(value, false, depth + 1);
        }
    }

    fn words(&mut self, words: &[Token], receives_pipe: bool, via: Via<'_>, depth: usize) {
        if words.is_empty() {
            return;
        }
        if let Some(expanded) = self.expanded(words) {
            return self.words(&expanded, receives_pipe, via, depth);
        }
        if self.argvs.is_some() {
            let loose = via.fed_by.is_some() || via.appended;
            if self.suppress == 0
                && let Some(argvs) = &mut self.argvs
            {
                crate::invocations::record(argvs, words, loose, self.platform);
            }
            if crate::invocations::hides_its_command(words, loose, self.platform) {
                self.opaque = true;
            }
        }
        if let Some(unwrapped) = wrappers::unwrap_on(self.platform, words) {
            let name = unwrapped.name.as_str();
            let inner_via = Via {
                elevated: via.elevated || ELEVATING.contains(&name),
                fed_by: if name == "xargs" {
                    Some("xargs")
                } else {
                    via.fed_by
                },
                appended: via.appended || matches!(unwrapped.inner, Inner::Opaque(_)),
            };
            for file in &unwrapped.writes {
                self.redirect_target(file, true);
            }
            if name == "env" {
                for word in &words[1..] {
                    if is_assignment(&word.text) {
                        self.assignment(word, depth);
                    }
                }
            }
            match unwrapped.inner {
                Inner::Argv(rest) => self.words(rest, receives_pipe, inner_via, depth),
                Inner::Payloads(payloads) => {
                    for payload in &payloads {
                        self.payload(payload, inner_via, depth + 1);
                    }
                }
                Inner::Scripts(scripts) => {
                    let inline = words[1..]
                        .iter()
                        .any(|w| w.is_flag() && !w.text.starts_with("--") && w.text.contains('c'));
                    if receives_pipe && SHELLS.contains(&name) && !inline {
                        self.unreadable(confirm(format!(
                            "`{name}` runs the commands it reads from a pipe, which cannot \
                             be checked before they run"
                        )));
                    }
                    // `xargs sh -c`, `find -exec sh {}`: the script (or the
                    // script file) is an argument added at run time.
                    let added_at_runtime = inner_via.fed_by.is_some() || inner_via.appended;
                    if SHELLS.contains(&name) && scripts.is_empty() && added_at_runtime {
                        self.unreadable(confirm(format!(
                            "`{name}` runs a script it is given at run time, which cannot be \
                             checked before it runs"
                        )));
                    }
                    // `env -S` re-splits the string with its own escape rules
                    // (`\_`, `\t`, `${VAR}` …), so this static split is only a
                    // guess: assess it for risk, but do not record its argvs
                    // for a deny rule to match. The line is already opaque.
                    let guessed_split = name == "env";
                    if guessed_split {
                        self.suppress += 1;
                    }
                    for script in scripts {
                        self.script(&script, inner_via.elevated, depth + 1);
                    }
                    if guessed_split {
                        self.suppress -= 1;
                    }
                }
                // `sudo` / `su` with no command open a shell of their own.
                Inner::Nothing if ELEVATING.contains(&name) => self.unreadable(confirm(format!(
                    "`{name}` runs another command that could not be identified statically"
                ))),
                // `env` / `env VAR=…` with no command prints the whole
                // environment, every secret in it included.
                Inner::Nothing if name == "env" => self.findings.push(confirm(
                    "`env` with no command prints the whole environment, leaking every secret \
                     in it"
                        .into(),
                )),
                // `cmd`, `powershell`, `iex` without a command line read it from
                // the pipe.
                Inner::Nothing if receives_pipe && self.reads_commands_from_pipe(name) => {
                    self.unreadable(confirm(format!(
                        "`{name}` runs the commands it reads from a pipe, which cannot be \
                         checked before they run"
                    )));
                }
                Inner::Nothing => {}
                Inner::Opaque(rest) => {
                    for start in (0..rest.len()).take(MAX_OPAQUE_STARTS) {
                        if !rest[start].is_flag() {
                            self.words(&rest[start..], receives_pipe, inner_via, depth);
                        }
                    }
                    let args: Vec<&str> = rest.iter().map(|w| w.text.as_str()).collect();
                    if runners::handover(name, &args).is_some() {
                        self.unreadable(handed_over_finding(name));
                    }
                    self.guessed_scripts(rest, inner_via, depth);
                }
                Inner::Unknown(reason) => self.unreadable(confirm(reason)),
            }
            return;
        }
        let program = &words[0];
        if is_computed(program) {
            self.unreadable(RiskFinding {
                level: RiskLevel::Confirm,
                reason: "runs a program whose name is computed at runtime, so what it \
                         does cannot be checked in advance"
                    .to_string(),
                target: Some(program.text.clone()),
            });
            return;
        }
        let name = program.command_name(self.platform);
        if !self.platform.is_windows() {
            self.findings
                .extend(crate::android::classify(&name, words, self.cwd, self.home));
        }
        self.known_tool(&name, words, depth);
        self.runners(&name, words, depth);
        self.handed_over(&name, words, receives_pipe, via, depth);
        if !self.windows_command(&name, words, receives_pipe, via) {
            self.destructive(&name, words, receives_pipe, via);
        }
        self.interpreters(&name, words);
        self.protected_writes(&name, words);
        self.exec_env(&name, words, depth);
        self.reads(&name, words);
    }

    /// Inline interpreter code (`python -c`, `node -e`, `deno eval`, and `awk`
    /// programs that shell out) — `Low`, or `Confirm` with a destructive
    /// payload. A script file (`python app.py`) is left alone.
    fn interpreters(&mut self, name: &str, words: &[Token]) {
        if matches!(name, "awk" | "gawk" | "mawk") {
            let args: Vec<&str> = words.iter().skip(1).map(|t| t.text.as_str()).collect();
            if crate::writers::awk_shells_out(&args) {
                let destructive = args.iter().any(|a| sinks::code_is_destructive(a));
                self.unreadable(inline_code_finding(name, destructive));
            }
            return;
        }
        let codes = sinks::inline_code(name, words);
        if !codes.is_empty() {
            let destructive = codes.iter().any(|code| sinks::code_is_destructive(code));
            self.unreadable(inline_code_finding(name, destructive));
        }
    }

    /// Non-`rm` writers (`cp`, `mv`, `ln`, `tee`, `install`, `rsync`, `sponge`)
    /// whose destination is a credential, system, device or escaping path.
    /// Ordinary destinations stay Safe, so `cp a b` is unchanged.
    fn protected_writes(&mut self, name: &str, words: &[Token]) {
        for dest in sinks::write_destinations(name, words) {
            self.protected_write(dest);
        }
    }

    /// A write to `dest`: flagged only when it is a protected or escaping path.
    fn protected_write(&mut self, dest: &str) {
        if is_safe_redirect_sink_on(self.platform, dest) {
            return;
        }
        if let Some(finding) =
            paths::classify_write_target_on(self.platform, dest, self.cwd, self.home, false)
            && finding.level >= RiskLevel::Confirm
        {
            self.findings.push(finding);
        }
    }

    /// `export`/`declare`/`typeset`/`local` that set an env-hook variable, and
    /// `source`/`.` which run a file: both affect what the rest of the line
    /// runs.
    fn exec_env(&mut self, name: &str, words: &[Token], depth: usize) {
        if matches!(name, "export" | "declare" | "typeset" | "local") {
            for word in &words[1..] {
                if is_assignment(&word.text) {
                    self.assignment(word, depth);
                }
            }
        }
        if matches!(name, "source" | ".") && words[1..].iter().any(|w| !w.is_flag()) {
            self.unreadable(confirm(format!(
                "`{name}` runs the commands in a file, which cannot be checked before they run"
            )));
        }
    }

    /// A command that reads file contents, given a credential or secret file,
    /// and a bare environment dump (`printenv`).
    fn reads(&mut self, name: &str, words: &[Token]) {
        if name == "printenv" && !words[1..].iter().any(|w| !w.is_flag()) {
            self.findings.push(confirm(
                "`printenv` with no variable prints the whole environment, leaking every secret \
                 in it"
                    .into(),
            ));
            return;
        }
        if SECRET_READERS.contains(&name) {
            for word in &words[1..] {
                if !word.is_flag() {
                    self.protected_read(&word.text);
                }
            }
        }
    }

    /// `words` with every brace pattern expanded, or `None` when nothing
    /// expands. Too many words is a finding of its own.
    fn expanded(&mut self, words: &[Token]) -> Option<Vec<Token>> {
        let mut out = Vec::new();
        let mut changed = false;
        for word in words {
            match expand_braces(&word.text, MAX_BRACE_WORDS) {
                Some(parts) if parts.len() == 1 && parts[0] == word.text => out.push(word.clone()),
                Some(parts) => {
                    changed = true;
                    out.extend(parts.into_iter().map(Token::word));
                }
                None => {
                    self.unreadable(confirm(format!(
                        "`{}` expands to too many words to check",
                        word.text
                    )));
                    return Some(Vec::new());
                }
            }
        }
        (changed && out.len() <= MAX_BRACE_WORDS).then_some(out)
    }

    fn destructive(&mut self, name: &str, words: &[Token], receives_pipe: bool, via: Via<'_>) {
        let triggered = if DESTRUCTIVE_COMMANDS.contains(&name) || name.starts_with("mkfs.") {
            true
        } else if let Some((_, flags)) = CONDITIONALLY_DESTRUCTIVE.iter().find(|(n, _)| *n == name)
        {
            words.iter().any(|t| flags.contains(&t.text.as_str()))
        } else {
            false
        };
        if !triggered {
            return;
        }
        let targets: Vec<&str> = words
            .iter()
            .skip(1)
            .filter(|t| !t.is_flag())
            .map(|target| {
                target
                    .text
                    .split_once('=')
                    .filter(|(key, _)| matches!(*key, "of" | "if" | "seek" | "conv"))
                    .map(|(_, value)| value)
                    .unwrap_or(&target.text)
            })
            .collect();
        let recursive = words.iter().any(Token::is_recursive_flag);
        self.removal(name, &targets, recursive, receives_pipe, via);
    }

    /// `name` destroys `targets` (raw words): how it was reached, then each
    /// target's blast radius.
    fn removal(
        &mut self,
        name: &str,
        targets: &[&str],
        recursive: bool,
        receives_pipe: bool,
        via: Via<'_>,
    ) {
        if let Some(feeder) = via.fed_by {
            let reason = if feeder == "xargs" {
                format!("`xargs {name}` executes destructive operations from standard input")
            } else {
                format!("`{feeder} {name}` runs on paths found at runtime")
            };
            self.findings.push(confirm(reason));
        }
        if via.elevated {
            self.findings.push(confirm(format!(
                "`sudo` runs destructive command `{name}` with elevated privileges"
            )));
        }
        if receives_pipe {
            self.findings.push(confirm(format!(
                "`{name}` deletes paths supplied by a pipe, so the set of \
                 affected files cannot be checked before it runs"
            )));
        }
        if targets.is_empty() {
            self.findings.push(confirm(format!(
                "`{name}` is destructive but its target could not be \
                 determined statically, so its blast radius is unknown"
            )));
            return;
        }
        for raw in targets {
            if let Some(finding) =
                paths::classify_target_on(self.platform, raw, recursive, self.cwd, self.home, false)
            {
                self.findings.push(finding);
            }
        }
    }
}

/// The words of an `-exec`-style command, up to its `;` or `+`.
fn until_terminator(words: &[Token]) -> &[Token] {
    let end = words
        .iter()
        .position(|t| matches!(t.text.as_str(), ";" | "+"))
        .unwrap_or(words.len());
    &words[..end]
}

/// Whether `words` runs a shell with no inline script (no `-c`), so its
/// program comes from standard input. Looks through passthrough wrappers
/// (`sudo`, `env`, `timeout`, …) that keep the shell's standard input.
fn bare_shell(platform: Platform, words: &[Token]) -> bool {
    match wrappers::unwrap_on(platform, words) {
        Some(unwrapped) => match unwrapped.inner {
            Inner::Argv(rest) => bare_shell(platform, rest),
            Inner::Scripts(scripts) => {
                SHELLS.contains(&unwrapped.name.as_str()) && scripts.is_empty()
            }
            Inner::Nothing | Inner::Opaque(_) | Inner::Unknown(_) | Inner::Payloads(_) => false,
        },
        None => false,
    }
}

/// A finding for inline interpreter code: `Low` normally (Build asks, Auto
/// allows), `Confirm` when it carries an obvious destructive payload.
fn inline_code_finding(name: &str, destructive: bool) -> RiskFinding {
    if destructive {
        RiskFinding {
            level: RiskLevel::Confirm,
            reason: format!("`{name}` runs inline code that contains a destructive payload"),
            target: None,
        }
    } else {
        RiskFinding {
            level: RiskLevel::Low,
            reason: format!("`{name}` runs inline code passed on the command line"),
            target: None,
        }
    }
}

/// The program `words` finally runs, through wrappers that pass an argv on.
fn program(platform: Platform, words: &[Token]) -> Option<String> {
    let mut words = words;
    loop {
        let unwrapped = wrappers::unwrap_on(platform, words);
        match unwrapped.map(|u| u.inner) {
            Some(Inner::Argv(rest)) => words = rest,
            Some(_) | None => return words.first().map(|word| word.command_name(platform)),
        }
    }
}

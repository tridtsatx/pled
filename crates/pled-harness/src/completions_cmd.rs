//! `pled completions <sh|bash|zsh|fish|powershell|elvish>`: emit shell completion scripts.
//!
//! Runs standalone without loading config or connecting to the daemon.

use std::io::Write;

use anyhow::Context;
use clap::CommandFactory;
use clap::builder::PossibleValuesParser;
use clap_complete::Shell;

#[cfg(test)]
#[path = "completions_cmd_tests.rs"]
mod completions_cmd_tests;

const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const MODES: &[&str] = &["build", "auto", "plan", "bypass"];
const IMPORT_SOURCES: &[&str] = &[
    "claude", "codex", "opencode", "cursor", "gemini", "vscode", "all",
];

const SH_LOADER: &str = "\
# Shell completion loader for pled and pled-harness (POSIX sh).
# In bash or zsh, loads the shell's native completion script; in other
# POSIX shells (dash, ash), does nothing cleanly.
if [ -n \"${ZSH_VERSION:-}\" ]; then
    if command -v pled >/dev/null 2>&1; then
        _pled_comp=\"$(pled completions zsh 2>/dev/null)\" && eval \"$_pled_comp\"
    elif command -v pled-harness >/dev/null 2>&1; then
        _pled_comp=\"$(pled-harness completions zsh 2>/dev/null)\" && eval \"$_pled_comp\"
    fi
    unset _pled_comp
elif [ -n \"${BASH_VERSION:-}\" ]; then
    if command -v pled >/dev/null 2>&1; then
        _pled_comp=\"$(pled completions bash 2>/dev/null)\" && eval \"$_pled_comp\"
    elif command -v pled-harness >/dev/null 2>&1; then
        _pled_comp=\"$(pled-harness completions bash 2>/dev/null)\" && eval \"$_pled_comp\"
    fi
    unset _pled_comp
fi
";

const BASH_ALIAS_FOOTER: &str = "\n\
if [[ \"${BASH_VERSINFO[0]}\" -eq 4 && \"${BASH_VERSINFO[1]}\" -ge 4 || \"${BASH_VERSINFO[0]}\" -gt 4 ]]; then
    complete -F _pled -o nosort -o bashdefault -o default pled-harness
else
    complete -F _pled -o bashdefault -o default pled-harness
fi
";

/// Target shell for `pled completions`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellArg {
    /// POSIX sh auto-detecting loader (enables bash/zsh completions; safe no-op in dash/ash).
    Sh,
    Bash,
    Zsh,
    Fish,
    Powershell,
    Elvish,
}

/// Builds a completion-only copy of the CLI command tree enriched with value candidates
/// that stay flexible at runtime (e.g. `med`, `x-high`, custom error messages).
pub fn build_completion_command() -> clap::Command {
    let cmd = super::Cli::command()
        .mut_arg("effort", |arg| {
            arg.value_parser(PossibleValuesParser::new(EFFORTS))
        })
        .mut_arg("mode", |arg| {
            arg.value_parser(PossibleValuesParser::new(MODES))
        })
        .mut_subcommand("run", |sc| {
            sc.mut_arg("effort", |arg| {
                arg.value_parser(PossibleValuesParser::new(EFFORTS))
            })
            .mut_arg("mode", |arg| {
                arg.value_parser(PossibleValuesParser::new(MODES))
            })
        })
        .mut_subcommand("setup", |sc| {
            sc.mut_subcommand("create", |create| {
                create.mut_arg("effort", |arg| {
                    arg.value_parser(PossibleValuesParser::new(EFFORTS))
                })
            })
        })
        .mut_subcommand("import", |sc| {
            sc.mut_arg("from", |arg| {
                arg.value_parser(PossibleValuesParser::new(IMPORT_SOURCES))
            })
        });
    strip_hidden(cmd)
}

/// Recursively drops hidden subcommands and hidden args so `clap_complete`
/// does not emit internal commands (`shell-worker`, `doc-worker`, etc.).
fn strip_hidden(cmd: clap::Command) -> clap::Command {
    let mut rebuilt = clap::Command::new(cmd.get_name().to_owned())
        .disable_help_subcommand(cmd.is_disable_help_subcommand_set())
        .args(cmd.get_arguments().filter(|a| !a.is_hide_set()).cloned());
    if let Some(about) = cmd.get_about() {
        rebuilt = rebuilt.about(about.clone());
    }
    if let Some(long_about) = cmd.get_long_about() {
        rebuilt = rebuilt.long_about(long_about.clone());
    }
    if let Some(version) = cmd.get_version() {
        rebuilt = rebuilt.version(version.to_owned());
    }
    for alias in cmd.get_visible_aliases() {
        rebuilt = rebuilt.visible_alias(alias.to_owned());
    }
    for sub in cmd.get_subcommands() {
        if !sub.is_hide_set() {
            rebuilt = rebuilt.subcommand(strip_hidden(sub.clone()));
        }
    }
    rebuilt
}

/// Writes the completion script for `shell` to `out`.
pub fn generate(shell: ShellArg, out: &mut impl Write) -> anyhow::Result<()> {
    let mut cmd = build_completion_command();
    match shell {
        ShellArg::Sh => {
            out.write_all(SH_LOADER.as_bytes())?;
        }
        ShellArg::Bash => {
            let mut buf = Vec::new();
            clap_complete::generate(Shell::Bash, &mut cmd, "pled", &mut buf);
            out.write_all(&buf)?;
            out.write_all(BASH_ALIAS_FOOTER.as_bytes())?;
        }
        ShellArg::Zsh => {
            let mut buf = Vec::new();
            clap_complete::generate(Shell::Zsh, &mut cmd, "pled", &mut buf);
            let script =
                String::from_utf8(buf).context("generated zsh completion was not UTF-8")?;
            let script = script
                .replace("#compdef pled\n", "#compdef pled pled-harness\n")
                .replace("compdef _pled pled\n", "compdef _pled pled pled-harness\n");
            out.write_all(script.as_bytes())?;
        }
        ShellArg::Fish => {
            let mut buf = Vec::new();
            clap_complete::generate(Shell::Fish, &mut cmd, "pled", &mut buf);
            out.write_all(&buf)?;
            out.write_all(b"complete -c pled-harness -w pled\n")?;
        }
        ShellArg::Powershell => {
            clap_complete::generate(Shell::PowerShell, &mut cmd, "pled", out);
        }
        ShellArg::Elvish => {
            clap_complete::generate(Shell::Elvish, &mut cmd, "pled", out);
        }
    }
    Ok(())
}

pub fn run(shell: ShellArg) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    generate(shell, &mut stdout)
}

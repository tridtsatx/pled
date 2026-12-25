//! Known tools: commands a tool runs from its own arguments (`find -exec`,
//! `fd -x`, `git -c` settings) and tools with dangerous subcommands (`git`,
//! `cargo clean`, `docker prune`, `kill -9 -1`, exec-capable `git config`
//! writes).

use super::{Assessor, Via, confirm, until_terminator};
use crate::git::{GitCall, command_in_config, config_writes};
use crate::tokenize::Token;
use crate::{RiskFinding, RiskLevel};

impl Assessor<'_> {
    /// Commands a tool runs from its own arguments: `find -exec`, `fd -x`,
    /// and command lines in `git -c` settings.
    pub(super) fn runners(&mut self, name: &str, words: &[Token], depth: usize) {
        let fed = Via {
            elevated: false,
            fed_by: Some(if name == "fd" { "fd -x" } else { "find -exec" }),
            appended: false,
        };
        match name {
            "find" => {
                for (index, word) in words.iter().enumerate() {
                    if matches!(word.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
                        self.words(until_terminator(&words[index + 1..]), false, fed, depth);
                    }
                }
            }
            "fd" | "fdfind" => {
                for (index, word) in words.iter().enumerate() {
                    let text = word.text.as_str();
                    let short_exec = text.starts_with('-')
                        && !text.starts_with("--")
                        && text.ends_with(['x', 'X']);
                    if short_exec || matches!(text, "--exec" | "--exec-batch") {
                        self.words(until_terminator(&words[index + 1..]), false, fed, depth);
                    }
                }
            }
            "git" => {
                let texts: Vec<&str> = words[1..].iter().map(|t| t.text.as_str()).collect();
                let call = GitCall::parse(&texts);
                for setting in call.config_overrides() {
                    if let Some(command) = command_in_config(setting) {
                        self.script(command, false, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn known_tool(&mut self, program: &str, tokens: &[Token], depth: usize) {
        let args: Vec<&str> = tokens.iter().skip(1).map(|t| t.text.as_str()).collect();
        match program {
            "git" => self.git(&args, depth),
            "pled" if crate::mcp_cli::runs_or_changes_servers(&args) => {
                self.findings.push(confirm(
                    "`pled mcp` calls an MCP tool or changes the MCP server config".to_string(),
                ));
            }
            "pled" if crate::mcp_cli::sends_report_args(&args) => {
                self.findings.push(confirm(
                    "`pled bugreport` / `pled feedback` sends an anonymous report to the pled server"
                        .to_string(),
                ));
            }
            "cargo" if args.contains(&"clean") => self.findings.push(RiskFinding {
                level: RiskLevel::Low,
                reason: "`cargo clean` deletes all build artifacts".to_string(),
                target: None,
            }),
            "docker" | "podman" if args.contains(&"prune") => self.findings.push(confirm(format!(
                "`{program} prune` removes unused containers, images, or volumes"
            ))),
            "kill" => {
                let kills_all = args.contains(&"-1");
                let is_force = args
                    .iter()
                    .any(|a| matches!(*a, "-9" | "-KILL" | "-s" | "KILL" | "9"));
                if kills_all && is_force {
                    self.findings.push(RiskFinding {
                        level: RiskLevel::Confirm,
                        reason: "`kill -9 -1` terminates all processes accessible to the user"
                            .to_string(),
                        target: Some("-1".to_string()),
                    });
                }
            }
            _ => {}
        }
    }

    fn git(&mut self, words: &[&str], depth: usize) {
        let call = GitCall::parse(words);
        if let Some(option) = call.unknown {
            self.unreadable(confirm(format!(
                "`git` is given option `{option}`, which is not known here, so the \
                 subcommand cannot be identified"
            )));
            return;
        }
        let Some(subcmd) = call.subcommand else {
            return;
        };
        let args = &call.args;
        if subcmd == "config" {
            for (key, value) in config_writes(args) {
                self.findings.push(RiskFinding {
                    level: RiskLevel::Confirm,
                    reason: format!(
                        "`git config` sets `{key}`, which makes git run a command later"
                    ),
                    target: Some(key.to_string()),
                });
                let setting = format!("{key}={value}");
                if let Some(command) = command_in_config(&setting) {
                    self.script(command, false, depth + 1);
                }
            }
            return;
        }
        if subcmd == "push"
            && args
                .iter()
                .any(|a| matches!(*a, "-f" | "--force" | "--force-with-lease"))
        {
            self.findings.push(confirm(
                "`git push --force` overwrites remote commit history".to_string(),
            ));
            return;
        }
        let low_reason = if subcmd == "stash" && args.contains(&"drop") {
            Some("`git stash drop` discards stashed changes")
        } else if subcmd == "branch" && args.iter().any(|a| matches!(*a, "-D" | "-d" | "--delete"))
        {
            Some("`git branch -D` deletes a git branch")
        } else if subcmd == "clean" {
            Some("`git clean` discards untracked files inside repository")
        } else if subcmd == "reset" && args.contains(&"--hard") {
            Some("`git reset --hard` discards uncommitted changes inside repository")
        } else if subcmd == "checkout" && args.contains(&"--") && args.contains(&".") {
            Some("`git checkout -- .` discards uncommitted changes inside repository")
        } else {
            None
        };
        if let Some(reason) = low_reason {
            self.findings.push(RiskFinding {
                level: RiskLevel::Low,
                reason: reason.to_string(),
                target: None,
            });
        }
    }
}

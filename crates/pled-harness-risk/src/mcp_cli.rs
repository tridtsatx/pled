//! `pled mcp list|describe|call ...`: the command line through which the
//! model reaches an MCP server that is not in its tool list.
//!
//! [`parse`] recognises a line that is exactly one such command, so the `bash`
//! tool can ask permission for what it is — the same per-tool question a native
//! `server__tool` call raises — instead of a generic shell command. A line that
//! is anything else (a pipe, a chain, an assignment prefix, a substitution, a
//! redirect from a file, an unknown flag) is `None`: the generic rules judge it,
//! and [`crate::assess`] rates any `pled mcp call` found in it `Confirm`.
//!
//! The arguments object travels as `--json '<object>'` or as a here-document;
//! a body that may be expanded by the shell (`$`, backtick) is not trusted to
//! be what the call will receive, so such a line is `None` too.

#[cfg(test)]
#[path = "mcp_cli_tests.rs"]
mod mcp_cli_tests;

use crate::shell::{self, SimpleCommand};
use crate::{Platform, is_computed_word};

/// What a recognised `pled mcp ...` line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCli {
    /// `pled mcp list`: read-only.
    List,
    /// `pled mcp describe <server> [<tool>]`: read-only.
    Describe {
        server: String,
        tool: Option<String>,
    },
    /// `pled mcp call <server> <tool> [--json '<object>' | <<'EOF' ...]`.
    Call {
        server: String,
        tool: String,
        /// The JSON arguments text, `None` when the line gives none.
        args: Option<String>,
    },
}

/// The one `pled mcp` operation `command` consists of, or `None`.
pub fn parse(command: &str) -> Option<McpCli> {
    // Operators other than a here-document, the newline that starts its body and
    // a descriptor copy mean a pipe, a chain, a background job or a subshell.
    if crate::tokenize::tokenize(command)
        .iter()
        .any(|t| t.is_operator && !allowed_operator(&t.text))
    {
        return None;
    }
    let script = shell::parse(command);
    if script.substitutions > 0 || !script.unresolved.is_empty() {
        return None;
    }
    let mut commands = script
        .commands
        .iter()
        .filter(|c| !c.words.is_empty() || !c.redirects.is_empty());
    let only = commands.next()?;
    if commands.next().is_some() {
        return None;
    }
    parse_command(only)
}

fn allowed_operator(op: &str) -> bool {
    if op == "\n" {
        return true;
    }
    let bare = op.trim_start_matches(|c: char| c.is_ascii_digit());
    matches!(bare, "<<" | "<<-")
        || (bare.len() > 2 && (bare.starts_with(">&") || bare.starts_with("<&")))
}

fn parse_command(command: &SimpleCommand) -> Option<McpCli> {
    if !command.assignments.is_empty() || command.receives_pipe {
        return None;
    }
    let body = stdin_body(command)?;
    let words: Vec<&str> = command.words.iter().map(|w| w.text.as_str()).collect();
    let [program, "mcp", op, rest @ ..] = words.as_slice() else {
        return None;
    };
    // The name as the generic rules read it: on Windows `pled.exe` and a path to it too.
    if command.words[0].command_name(Platform::host()) != "pled" || is_computed_word(program) {
        return None;
    }
    match (*op, rest) {
        ("list", []) if body.is_none() => Some(McpCli::List),
        ("describe", [server]) if body.is_none() && literal(server) => Some(McpCli::Describe {
            server: server.to_string(),
            tool: None,
        }),
        ("describe", [server, tool]) if body.is_none() && literal(server) && literal(tool) => {
            Some(McpCli::Describe {
                server: server.to_string(),
                tool: Some(tool.to_string()),
            })
        }
        ("call", [server, tool, flags @ ..]) if literal(server) && literal(tool) => {
            let json = json_flag(flags)?;
            let args = match (json, body) {
                (Some(_), Some(_)) => return None,
                (Some(json), None) => Some(json.to_string()),
                (None, body) => body,
            };
            if args.as_deref().is_some_and(may_expand) {
                return None;
            }
            Some(McpCli::Call {
                server: server.to_string(),
                tool: tool.to_string(),
                args,
            })
        }
        _ => None,
    }
}

/// Whether the arguments of a `pled` command (the words after the program)
/// make it `mcp list`, `mcp describe <server> [<tool>]`, or a `--dry-run` / help
/// invocation of `bugreport` / `feedback`.
pub(crate) fn is_read_only_args(args: &[&str]) -> bool {
    match args {
        ["mcp", "list"] => true,
        ["mcp", "describe", names @ ..] => {
            matches!(names.len(), 1 | 2) && names.iter().all(|n| literal(n))
        }
        ["bugreport" | "feedback", rest @ ..] => {
            !rest.iter().any(|w| is_computed_word(w)) && has_report_read_only_flag(rest)
        }
        _ => false,
    }
}

/// Whether `pled <args>` sends an anonymous bug report or feedback payload over the network.
pub(crate) fn sends_report_args(args: &[&str]) -> bool {
    matches!(args, ["bugreport" | "feedback", rest @ ..] if !has_report_read_only_flag(rest))
}

/// Whether `bugreport`/`feedback` arguments contain a real `--dry-run`, `-h`, or `--help` flag,
/// stopping at `--` and skipping option values so `--title --dry-run` cannot spoof a dry run.
fn has_report_read_only_flag(args: &[&str]) -> bool {
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--" => return false,
            "--dry-run" | "-h" | "--help" => return true,
            "-t" | "--title" | "-d" | "--description" | "--category" => {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Whether `pled <args>` can run an MCP tool or edit the server config:
/// any `pled mcp` that is not a read ([`is_read_only_args`]) or a bare
/// `pled mcp` (which lists the config) or help.
pub(crate) fn runs_or_changes_servers(args: &[&str]) -> bool {
    match args {
        ["mcp"] => false,
        ["mcp", flag] if matches!(*flag, "-h" | "--help") => false,
        ["mcp", ..] => !is_read_only_args(args),
        _ => false,
    }
}

/// A server or tool name: a plain word, not an option and not computed.
fn literal(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('-') && !is_computed_word(word)
}

/// The value of the single `--json` flag (`--json X` or `--json=X`), or `None`
/// inside `Some(None)` when the flags are empty; any other flag is `None`.
fn json_flag<'a>(flags: &[&'a str]) -> Option<Option<&'a str>> {
    match flags {
        [] => Some(None),
        ["--json", value] => Some(Some(*value)),
        [joined] => joined.strip_prefix("--json=").map(Some),
        _ => None,
    }
}

/// A text the shell may have rewritten before the program saw it.
fn may_expand(text: &str) -> bool {
    text.contains(['$', '`'])
}

/// What the command's redirections feed it: `Some(None)` no input redirect,
/// `Some(Some(body))` one here-document, `None` any other redirection (a file,
/// a here-string, a write) — except copying one descriptor onto another, which
/// moves no data (`2>&1`).
fn stdin_body(command: &SimpleCommand) -> Option<Option<String>> {
    let mut body = None;
    for redirect in &command.redirects {
        if redirect.is_heredoc() && redirect.reads_stdin() && body.is_none() {
            body = Some(redirect.heredoc_body.clone()?);
        } else if redirect.target.is_some() {
            return None;
        }
    }
    Some(body)
}

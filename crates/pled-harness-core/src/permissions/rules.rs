//! Persistent permission rules: `[permissions] allow` / `deny` in the user
//! config, and the per-project grants of the `AllowProject` answer
//! (see [`super::grants`]).
//!
//! A rule is `TOOL` or `TOOL:PATTERN`:
//! - `bash:WORD WORD …` — a command: exactly these words; `bash:WORD … *` — a
//!   command prefix: these words, then any arguments. Words are literal (no
//!   quoting, expansion or glob syntax); `*` may only end the rule. A program
//!   word without `/` names a command (a deny rule matches it under any
//!   directory); with `/` it names a file, relative to the project. `bash:`
//!   rules cover every tool that hands over shell commands: `bash`, the bash
//!   ops of `batch` (deny only) and a `monitor` command condition.
//! - `edit:GLOB` (every file-edit tool), `write:GLOB`, `multi_edit:GLOB` — the
//!   files a call writes. A relative glob is matched against the path inside
//!   the project only (a relative deny glob never covers a file outside it;
//!   use an absolute glob for that), an absolute one against the absolute
//!   path; `*` stays within one path segment, `**` crosses them.
//! - `TOOL` alone — every call of that tool (`bash` alone: every command).
//!
//! Matching never reads the prompt's title or detail: it uses the
//! [`PermissionSubject`] the tool attached, and shell commands are matched on
//! the parsed structure from `pled_harness_risk`, never on a raw string prefix.
//!
//! Precedence: a matching deny rule denies in every mode; a deny rule that
//! *might* match (a line it cannot read, options before the subcommand) turns
//! an allow into a prompt and disables allow rules for that call. Allow rules
//! only turn a prompt into an allow, and only for calls rated at most `Low`:
//! Plan-mode denials, catastrophic commands and `Confirm`-rated calls are out
//! of their reach, so for shell commands and file edits a rule never runs
//! unasked what Auto mode would not. An unrated tool (MCP, plugin — Auto asks
//! for those) is matched by name: naming it in an allow rule, or granting it
//! for the project, is a deliberate grant of that whole tool.
//!
//! Deny rules only see calls that ask for permission; a tool that never asks
//! (`webfetch`, `grep`, a plain `read`) is out of their reach.
//!
//! **Deny rules are a best-effort guard rail, not a sandbox.** They judge the
//! command line, not what a program does once it runs: a line they cannot see
//! through (a program that runs a handed-over command — `docker exec`, `ssh`,
//! `npx`, `git rebase -x` —, words spliced in at run time — `xargs -I`,
//! `env -S` —, inline code, an alias) fails closed to a prompt, never to a
//! silent allow, and a script, Makefile or package script that runs the
//! denied command internally is not seen at all. The safety boundary is the
//! risk gate and the permission prompt.
//!
//! Command-prefix grants are offered only for an allowlist of subcommands that
//! run nothing the caller names (`command::PREFIX_ALLOWLIST`); any other
//! command is offered as the exact line. A prefix rule never lifts a line that
//! hands a command to another program, nor one with a word the shell computes
//! (an expansion or a glob may stand for an option that names a command).

use std::path::{Component, Path, PathBuf};

use globset::{GlobBuilder, GlobMatcher};
use pled_harness_tools::PermissionSubject;
use pled_harness_types::RiskLevel;

use super::command;

/// Rules kept per list (config `allow`, config `deny`, one project's grants).
pub const MAX_RULES: usize = 256;
/// Longest rule accepted, in characters.
pub const MAX_RULE_CHARS: usize = 512;

/// The tools an `edit:` rule covers.
pub(crate) const EDIT_TOOLS: &[&str] = &["write", "edit", "multi_edit"];

/// Tools whose subject is one shell command that `bash:` rules allow, deny
/// and grant like a `bash` call.
const SHELL_TOOLS: &[&str] = &["bash", "monitor"];

/// Tools whose shell commands `bash:` deny rules see.
const COMMAND_TOOLS: &[&str] = &["bash", "batch", "monitor"];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RuleError {
    #[error("empty rule")]
    Empty,
    #[error("rule is longer than {MAX_RULE_CHARS} characters")]
    TooLong,
    #[error("invalid tool name `{0}`")]
    Tool(String),
    #[error("`{0}` rules take no pattern; write the tool name alone")]
    NoPattern(String),
    #[error("empty pattern after `:`")]
    EmptyPattern,
    #[error(
        "command word `{0}` contains shell syntax; rule words are literal and `*` may only end \
         the rule"
    )]
    Word(String),
    #[error("path glob `{0}`: {1}")]
    Glob(String, String),
    #[error("path glob `{0}` may not contain `..` or start with `~`")]
    PathEscape(String),
}

#[derive(Clone, Debug)]
pub struct Rule {
    text: String,
    tool: String,
    pattern: Pattern,
}

#[derive(Clone, Debug)]
pub(crate) enum Pattern {
    /// Every call of the tool.
    Any,
    /// A command: `words` exactly, or (`rest`) followed by any arguments.
    Command { words: Vec<String>, rest: bool },
    /// A path glob, relative to the project or (`absolute`) to `/`.
    Path { glob: GlobMatcher, absolute: bool },
}

impl Rule {
    pub fn parse(text: &str) -> Result<Self, RuleError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(RuleError::Empty);
        }
        if text.chars().count() > MAX_RULE_CHARS {
            return Err(RuleError::TooLong);
        }
        let (tool, pattern) = match text.split_once(':') {
            Some((tool, pattern)) => (tool.trim(), Some(pattern.trim())),
            None => (text, None),
        };
        let valid_tool = !tool.is_empty()
            && tool
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !valid_tool {
            return Err(RuleError::Tool(tool.to_string()));
        }
        let pattern = match pattern {
            None => Pattern::Any,
            Some("") => return Err(RuleError::EmptyPattern),
            Some(pattern) if tool == "bash" => command::pattern(pattern)?,
            Some(pattern) if EDIT_TOOLS.contains(&tool) => path_pattern(pattern)?,
            Some(_) => return Err(RuleError::NoPattern(tool.to_string())),
        };
        Ok(Self {
            text: text.to_string(),
            tool: tool.to_string(),
            pattern,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The tool name as written (`edit` also stands for every edit tool).
    pub fn tool(&self) -> &str {
        &self.tool
    }

    /// The tools this rule's name covers (`edit` stands for every edit tool; a rule that
    /// names a tool since merged into another, `memory_write`, covers the one that took
    /// its place).
    fn covers(&self, tool: &str) -> bool {
        self.tool == tool
            || (self.tool == "edit" && EDIT_TOOLS.contains(&tool))
            || pled_harness_tools::builtin::legacy::rule_covers(&self.tool, tool)
    }
}

fn path_pattern(pattern: &str) -> Result<Pattern, RuleError> {
    let escapes = pattern.starts_with('~')
        || Path::new(pattern)
            .components()
            .any(|c| matches!(c, Component::ParentDir));
    if escapes {
        return Err(RuleError::PathEscape(pattern.to_string()));
    }
    let glob = GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|error| RuleError::Glob(pattern.to_string(), error.kind().to_string()))?
        .compile_matcher();
    Ok(Pattern::Path {
        glob,
        absolute: pattern.starts_with('/'),
    })
}

/// Parse a rule list, keeping the valid ones (at most [`MAX_RULES`]) and a
/// message for each one dropped.
pub fn parse_list(texts: &[String], what: &str) -> (Vec<Rule>, Vec<String>) {
    let mut rules = Vec::new();
    let mut problems = Vec::new();
    for text in texts {
        if rules.len() == MAX_RULES {
            problems.push(format!("{what}: only the first {MAX_RULES} rules are used"));
            break;
        }
        match Rule::parse(text) {
            Ok(rule) => rules.push(rule),
            Err(error) => problems.push(format!("{what} rule {text:?} ignored: {error}")),
        }
    }
    (rules, problems)
}

/// The project a session works in: relative path globs are matched inside it.
#[derive(Clone, Debug, Default)]
pub struct Project {
    /// The session cwd as given.
    pub raw: PathBuf,
    /// The same, symlinks resolved.
    pub real: PathBuf,
}

impl Project {
    pub fn new(cwd: &Path) -> Self {
        Self {
            raw: cwd.to_path_buf(),
            // Without Windows' `\\?\` prefix: the paths it is compared with
            // (`canonicalize_best_effort`) have none, so a prefixed root matches nothing.
            real: cwd
                .canonicalize()
                .map(pled_harness_tools::strip_verbatim_prefix)
                .unwrap_or_else(|_| cwd.to_path_buf()),
        }
    }
}

/// One permission request, as the rules see it.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub subject: Option<&'a PermissionSubject>,
    pub risk: Option<RiskLevel>,
}

impl Call<'_> {
    /// Allow rules (and grants) reach only calls rated at most `Low`; an
    /// unrated call (an MCP or plugin tool) is matched by its name alone.
    pub fn liftable(&self) -> bool {
        matches!(self.risk, None | Some(RiskLevel::Safe | RiskLevel::Low))
    }

    fn commands(&self) -> Option<&[String]> {
        match self.subject {
            Some(PermissionSubject::Commands(commands)) => Some(commands),
            Some(PermissionSubject::Paths(_)) | None => None,
        }
    }

    fn paths(&self) -> Option<&[PathBuf]> {
        match self.subject {
            Some(PermissionSubject::Paths(paths)) => Some(paths),
            Some(PermissionSubject::Commands(_)) | None => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DenyVerdict {
    /// This deny rule matches.
    Denied(String),
    /// This deny rule may match: never allow without asking.
    Unsure(String),
    Clear,
}

/// Three-way match of one rule against one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Yes,
    Maybe,
    No,
}

/// The first deny rule that matches `call`, else the first that may.
pub fn deny_verdict(rules: &[Rule], call: &Call<'_>, project: &Project) -> DenyVerdict {
    // Parsed once per call, and only when a command rule applies.
    let mut invocations: Option<Vec<pled_harness_risk::Invocations>> = None;
    let mut unsure = None;
    for rule in rules {
        let hit = match &rule.pattern {
            Pattern::Any if rule.tool == "bash" => {
                let runs_shell = COMMAND_TOOLS.contains(&call.tool)
                    && call.commands().is_some_and(|c| !c.is_empty());
                bool_hit(call.tool == "bash" || runs_shell)
            }
            Pattern::Any => bool_hit(rule.covers(call.tool)),
            Pattern::Command { words, rest } => {
                if !COMMAND_TOOLS.contains(&call.tool) {
                    Hit::No
                } else {
                    match call.commands() {
                        Some(commands) => {
                            let parsed = invocations.get_or_insert_with(|| {
                                commands
                                    .iter()
                                    .map(|c| pled_harness_risk::invocations(c))
                                    .collect()
                            });
                            command::deny_hit(words, *rest, parsed, &project.raw)
                        }
                        // A monitor without a command condition runs none.
                        None if call.tool == "monitor" => Hit::No,
                        // A shell call whose command was not handed over
                        // cannot be shown not to match.
                        None => Hit::Maybe,
                    }
                }
            }
            Pattern::Path { glob, absolute } => {
                if !rule.covers(call.tool) {
                    Hit::No
                } else {
                    match call.paths() {
                        Some(paths) => bool_hit(
                            paths
                                .iter()
                                .any(|path| path_denied(path, glob, *absolute, project)),
                        ),
                        None => Hit::Maybe,
                    }
                }
            }
        };
        match hit {
            Hit::Yes => return DenyVerdict::Denied(rule.text.clone()),
            Hit::Maybe => {
                unsure.get_or_insert_with(|| rule.text.clone());
            }
            Hit::No => {}
        }
    }
    unsure.map_or(DenyVerdict::Clear, DenyVerdict::Unsure)
}

fn bool_hit(hit: bool) -> Hit {
    if hit { Hit::Yes } else { Hit::No }
}

/// Whether the allow rules cover the whole of `call`: every simple command
/// of a shell line, every file of an edit.
pub fn allowed(rules: &[&Rule], call: &Call<'_>, project: &Project) -> bool {
    if !call.liftable() {
        return false;
    }
    // A monitor's command condition is judged like a bash call.
    let shell = SHELL_TOOLS.contains(&call.tool) && call.commands().is_some();
    let applicable: Vec<&Rule> = rules
        .iter()
        .copied()
        .filter(|rule| {
            // A bare tool name (other than `bash` itself) never stands for
            // shell commands the call runs: `monitor` must not allow a
            // command monitor, nor `batch` a batch of shell ops.
            let name_over_commands = matches!(rule.pattern, Pattern::Any)
                && rule.tool != "bash"
                && call.commands().is_some_and(|commands| !commands.is_empty());
            !name_over_commands && (rule.covers(call.tool) || (shell && rule.tool == "bash"))
        })
        .collect();
    if applicable
        .iter()
        .any(|rule| matches!(rule.pattern, Pattern::Any))
    {
        return true;
    }
    match call.tool {
        _ if shell => {
            let prefixes: Vec<(&[String], bool)> = applicable
                .iter()
                .filter_map(|rule| match &rule.pattern {
                    Pattern::Command { words, rest } => Some((words.as_slice(), *rest)),
                    Pattern::Any | Pattern::Path { .. } => None,
                })
                .collect();
            match call.commands() {
                Some([command]) if !prefixes.is_empty() => command::allowed(command, &prefixes),
                Some(_) | None => false,
            }
        }
        tool if EDIT_TOOLS.contains(&tool) => {
            let globs: Vec<(&GlobMatcher, bool)> = applicable
                .iter()
                .filter_map(|rule| match &rule.pattern {
                    Pattern::Path { glob, absolute } => Some((glob, *absolute)),
                    Pattern::Any | Pattern::Command { .. } => None,
                })
                .collect();
            match call.paths() {
                Some(paths) if !paths.is_empty() && !globs.is_empty() => {
                    paths.iter().all(|path| path_allowed(path, &globs, project))
                }
                Some(_) | None => false,
            }
        }
        _ => false,
    }
}

/// The rule an `AllowProject` answer would persist for `call`, if any: a
/// `bash:` rule for a plain one-command shell line (see
/// [`command::suggest`]), the tool name for a tool that is matched by name.
/// File edits get none (the session answer covers a file being reworked);
/// neither do a batch and a monitor without a command.
pub fn suggest(call: &Call<'_>) -> Option<String> {
    if !call.liftable() {
        return None;
    }
    let rule = match call.tool {
        "bash" | "monitor" if call.commands().is_some() => match call.commands() {
            Some([command]) => command::suggest(command)?,
            Some(_) | None => return None,
        },
        // A bare `monitor` grant would also reach command monitors.
        "bash" | "monitor" => return None,
        "batch" => return None,
        tool if EDIT_TOOLS.contains(&tool) => return None,
        tool => tool.to_string(),
    };
    let parsed = Rule::parse(&rule).ok()?;
    (parsed.text.chars().count() <= pled_harness_types::TITLE_MAX_CHARS).then_some(parsed.text)
}

/// Allow side: the real (symlinks resolved) path must sit inside the project
/// for a relative glob, and no `..` may appear anywhere.
fn path_allowed(path: &Path, globs: &[(&GlobMatcher, bool)], project: &Project) -> bool {
    let has_parent = |p: &Path| p.components().any(|c| matches!(c, Component::ParentDir));
    if !path.is_absolute() || has_parent(path) {
        return false;
    }
    let real = pled_harness_tools::canonicalize_best_effort(path);
    if has_parent(&real) {
        return false;
    }
    globs.iter().any(|(glob, absolute)| {
        if *absolute {
            glob.is_match(&real)
        } else {
            real.strip_prefix(&project.real)
                .is_ok_and(|rel| !rel.as_os_str().is_empty() && glob.is_match(rel))
        }
    })
}

/// Deny side: the path as written (with `..` folded), and its real form,
/// against the project as given and as resolved — any match denies.
fn path_denied(path: &Path, glob: &GlobMatcher, absolute: bool, project: &Project) -> bool {
    let folded = fold_parents(path);
    let forms = [
        pled_harness_tools::canonicalize_best_effort(&folded),
        folded,
        pled_harness_tools::canonicalize_best_effort(path),
    ];
    forms.iter().any(|form| {
        if absolute {
            return glob.is_match(form);
        }
        [&project.raw, &project.real].iter().any(|root| {
            form.strip_prefix(root)
                .is_ok_and(|rel| !rel.as_os_str().is_empty() && glob.is_match(rel))
        })
    })
}

/// `a/b/../c` → `a/c`, lexically.
pub(crate) fn fold_parents(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod rules_tests;

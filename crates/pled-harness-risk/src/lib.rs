//! Deterministic risk classification for shell commands. Port of jcode's
//! `jcode-command-risk` (see `jcode/crates/jcode-command-risk/src/`): classify by
//! blast radius, bias toward recall, never touch the network.
//!
//! Tiers (`pled_harness_types::RiskLevel`):
//! - `Safe`: no destructive potential detected;
//! - `Low`: destructive but bounded (inside cwd, git-recoverable, temp dirs);
//! - `Confirm`: destructive target cannot be determined statically, or the
//!   line cannot be read statically at all;
//! - `Catastrophic`: would destroy home, root, credentials; never runs.
//!
//! Layers: [`tokenize`] lexes, [`shell`] finds every simple command the line
//! runs, `wrappers` finds the command behind `sudo`/`env`/`xargs`/`sh -c`; the
//! gate ([`classify`]), the Plan-mode check ([`is_read_only`]) and the
//! concurrency check ([`is_side_effect_free`]) all judge that one list.
//!
//! Every platform-dependent rule takes a [`Platform`] as data (`*_on` entry
//! points; the plain ones pass [`Platform::host`], the only `cfg!` of the
//! crate), so the Windows rules (drive and UNC paths, `cmd` / PowerShell
//! lines, `del`, `rd`, `Remove-Item`, `format`, `reg`, ...) are tested on Linux.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

mod android;
mod assess;
pub mod gate;
mod git;
mod handover;
mod idle;
mod inplace;
pub mod intercept;
mod invocations;
pub mod mcp_cli;
pub mod own_secrets;
pub mod paths;
pub mod platform;
mod pure;
pub mod readonly;
pub mod runners;
pub mod shell;
mod sinks;
pub mod tokenize;
mod windows;
mod wrappers;
pub mod write_targets;
mod writers;

use std::path::Path;

pub use idle::{ShellIdleKind, classify_shell_idle, classify_shell_idle_on};
pub use inplace::{edits_files_in_place, edits_files_in_place_on};
pub use invocations::{Argv, Invocations, invocations, invocations_on, is_computed_word};
pub use own_secrets::{is_never_attachable, is_never_attachable_on};
pub use platform::Platform;
pub use pled_harness_types::RiskLevel;
pub use pure::{is_side_effect_free, is_side_effect_free_on};
pub use readonly::{is_protected_read, is_protected_read_on};
pub use write_targets::{write_target_paths, write_target_paths_on};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RiskFinding {
    pub level: RiskLevel,
    /// Human-readable reason, shown to the model and in the permission prompt.
    pub reason: String,
    /// The path or argument that triggered it.
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RiskAssessment {
    pub level: RiskLevel,
    pub findings: Vec<RiskFinding>,
}

impl RiskAssessment {
    pub fn safe() -> Self {
        Self {
            level: RiskLevel::Safe,
            findings: Vec::new(),
        }
    }

    pub fn from_findings(findings: Vec<RiskFinding>) -> Self {
        let level = findings
            .iter()
            .map(|f| f.level)
            .max()
            .unwrap_or(RiskLevel::Safe);
        Self { level, findings }
    }

    /// One-line summary for prompts: the highest finding's reason.
    pub fn summary(&self) -> Option<&str> {
        self.findings
            .iter()
            .max_by_key(|f| f.level)
            .map(|f| f.reason.as_str())
    }

    /// Multi-line explanation of all findings.
    pub fn explanation(&self) -> String {
        let mut out = String::new();
        for finding in &self.findings {
            out.push_str("- ");
            out.push_str(&finding.reason);
            if let Some(target) = &finding.target {
                out.push_str(&format!(" (target: {target})"));
            }
            out.push('\n');
        }
        out
    }

    /// Whether this command may proceed without a reflection/confirmation prompt.
    pub fn runs_immediately(&self) -> bool {
        matches!(self.level, RiskLevel::Safe | RiskLevel::Low)
    }

    /// Whether any confirmation could ever unlock this.
    pub fn is_absolute_deny(&self) -> bool {
        matches!(self.level, RiskLevel::Catastrophic)
    }
}

/// Classify `command` (a shell string) executed with `cwd`.
pub fn classify(command: &str, cwd: &Path) -> RiskAssessment {
    gate::classify(command, cwd)
}

/// Classify `command` with an explicit `cwd` and `home` directory.
pub fn classify_with_home(command: &str, cwd: &Path, home: &Path) -> RiskAssessment {
    gate::classify_with_home(command, cwd, home)
}

/// [`classify_with_home`] for a command line of `platform`.
pub fn classify_on(platform: Platform, command: &str, cwd: &Path, home: &Path) -> RiskAssessment {
    gate::classify_on(platform, command, cwd, home)
}

/// True when every command the line runs is on the read-only allowlist, with
/// no writing redirection, substitution, or unreadable grammar. Used by Plan
/// mode.
pub fn is_read_only(command: &str) -> bool {
    readonly::is_read_only(command)
}

/// [`is_read_only`] for a command line of `platform`.
pub fn is_read_only_on(platform: Platform, command: &str) -> bool {
    readonly::is_read_only_on(platform, command)
}

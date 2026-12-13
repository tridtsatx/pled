//! What the client tells the user about a project's instruction files: a hint when files
//! written for other agents sit unread, and a warning when the instructions are large.
//! Both come from the snapshot's `InstructionsInfo` and are shown once per project.
//!
//! The shown-once list is `prefs.toml` `instruction_hints`: this module owns it, it holds at
//! most [`INSTRUCTION_HINTS_CAP`] keys (the oldest is dropped), and nothing else reads it.

use std::path::Path;

use pled_harness_i18n::t;
use pled_harness_types::{
    FOREIGN_INSTRUCTIONS_TARGET, INSTRUCTIONS_WARN_TOKENS, InstructionsInfo, ToastLevel,
};

use super::transcript::TranscriptRender;
use super::{ClientState, PrefsDelta};

#[cfg(test)]
#[path = "instructions_tests.rs"]
mod instructions_tests;

/// Projects remembered as already told; a hint for a project forgotten past this is shown again.
pub const INSTRUCTION_HINTS_CAP: usize = 64;

/// The hint list as loaded from `prefs.toml`: user-editable, so repeats and length are not trusted.
pub(crate) fn capped_hints(loaded: Vec<String>) -> Vec<String> {
    let mut hints: Vec<String> = Vec::new();
    for key in loaded {
        if !hints.contains(&key) {
            hints.push(key);
        }
    }
    let excess = hints.len().saturating_sub(INSTRUCTION_HINTS_CAP);
    hints.drain(..excess);
    hints
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    /// A snapshot landed: remember its instructions and say, once per project, what is
    /// unread or too large.
    pub(super) fn announce_instructions(&mut self, info: InstructionsInfo) {
        let cwd = self.cwd();
        if let Some(text) = found_notice(&info, &cwd)
            && self.mark_instruction_hint("found", &cwd)
        {
            self.push_notice_with_level(ToastLevel::Warn, text);
        }
        if let Some(text) = large_notice(&info, &cwd)
            && self.mark_instruction_hint("size", &cwd)
        {
            self.push_notice_with_level(ToastLevel::Warn, text);
        }
        self.instructions = info;
    }

    /// Record that `kind` was shown for `cwd`; `false` when it already was.
    fn mark_instruction_hint(&mut self, kind: &str, cwd: &Path) -> bool {
        let key = format!("{kind}:{}", cwd.display());
        if self.instruction_hints.contains(&key) {
            return false;
        }
        self.instruction_hints.push(key);
        let excess = self
            .instruction_hints
            .len()
            .saturating_sub(INSTRUCTION_HINTS_CAP);
        self.instruction_hints.drain(..excess);
        self.pending_prefs.merge(PrefsDelta {
            instruction_hints: Some(self.instruction_hints.clone()),
            ..PrefsDelta::default()
        });
        true
    }
}

/// `path` relative to `cwd` when it lies under it, else as is.
fn shown(path: &str, cwd: &Path) -> String {
    Path::new(path)
        .strip_prefix(cwd)
        .map_or_else(|_| path.to_string(), |rel| rel.display().to_string())
}

/// One line per file target found and not loaded.
fn found_lines(info: &InstructionsInfo, cwd: &Path) -> Vec<String> {
    info.disabled
        .iter()
        .map(|disabled| {
            let label = if disabled.target == FOREIGN_INSTRUCTIONS_TARGET {
                t!("app-instructions-foreign-label")
            } else {
                disabled.target.clone()
            };
            let mut paths: Vec<String> = disabled.found.iter().map(|p| shown(p, cwd)).collect();
            let unlisted = (disabled.count as usize).saturating_sub(paths.len());
            if unlisted > 0 {
                paths.push(t!("app-instructions-more", count = unlisted));
            }
            format!("  {label}: {}", paths.join(", "))
        })
        .collect()
}

/// The command that enables everything `info` found unread.
fn enable_command(info: &InstructionsInfo) -> String {
    let targets: Vec<&str> = info.disabled.iter().map(|d| d.target.as_str()).collect();
    format!("/instructions enable {}", targets.join(" "))
}

/// The hint for instruction files of other agents that are not loaded; `None` when there are none.
pub fn found_notice(info: &InstructionsInfo, cwd: &Path) -> Option<String> {
    if info.disabled.is_empty() {
        return None;
    }
    let mut lines = vec![t!("app-instructions-found")];
    lines.extend(found_lines(info, cwd));
    lines.push(t!(
        "app-instructions-found-hint",
        command = enable_command(info)
    ));
    Some(lines.join("\n"))
}

/// `$0.0012`-style price: cents when it is at least one, four places below.
fn usd(cost: f64) -> String {
    if cost >= 0.01 {
        format!("${cost:.2}")
    } else if cost >= 0.0001 {
        format!("${cost:.4}")
    } else {
        "<$0.0001".to_string()
    }
}

/// The warning for instructions cut by a cap or past [`INSTRUCTIONS_WARN_TOKENS`], with the
/// tokens and what they cost per request; `None` when the instructions are fine.
pub fn large_notice(info: &InstructionsInfo, cwd: &Path) -> Option<String> {
    if !info.oversized() {
        return None;
    }
    let mut reasons: Vec<String> = info
        .files
        .iter()
        .filter(|file| file.cut)
        .map(|file| {
            t!(
                "app-instructions-reason-file-cut",
                file = shown(&file.path, cwd),
                cap = info.file_cap_chars
            )
        })
        .collect();
    if info.total_cut {
        reasons.push(t!(
            "app-instructions-reason-total-cut",
            cap = info.total_cap_chars
        ));
    }
    if info.tokens > INSTRUCTIONS_WARN_TOKENS {
        reasons.push(t!(
            "app-instructions-reason-over",
            limit = INSTRUCTIONS_WARN_TOKENS
        ));
    }
    let mut lines = vec![t!(
        "app-instructions-large",
        tokens = info.tokens,
        reasons = reasons.join("; ")
    )];
    if let Some(cost) = info.request_cost_usd {
        lines.push(if info.cache_rate {
            t!("app-instructions-cost-cache", cost = usd(cost))
        } else {
            t!("app-instructions-cost-input", cost = usd(cost))
        });
    }
    lines.push(t!("app-instructions-large-hint"));
    Some(lines.join("\n"))
}

/// `/instructions`: the files read for this session and the ones left out.
pub fn instructions_status(info: &InstructionsInfo, cwd: &Path) -> String {
    let mut lines = Vec::new();
    if info.files.is_empty() {
        lines.push(t!("app-instructions-none"));
    } else {
        lines.push(t!("app-instructions-status", tokens = info.tokens));
        lines.extend(info.files.iter().map(|file| {
            let path = shown(&file.path, cwd);
            let line = if file.cut {
                t!(
                    "app-instructions-file-cut",
                    path = path,
                    tokens = file.tokens
                )
            } else {
                t!("app-instructions-file", path = path, tokens = file.tokens)
            };
            format!("  {line}")
        }));
    }
    if let Some(found) = found_notice(info, cwd) {
        lines.push(String::new());
        lines.push(found);
    }
    lines.join("\n")
}

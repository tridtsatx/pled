//! What the project instructions of a session are made of, as the daemon read
//! them (`SessionSnapshot.instructions`): the files in the system prompt, the
//! files for other agents that were found but are not enabled, and what the
//! prompt's share costs. Clients render the hint and the size warning from it.

use serde::{Deserialize, Serialize};

use crate::state::{LimitError, check_count};

/// Estimated tokens of project instructions past which a warning is shown:
/// they are sent with every request, and 8K tokens is a tenth of a 100K window
/// before the first message.
pub const INSTRUCTIONS_WARN_TOKENS: u32 = 8_000;
/// Files one report lists.
pub const INSTRUCTIONS_MAX_FILES: usize = 64;
/// Disabled targets one report lists.
pub const INSTRUCTIONS_MAX_DISABLED: usize = 16;
/// Paths one disabled target lists; the rest is counted in `count`.
pub const INSTRUCTIONS_MAX_FOUND: usize = 4;
/// `DisabledInstructions::target` that stands for every foreign-agent format
/// (`.cursor/rules`, `.clinerules`, Copilot, Windsurf, Codex): enabled with
/// `[context] discover_foreign_instructions`. Any other target is a file name
/// for `[context] instruction_files`.
pub const FOREIGN_INSTRUCTIONS_TARGET: &str = "foreign";

/// One instruction file in the system prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstructionFile {
    pub path: String,
    /// Estimated tokens of the file as the prompt holds it.
    pub tokens: u32,
    /// The file was longer than the per-file cap and went in cut.
    #[serde(default)]
    pub cut: bool,
}

/// Instruction files for another agent that exist in the project but are not
/// loaded, with what enables them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisabledInstructions {
    /// A file name (`CLAUDE.md`) or [`FOREIGN_INSTRUCTIONS_TARGET`].
    pub target: String,
    /// The first [`INSTRUCTIONS_MAX_FOUND`] paths found.
    pub found: Vec<String>,
    /// All files found, `found` included.
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InstructionsInfo {
    pub files: Vec<InstructionFile>,
    pub disabled: Vec<DisabledInstructions>,
    /// Estimated tokens of all instructions in the prompt, the combined cap applied.
    pub tokens: u32,
    /// The combined cap cut the instructions.
    #[serde(default)]
    pub total_cut: bool,
    /// The per-file and combined caps in characters, for the warning text.
    pub file_cap_chars: u32,
    pub total_cap_chars: u32,
    /// What `tokens` cost per request on the session's model; `None` when the
    /// catalog has no price for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_cost_usd: Option<f64>,
    /// `request_cost_usd` uses the cache-read price (a cached prefix), not the
    /// input price.
    #[serde(default)]
    pub cache_rate: bool,
}

impl InstructionsInfo {
    /// Whether the instructions are cut by a cap or exceed
    /// [`INSTRUCTIONS_WARN_TOKENS`].
    pub fn oversized(&self) -> bool {
        self.total_cut || self.tokens > INSTRUCTIONS_WARN_TOKENS || self.files.iter().any(|f| f.cut)
    }

    pub fn validate(&self) -> Result<(), LimitError> {
        check_count(
            "instruction files",
            self.files.len(),
            INSTRUCTIONS_MAX_FILES,
        )?;
        check_count(
            "disabled instructions",
            self.disabled.len(),
            INSTRUCTIONS_MAX_DISABLED,
        )?;
        for disabled in &self.disabled {
            check_count(
                "disabled instruction paths",
                disabled.found.len(),
                INSTRUCTIONS_MAX_FOUND,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "instructions_tests.rs"]
mod instructions_tests;

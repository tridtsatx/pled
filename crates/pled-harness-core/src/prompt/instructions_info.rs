//! The session's `InstructionsInfo` (snapshot field): what the prompt's instruction files
//! are, which files for other agents sit in the project unread, and what the instructions
//! cost per request.

use std::path::Path;

use pled_harness_types::{
    DisabledInstructions, FOREIGN_INSTRUCTIONS_TARGET, INSTRUCTIONS_MAX_DISABLED,
    INSTRUCTIONS_MAX_FILES, INSTRUCTIONS_MAX_FOUND, InstructionsInfo, Pricing,
};

use super::instructions::{INSTRUCTION_FILE_CAP_CHARS, InstructionSources, scan_instructions};

/// Files other agents keep their rules in that Pled Harness reads by name once
/// `[context] instruction_files` lists them. Everything else foreign is a format
/// (`discover_foreign_instructions`).
const OTHER_AGENT_FILES: [&str; 2] = ["CLAUDE.md", "GEMINI.md"];

/// Read the instruction files of `cwd` the way the prompt does and report them.
/// `pricing` is the session model's; blocking filesystem reads, a few small files.
pub fn instructions_info(
    cwd: &Path,
    home_config: Option<&Path>,
    cap_chars: usize,
    sources: &InstructionSources,
    pricing: Option<Pricing>,
) -> InstructionsInfo {
    let scan = scan_instructions(cwd, home_config, cap_chars, sources);
    let tokens = scan
        .text
        .as_deref()
        .map_or(0, pled_harness_types::estimate_tokens);
    let (request_cost_usd, cache_rate) = request_cost(tokens, pricing);
    let mut files = scan.files;
    files.truncate(INSTRUCTIONS_MAX_FILES);
    let mut disabled = disabled_instructions(cwd, sources);
    disabled.truncate(INSTRUCTIONS_MAX_DISABLED);
    InstructionsInfo {
        files,
        disabled,
        tokens,
        total_cut: scan.total_cut,
        file_cap_chars: INSTRUCTION_FILE_CAP_CHARS as u32,
        total_cap_chars: cap_chars.min(u32::MAX as usize) as u32,
        request_cost_usd,
        cache_rate,
    }
}

/// [`instructions_info`] for a session of `model` working in `cwd`, with the settings of
/// `config` and the user's config directory.
pub fn session_instructions_info(
    config: &pled_harness_types::Config,
    cwd: &Path,
    model: &str,
) -> InstructionsInfo {
    let home_config = pled_harness_config::Paths::discover()
        .config_file
        .parent()
        .map(Path::to_path_buf);
    instructions_info(
        cwd,
        home_config.as_deref(),
        config.context.instructions_cap_chars,
        &InstructionSources::from_config(&config.context),
        config.pricing_for(model),
    )
}

/// Cost of `tokens` sent with one request: at the cache-read price when the catalog has
/// one (the prefix is a cache hit from the second request on), else at the input price.
/// `None` for a model without a price, or a free one.
fn request_cost(tokens: u32, pricing: Option<Pricing>) -> (Option<f64>, bool) {
    let Some(pricing) = pricing else {
        return (None, false);
    };
    let (per_m, cache_rate) = match pricing.cache_read_per_m {
        Some(price) => (price, true),
        None => (pricing.input_per_m, false),
    };
    if per_m <= 0.0 {
        return (None, false);
    }
    (Some(f64::from(tokens) / 1_000_000.0 * per_m), cache_rate)
}

/// Instruction files for other agents in `cwd` and its ancestors that `sources` does not read.
fn disabled_instructions(cwd: &Path, sources: &InstructionSources) -> Vec<DisabledInstructions> {
    let mut out = Vec::new();
    for name in OTHER_AGENT_FILES {
        // With foreign discovery on, GEMINI.md is read as a Gemini rule file.
        let read =
            sources.names.iter().any(|n| n == name) || (name == "GEMINI.md" && sources.foreign);
        if read {
            continue;
        }
        let found: Vec<String> = cwd
            .ancestors()
            .map(|dir| dir.join(name))
            .filter(|path| path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
            .map(|path| path.display().to_string())
            .collect();
        if let Some(entry) = disabled_entry(name, found) {
            out.push(entry);
        }
    }
    if !sources.foreign {
        let found: Vec<String> = pled_harness_import::instructions::discover_instructions(cwd)
            .into_iter()
            // GEMINI.md is its own target above.
            .filter(|source| {
                source.kind != pled_harness_import::instructions::InstructionKind::Gemini
            })
            .map(|source| source.path.display().to_string())
            .collect();
        if let Some(entry) = disabled_entry(FOREIGN_INSTRUCTIONS_TARGET, found) {
            out.push(entry);
        }
    }
    out
}

fn disabled_entry(target: &str, found: Vec<String>) -> Option<DisabledInstructions> {
    if found.is_empty() {
        return None;
    }
    let count = found.len() as u32;
    Some(DisabledInstructions {
        target: target.to_string(),
        found: found.into_iter().take(INSTRUCTIONS_MAX_FOUND).collect(),
        count,
    })
}

#[cfg(test)]
#[path = "instructions_info_tests.rs"]
mod instructions_info_tests;

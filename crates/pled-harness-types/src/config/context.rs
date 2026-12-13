//! Session context, history, project instructions, rules and memory.

use serde::{Deserialize, Serialize};

use super::{EconomyConfig, IdleCacheConfig};

/// `[context] instruction_files` when the config does not set it.
pub fn default_instruction_files() -> Vec<String> {
    vec!["AGENTS.md".to_string(), "PLED.md".to_string()]
}

/// Whether `name` can be an `instruction_files` entry: a bare file name, never
/// a path, so the setting cannot reach outside the project and config tree.
pub fn is_instruction_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && name.trim() == name
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    /// Fraction of the context window that triggers compaction. Set, it overrides every
    /// tier's `compact_ceiling`; `None` leaves the ceiling to the tier profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compaction_threshold: Option<f32>,
    pub tool_output_cap_chars: usize,
    pub injection_cap_chars: usize,
    /// Total character budget for one batch of injected reports (sum over items).
    pub injection_budget_chars: usize,
    /// Cap for all instruction files together in the system prompt.
    pub instructions_cap_chars: usize,
    pub memory_cap_chars: usize,
    /// File names read from the config directory and from the working
    /// directory and each of its ancestors (default `AGENTS.md`, `PLED.md`);
    /// add `CLAUDE.md` or `GEMINI.md` to load rules kept for those agents.
    pub instruction_files: Vec<String>,
    /// Also read instruction files written for other agents (`.cursor/rules`,
    /// `.clinerules`, Copilot, Windsurf, Gemini, Codex) from the project tree.
    pub discover_foreign_instructions: bool,
    pub compaction_model: Option<String>,
    /// Recent messages kept verbatim after a summary compaction.
    pub keep_recent_messages: usize,
    /// Compaction aims to end at or below this fraction of the context window
    /// (default 0.40). Stages stop as soon as the target is met.
    pub compaction_target_ratio: f32,
    /// Tool results of the last N user turns are never shaken into stubs (default 6).
    pub keep_recent_turns: usize,
    /// Used when neither the provider nor the config knows the window.
    pub default_context_window: u32,
    /// Idle prompt-cache keep-warm / pre-expiry compaction (`[context.idle]`).
    pub idle: IdleCacheConfig,
    /// Weights of the context cost formula (`[context.economy]`).
    pub economy: EconomyConfig,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            compaction_threshold: None,
            tool_output_cap_chars: 16_000,
            injection_cap_chars: 4_000,
            injection_budget_chars: 24_000,
            instructions_cap_chars: 32_000,
            memory_cap_chars: 8_000,
            instruction_files: default_instruction_files(),
            discover_foreign_instructions: false,
            compaction_model: None,
            keep_recent_messages: 6,
            compaction_target_ratio: 0.40,
            keep_recent_turns: 6,
            default_context_window: 128_000,
            idle: IdleCacheConfig::default(),
            economy: EconomyConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    /// Model used to name the session after the first reply; default: session model.
    pub title_model: Option<String>,
    /// Transcript items sent in a snapshot / history page.
    pub history_page: u32,
    /// When the main agent stops on its own while the session plan still has
    /// open items, remind it and let it continue.
    pub plan_reminders: bool,
    /// Most plan reminders per user message; the budget resets when the user
    /// writes again.
    pub plan_reminders_max: u32,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            title_model: None,
            history_page: 200,
            plan_reminders: true,
            plan_reminders_max: 3,
        }
    }
}

/// `[rules]`: code-style guard rules (`pled-harness-rules`). Rule files live in
/// `<project>/.pled/rules/*.md` and `<config dir>/rules/*.md`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RulesConfig {
    /// Master switch; `false` disables scanning entirely.
    pub enabled: bool,
    /// Load the built-in packs (Rust, TypeScript/JavaScript, Python, Java, Go).
    pub builtin: bool,
    /// Rule names removed from every layer (built-in, global, project).
    pub disable: Vec<String>,
    /// Allow `mode: stream` rules to cut a write/edit call short while its
    /// arguments are still streaming. `false` = after-write checks only.
    pub stream: bool,
}

impl Default for RulesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            builtin: true,
            disable: Vec::new(),
            stream: true,
        }
    }
}

/// Where memory recall gets embeddings from (`[memory] embedder`). Off by default: recall is
/// then BM25 only and nothing is embedded, sent anywhere or downloaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryEmbedder {
    #[default]
    Off,
    /// A provider's `/embeddings` endpoint (`embedding_model`).
    Provider,
    /// A static model computed in this process (`local_model`), downloaded on request.
    Local,
}

impl MemoryEmbedder {
    pub const ALL: [MemoryEmbedder; 3] = [
        MemoryEmbedder::Off,
        MemoryEmbedder::Provider,
        MemoryEmbedder::Local,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MemoryEmbedder::Off => "off",
            MemoryEmbedder::Provider => "provider",
            MemoryEmbedder::Local => "local",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str().eq_ignore_ascii_case(s.trim()))
    }
}

/// `[memory]`: shared (global) and per-project agent memory (`pled-harness-memory`). The prompt
/// injection size reuses `[context].memory_cap_chars`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// Inject pinned entries + a recent index into the system prompt.
    pub enabled: bool,
    /// Semantic recall on top of BM25 (rank fusion): off, a provider's embeddings, or a local
    /// static model.
    pub embedder: MemoryEmbedder,
    /// `embedder = "provider"`: the `provider/model` route of an embedding model.
    pub embedding_model: String,
    /// `embedder = "local"`: id of a downloadable model (empty = the default one).
    pub local_model: String,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            embedder: MemoryEmbedder::Off,
            embedding_model: String::new(),
            local_model: String::new(),
        }
    }
}

//! What the context window is made of, item by item (`Request::ContextBreakdown`).
//!
//! Computed by the daemon from the session's own prompt and history with no
//! model call; every token figure is a local estimate (`estimate_tokens`), not
//! what the provider billed. Prune marks are heuristics over the history, and
//! are labelled as such wherever they are shown.

use serde::{Deserialize, Serialize};

/// Items one breakdown carries: history older than the newest ones is folded
/// into one item per kind, so the reply stays small on a long session.
pub const MAX_CONTEXT_ITEMS: usize = 400;
/// Chars of an item label or note.
pub const CONTEXT_TEXT_MAX_CHARS: usize = 160;

/// What an item is, which decides its colour in the composition bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    System,
    Tools,
    /// AGENTS.md, PLED.md, CLAUDE.md and imported instructions.
    Files,
    Memory,
    Summary,
    User,
    Assistant,
    /// A tool call and its result.
    Tool,
    /// Subagent reports and other harness messages.
    Agent,
}

/// One slice of the window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextItem {
    /// Stable while the item stays in the history: the key `PruneContext.keep` names.
    pub id: String,
    pub kind: ContextKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub tokens: u32,
    /// Why the heuristic would drop this item; `None` when it would not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// A point where the provider's prompt cache is estimated to end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheBreakpoint {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Tokens before the breakpoint, counted the way the items are.
    pub at_tokens: u32,
}

/// The session's context, in request order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBreakdown {
    pub items: Vec<ContextItem>,
    pub breakpoints: Vec<CacheBreakpoint>,
    /// Sum of `items`.
    pub total_tokens: u32,
    /// Tool results already replaced by a stub in this history.
    pub pruned_items: u32,
    /// `false` when the system prompt could not be rendered yet (nothing was
    /// sent in this session): its dynamic part is missing from the items.
    pub prompt_complete: bool,
}

impl ContextBreakdown {
    /// Tokens the heuristic would drop, skipping the ids in `keep`.
    pub fn prunable_tokens(&self, keep: &[String]) -> u32 {
        self.items
            .iter()
            .filter(|item| item.mark.is_some() && !keep.contains(&item.id))
            .fold(0, |sum, item| sum.saturating_add(item.tokens))
    }
}

/// Caps `text` to [`CONTEXT_TEXT_MAX_CHARS`] chars on one line.
pub fn context_text(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    if flat.chars().count() <= CONTEXT_TEXT_MAX_CHARS {
        return flat.to_string();
    }
    let head: String = flat.chars().take(CONTEXT_TEXT_MAX_CHARS - 1).collect();
    format!("{head}…")
}

#[cfg(test)]
#[path = "context_breakdown_tests.rs"]
mod context_breakdown_tests;

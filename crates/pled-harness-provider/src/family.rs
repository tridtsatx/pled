//! Vendor family classification for model ids and routes.
//!
//! Used by the subagent model policy in `pled-harness-core` so a same-family spawn
//! (e.g. Claude Opus → Claude Sonnet, or Gemini Carbon → Gemini Neon across
//! providers) proceeds without prompting the user.

#[cfg(test)]
#[path = "family_tests.rs"]
mod family_tests;

/// Effort suffixes that may be appended to a model id (`claude-sonnet-5-5-low`,
/// `gemini-4-neon-high`, `gpt-5.4-xhigh`, …). Longest first so compound names
/// match before their tails.
const EFFORT_SUFFIXES: &[&str] = &[
    "-extra-high",
    "-x-high",
    "-xhigh",
    "-minimal",
    "-medium",
    "-high",
    "-low",
    "-med",
    "-max",
    "-none",
];

/// `(id prefix, vendor family)` table, checked in order after stripping any
/// `provider/` prefix, lowercasing, and dropping trailing effort suffixes.
const FAMILY_PREFIXES: &[(&str, &str)] = &[
    ("claude-", "claude"),
    ("opus-", "claude"),
    ("sonnet-", "claude"),
    ("haiku-", "claude"),
    ("fable-", "claude"),
    ("gemini-", "gemini"),
    ("gpt-", "gpt"),
    ("deepseek", "deepseek"),
    ("glm", "glm"),
    ("kimi", "kimi"),
    ("qwen", "qwen"),
    ("grok", "grok"),
    ("mistral", "mistral"),
    ("devstral", "mistral"),
    ("codestral", "mistral"),
    ("minimax", "minimax"),
    ("llama", "llama"),
];

/// Exact bare names (without a trailing `-`) that still name a family.
const EXACT_FAMILIES: &[(&str, &str)] = &[("claude", "claude"), ("gemini", "gemini")];

/// Vendor family of `model_id`, ignoring any `provider/` prefix and trailing
/// effort suffixes. Returns `None` for unrecognized ids so unknown pairs
/// never match each other silently.
pub fn model_family(model_id: &str) -> Option<&'static str> {
    let bare = model_id
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if bare.is_empty() {
        return None;
    }

    let base = strip_effort_suffix(&bare);

    if let Some(&(_, family)) = EXACT_FAMILIES.iter().find(|&&(name, _)| name == base) {
        return Some(family);
    }

    if let Some(&(_, family)) = FAMILY_PREFIXES
        .iter()
        .find(|&&(prefix, _)| base.starts_with(prefix))
    {
        return Some(family);
    }

    if is_o_series(base) {
        return Some("gpt");
    }

    None
}

fn strip_effort_suffix(id: &str) -> &str {
    for suffix in EFFORT_SUFFIXES {
        if let Some(rest) = id.strip_suffix(suffix)
            && !rest.is_empty()
        {
            return rest;
        }
    }
    id
}

/// OpenAI reasoning o-series (`o1`, `o3`, `o3-mini`, `o4-mini`, …): `'o'` followed
/// by an ASCII digit, with no ASCII letter immediately after the digit (avoids
/// matching unrelated names like `o1abc` while keeping `o3-mini` or `o10`).
fn is_o_series(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() >= 2
        && bytes[0] == b'o'
        && bytes[1].is_ascii_digit()
        && bytes.get(2).is_none_or(|b| !b.is_ascii_alphabetic())
}

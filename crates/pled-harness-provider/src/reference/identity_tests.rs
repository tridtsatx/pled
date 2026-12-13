use super::*;

/// Keys a reference catalog lists, as `key_of` spells them.
const LISTED: &[&str] = &[
    "claude-opus-5-5",
    "claude-sonnet-4-5",
    "claude-3-7-sonnet-thinking",
    "gpt-5-5",
    "gpt-5-5-pro",
    "gpt-4",
    "gpt-4o",
    "gpt-oss-120b",
    "o3-mini",
    "qwen3",
    "qwen3-max",
    "qwen3-5-397b-a17b",
    "deepseek",
    "deepseek-v3",
    "gemini-2-0-flash",
    "kimi-k2",
    "mistral-large",
    "claude-sonnet-4",
    "claude-3-5-haiku",
    "gemini-2-5-pro",
    "swe-2-1",
];

fn found(raw: &str) -> Option<String> {
    resolve(raw, |key| LISTED.iter().find(|listed| **listed == key)).map(|r| r.key)
}

#[test]
fn gateway_spellings_land_on_the_reference_id() {
    let table: &[(&str, &str)] = &[
        // Exact, namespaced, dotted versions, case.
        ("claude-opus-5-5", "claude-opus-5-5"),
        ("anthropic/claude-opus-5-5", "claude-opus-5-5"),
        ("anthropic/claude-opus-5.5", "claude-opus-5-5"),
        ("Anthropic/Claude-Opus-5.5", "claude-opus-5-5"),
        ("openai/gpt-5.5", "gpt-5-5"),
        // Bedrock / Vertex region and vendor prefixes with version suffixes.
        ("global.anthropic.claude-opus-5-5-v1:0", "claude-opus-5-5"),
        (
            "us.anthropic.claude-sonnet-4-5-20250929-v1:0",
            "claude-sonnet-4-5",
        ),
        // Snapshot dates and tags.
        ("claude-sonnet-4-5-20250929", "claude-sonnet-4-5"),
        ("gpt-4o-2024-08-06", "gpt-4o"),
        ("gpt-4-0613", "gpt-4"),
        ("gemini-2.0-flash-001", "gemini-2-0-flash"),
        ("kimi-k2-0905", "kimi-k2"),
        // Billing / routing tags and markers.
        ("claude-opus-5-5:free", "claude-opus-5-5"),
        ("claude-opus-5-5-free", "claude-opus-5-5"),
        ("gpt-5.5:cloud", "gpt-5-5"),
        ("deepseek-v3-fp8", "deepseek-v3"),
        // Reseller brackets.
        ("[Kiro] claude-opus-5-5", "claude-opus-5-5"),
        ("【reseller】 gpt-5.5 [stream]", "gpt-5-5"),
        // Size tags fold into the key, not away from it.
        ("gpt-oss:120b", "gpt-oss-120b"),
        ("openai/gpt-oss-120b", "gpt-oss-120b"),
        // An effort pinned on the id.
        ("o3-mini-high", "o3-mini"),
        // A thinking variant listed as such.
        (
            "anthropic/claude-3.7-sonnet:thinking",
            "claude-3-7-sonnet-thinking",
        ),
    ];
    for (raw, want) in table {
        assert_eq!(found(raw).as_deref(), Some(*want), "{raw}");
    }
}

/// The version sits somewhere else than where the catalog lists it, with or
/// without the other decorations.
#[test]
fn a_version_in_another_place_lands_on_the_listed_spelling() {
    let table: &[(&str, &str)] = &[
        ("claude-4-sonnet", "claude-sonnet-4"),
        ("claude-sonnet-4", "claude-sonnet-4"),
        ("anthropic/claude-4-sonnet-20250514", "claude-sonnet-4"),
        ("claude-4-5-sonnet", "claude-sonnet-4-5"),
        ("claude-haiku-3-5", "claude-3-5-haiku"),
        ("claude-haiku-3.5", "claude-3-5-haiku"),
        ("us.anthropic.claude-haiku-3-5-v1:0", "claude-3-5-haiku"),
        ("gemini-pro-2.5", "gemini-2-5-pro"),
        ("2.5-gemini-pro", "gemini-2-5-pro"),
        // Dots, dashes and underscores name the same version.
        ("swe-2.1", "swe-2-1"),
        ("SWE_2_1", "swe-2-1"),
    ];
    for (raw, want) in table {
        assert_eq!(found(raw).as_deref(), Some(*want), "{raw}");
    }
}

#[test]
fn moving_a_version_never_joins_different_models() {
    for raw in [
        // A different version stays a different model.
        "claude-5-sonnet",
        "claude-sonnet-3",
        "gemini-3-pro",
        // A family word the catalog does not list.
        "claude-4-sonnet-mini",
        "claude-4-opus",
        // More than one version run: left as it is.
        "claude-4-sonnet-5",
    ] {
        assert_eq!(found(raw), None, "{raw}");
    }
}

#[test]
fn version_moves_offers_every_other_position() {
    assert_eq!(
        version_moves("claude-4-sonnet"),
        ["4-claude-sonnet", "claude-sonnet-4"]
    );
    assert_eq!(
        version_moves("claude-3-7-sonnet"),
        ["3-7-claude-sonnet", "claude-sonnet-3-7"]
    );
    assert!(version_moves("qwen3-max").is_empty(), "qwen3 is a word");
    assert!(version_moves("gpt-4o").is_empty());
    assert!(version_moves("a-1-b-2").is_empty(), "two runs");
}

#[test]
fn different_models_never_match() {
    for raw in [
        // A family word is never stripped.
        "gpt-5.5-mini",
        "claude-opus-5-5-fast",
        // A version is never stripped down to a bare family.
        "deepseek-v4",
        "mistral-large-2411",
        "qwen3-coder",
        // Another size, or a size the listing does not state.
        "gpt-oss:20b",
        "qwen3.5:397b",
        // A thinking variant is not its base model.
        "claude-opus-5-5-thinking",
        "claude-opus-5-5:thinking",
        // Opaque gateway ids.
        "@modal/GLM-5-2-FP8",
        "",
        "[only brackets]",
    ] {
        assert_eq!(found(raw), None, "{raw}");
    }
}

#[test]
fn pro_and_base_stay_apart_both_ways() {
    assert_eq!(found("gpt-5.5-pro").as_deref(), Some("gpt-5-5-pro"));
    assert_eq!(found("gpt-5.5").as_deref(), Some("gpt-5-5"));
    assert_eq!(found("qwen3-max").as_deref(), Some("qwen3-max"));
    assert_eq!(found("qwen3").as_deref(), Some("qwen3"));
    let only_base = |key: &str| (key == "gpt-5-5").then_some(&());
    assert!(resolve("gpt-5.5-pro", only_base).is_none());
    let only_pro = |key: &str| (key == "gpt-5-5-pro").then_some(&());
    assert!(resolve("gpt-5.5", only_pro).is_none());
}

#[test]
fn identity_agreement_guards() {
    let agree = |a: &str, b: &str| Identity::of(a).agrees(&Identity::of(b));
    assert!(agree("claude-opus-5-5", "claude-opus-5-5-free"));
    assert!(agree("claude-opus-5-5-v1", "claude-opus-5-5"));
    assert!(agree("o3-mini-high", "o3-mini"));
    assert!(
        !agree("o3-mini-high", "o3-mini-low"),
        "two different pinned efforts"
    );
    assert!(!agree("gpt-5-5", "gpt-5-5-pro"), "family word");
    assert!(!agree("gpt-4", "gpt-4o"), "revision word");
    assert!(!agree("claude-opus-5-5", "claude-opus-5-1"), "revision");
    assert!(!agree("qwen3-30b-a3b", "qwen3-235b-a22b"), "size");
    assert!(
        !agree("claude-opus-5-5-thinking", "claude-opus-5-5"),
        "thinking"
    );
    assert!(
        !agree("deepseek-v3", "deepseek"),
        "a version only one side has"
    );
}

#[test]
fn match_kinds() {
    let lookup = |key: &str| LISTED.iter().find(|listed| **listed == key);
    let exact = resolve("anthropic/claude-opus-5.5", lookup).map(|r| (r.exact, r.effort_variant));
    assert_eq!(exact, Some((true, false)));
    let stripped = resolve("claude-opus-5-5-free", lookup).map(|r| (r.exact, r.effort_variant));
    assert_eq!(stripped, Some((false, false)));
    let effort = resolve("o3-mini-high", lookup).map(|r| (r.exact, r.effort_variant));
    assert_eq!(effort, Some((false, true)));
}

#[test]
fn keys_fold_tags_by_what_they_name() {
    assert_eq!(key_of("gpt-oss:120b"), "gpt-oss-120b");
    assert_eq!(
        key_of("claude-3.7-sonnet:thinking"),
        "claude-3-7-sonnet-thinking"
    );
    assert_eq!(key_of("model:free"), "model");
    assert_eq!(
        key_of("anthropic.claude-opus-4-5-v1:0"),
        "anthropic-claude-opus-4-5-v1"
    );
    assert_eq!(key_of("claude-opus-4-5-v1:0@us"), "claude-opus-4-5-v1");
    assert_eq!(
        core("global.anthropic.claude-opus-5-5-v1:0"),
        Some("claude-opus-5-5-v1:0")
    );
    assert_eq!(
        core("openrouter/anthropic/claude-opus-5.5"),
        Some("claude-opus-5.5")
    );
    assert_eq!(
        core("gpt-5.5"),
        Some("gpt-5.5"),
        "a version dot is no prefix"
    );
}

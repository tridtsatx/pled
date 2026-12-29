use std::sync::Arc;

use pled_harness_types::{Effort, EffortUpdate, Message, ProviderDialect};

use super::{EffortUpdateWire, effort_update_wire, has_effort_updates, pinned_initial_effort};

#[test]
fn anthropic_supports_claude_5_adaptive_models() {
    for model in [
        "claude-fable-5.1",
        "claude-fable-5-2",
        "claude-mythos-5.1",
        "claude-mythos-5-2",
        "claude-opus-5",
        "claude-opus-5.5",
        "claude-sonnet-5-5",
        "claude-haiku-5.5",
    ] {
        assert_eq!(
            effort_update_wire(
                "anthropic",
                "https://api.anthropic.com",
                ProviderDialect::Anthropic,
                model,
            ),
            Some(EffortUpdateWire::AnthropicOutputConfig),
            "{model}"
        );
    }
    assert_eq!(
        effort_update_wire(
            "anthropic",
            "https://api.anthropic.com",
            ProviderDialect::Anthropic,
            "claude-opus-4-6",
        ),
        None
    );
    assert_eq!(
        effort_update_wire(
            "anthropic",
            "https://api.anthropic.com",
            ProviderDialect::Anthropic,
            "claude-sonnet-4-5",
        ),
        None
    );
    assert_eq!(
        effort_update_wire(
            "anthropic",
            "https://proxy.example.com",
            ProviderDialect::Anthropic,
            "claude-opus-5",
        ),
        None
    );
}

#[test]
fn codex_responses_supports_gpt6_and_gpt56_but_rejects_pro() {
    for model in [
        "gpt-6-astra",
        "gpt-6-sol",
        "gpt-6-luna",
        "gpt-6.1-sol",
        "gpt-6.1-terra",
        "gpt-6.2-astra",
        "gpt-6.2-sol",
        "gpt-6.2-sol-healthcare",
        "gpt-5.6",
        "gpt-5.6-luna",
        "gpt-5.6-sol",
        "gpt-5.6-terra",
    ] {
        assert_eq!(
            effort_update_wire(
                "openai",
                "https://chatgpt.com/backend-api/codex/responses",
                ProviderDialect::Codex,
                model,
            ),
            Some(EffortUpdateWire::OpenAiResponsesConfigUpdate),
            "{model}"
        );
    }
    for rejected in ["gpt-6-pro", "gpt-6.1-sol-pro", "gpt-5.3-codex", "o3-mini"] {
        assert_eq!(
            effort_update_wire(
                "openai",
                "https://api.openai.com/v1/responses",
                ProviderDialect::Codex,
                rejected,
            ),
            None,
            "{rejected}"
        );
    }
}

#[test]
fn openrouter_relays_claude_and_gpt6_only() {
    for model in [
        "anthropic/claude-fable-5.1",
        "anthropic/claude-opus-5",
        "anthropic/claude-opus-5.5",
        "anthropic/claude-sonnet-5.5",
        "anthropic/claude-haiku-5.5",
        "openai/gpt-6-astra",
        "openai/gpt-6-sol",
        "openai/gpt-6-luna",
        "openai/gpt-6.1-sol",
        "openai/gpt-6.1-terra",
        "openai/gpt-6.2-astra",
        "openai/gpt-6.2-sol",
    ] {
        assert_eq!(
            effort_update_wire(
                "openrouter",
                "https://openrouter.ai/api/v1",
                ProviderDialect::OpenAiCompatible,
                model,
            ),
            Some(EffortUpdateWire::OpenRouterChatConfigUpdate),
            "{model}"
        );
    }
    for rejected in [
        "openai/gpt-5.6-luna",
        "openai/gpt-6-sol-pro",
        "anthropic/claude-mythos-5.1",
        "deepseek/deepseek-v4-pro",
        "google/gemini-4-argon",
        "x-ai/grok-4.7",
        "z-ai/glm-5.3",
    ] {
        assert_eq!(
            effort_update_wire(
                "openrouter",
                "https://openrouter.ai/api/v1",
                ProviderDialect::OpenAiCompatible,
                rejected,
            ),
            None,
            "{rejected}"
        );
    }
}

#[test]
fn other_providers_and_models_do_not_support_effort_updates() {
    for (id, url, model) in [
        ("deepseek", "https://api.deepseek.com", "deepseek-v4-pro"),
        (
            "gemini",
            "https://generativelanguage.googleapis.com",
            "gemini-4-neon",
        ),
        ("xai", "https://api.x.ai/v1", "grok-4.7"),
        ("moonshot", "https://api.moonshot.ai/v1", "kimi-k3"),
        ("zai", "https://api.z.ai/api/paas/v4", "glm-5.3"),
        ("ollama", "http://localhost:11434/v1", "gpt-oss-120b"),
        (
            "mistral",
            "https://api.mistral.ai/v1",
            "mistral-large-latest",
        ),
    ] {
        assert_eq!(
            effort_update_wire(id, url, ProviderDialect::OpenAiCompatible, model),
            None,
            "{id}/{model}"
        );
    }
}

#[test]
fn pinned_initial_effort_reads_first_update_from() {
    let u1 = Message::user("first");
    let mut u2 = Message::user("second");
    u2.meta.effort_before = Some(EffortUpdate {
        from: Effort::Low,
        to: Effort::High,
    });
    let mut u3 = Message::user("third");
    u3.meta.effort_before = Some(EffortUpdate {
        from: Effort::High,
        to: Effort::Max,
    });
    let msgs = vec![Arc::new(u1), Arc::new(u2), Arc::new(u3)];
    assert!(has_effort_updates(&msgs));
    assert_eq!(pinned_initial_effort(&msgs, Effort::Max), Effort::Low);

    let plain = vec![Arc::new(Message::user("only"))];
    assert!(!has_effort_updates(&plain));
    assert_eq!(
        pinned_initial_effort(&plain, Effort::Medium),
        Effort::Medium
    );
}

use super::*;

#[test]
fn gpt_5_6_and_later_keep_the_prefix_thirty_minutes() {
    for model in [
        "gpt-5.6",
        "gpt-5.6-codex",
        "GPT-5.7-mini",
        "gpt-6",
        "gpt-6.1-sol",
    ] {
        assert_eq!(openai_ttl(model), OPENAI_30_MIN_TTL, "{model}");
    }
}

#[test]
fn extended_retention_models_keep_thirty_minutes_with_or_without_a_date() {
    for model in [
        "gpt-5.5",
        "gpt-5.5-pro",
        "gpt-5.1-codex-max",
        "gpt-5",
        "gpt-5-codex",
        "gpt-4.1-2025-04-14",
    ] {
        assert_eq!(openai_ttl(model), OPENAI_30_MIN_TTL, "{model}");
    }
}

#[test]
fn other_openai_models_use_the_in_memory_lower_bound() {
    for model in [
        "gpt-4o",
        "gpt-5-mini",
        "gpt-4.1-mini",
        "o3",
        "o4-mini-2025-04-16",
    ] {
        assert_eq!(openai_ttl(model), OPENAI_IN_MEMORY_TTL, "{model}");
    }
}

#[test]
fn compat_hosts_resolve_only_where_a_lifetime_is_documented() {
    assert_eq!(
        openai_compat_ttl("api.openai.com", "gpt-5.6"),
        Some(OPENAI_30_MIN_TTL)
    );
    assert_eq!(
        openai_compat_ttl("openrouter.ai", "openai/gpt-4o"),
        Some(OPENAI_IN_MEMORY_TTL)
    );
    // The markers `compat_cache` sets on `anthropic/*` ask for the default lifetime.
    assert_eq!(
        openai_compat_ttl("openrouter.ai", "anthropic/claude-sonnet-4.5"),
        Some(ANTHROPIC_TTL)
    );
    for host in [
        "api.moonshot.ai",
        "api.z.ai",
        "localhost",
        "generativelanguage.googleapis.com",
    ] {
        assert_eq!(openai_compat_ttl(host, "gpt-5.6"), None, "{host}");
    }
}

fn config(base_url: &str) -> pled_harness_types::ProviderConfig {
    pled_harness_types::ProviderConfig {
        base_url: base_url.to_string(),
        ..Default::default()
    }
}

#[test]
fn providers_answer_through_the_trait() {
    use crate::Provider;
    let defaults = pled_harness_types::ProviderDefaults::default();
    let compat = |url: &str| {
        crate::OpenAiCompat::new("p", config(url), defaults.clone(), None, Default::default())
            .expect("valid provider")
    };
    assert_eq!(
        compat("https://api.openai.com/v1").prompt_cache_ttl("gpt-5.6"),
        Some(OPENAI_30_MIN_TTL)
    );
    assert_eq!(
        compat("https://api.moonshot.ai/v1").prompt_cache_ttl("kimi-k2"),
        None
    );

    let codex = |url: &str| {
        crate::codex::Codex::from_api_key(
            "openai",
            config(url),
            defaults.clone(),
            Some("k".to_string()),
            Default::default(),
        )
        .expect("valid provider")
    };
    assert_eq!(
        codex("https://api.openai.com/v1").prompt_cache_ttl("gpt-4o"),
        Some(OPENAI_IN_MEMORY_TTL)
    );
    assert_eq!(
        codex("https://gateway.example/v1").prompt_cache_ttl("gpt-4o"),
        None
    );

    // Anthropic's breakpoints live 5 minutes: the idle keep-warm works without a `ttl`.
    let anthropic = crate::anthropic::Anthropic::new(
        "anthropic",
        config("https://api.anthropic.com/v1"),
        defaults.clone(),
        Some("k".to_string()),
        Default::default(),
    )
    .expect("valid provider");
    assert_eq!(
        anthropic.prompt_cache_ttl("claude-sonnet-5-5"),
        Some(ANTHROPIC_TTL)
    );
    // Replay is a property of the wire and the model, not of reasoning effort alone.
    assert!(compat("https://opencode.ai/zen/go/v1").resends_reasoning("deepseek-v4.1-flash"));
    assert!(anthropic.resends_reasoning("claude-sonnet-5-5"));
    assert!(!compat("https://api.openai.com/v1").resends_reasoning("gpt-5.6"));
    // The Responses wire replays encrypted reasoning items: a cut can lose them there.
    assert!(codex("https://api.openai.com/v1").resends_reasoning("gpt-5.6"));
    // ...but not for a model it sends none for (`reasoning = false` pinned).
    let mut off = config("https://api.openai.com/v1");
    off.reasoning = Some(false);
    let no_reasoning = crate::codex::Codex::from_api_key(
        "openai",
        off,
        defaults.clone(),
        Some("k".to_string()),
        Default::default(),
    )
    .expect("valid provider");
    assert!(!no_reasoning.resends_reasoning("gpt-5.6"));

    let mock = crate::MockProvider::new("mock");
    assert_eq!(mock.prompt_cache_ttl("m"), None);
    mock.set_prompt_cache_ttl(Some(OPENAI_IN_MEMORY_TTL));
    assert_eq!(mock.prompt_cache_ttl("m"), Some(OPENAI_IN_MEMORY_TTL));
}

#[test]
fn warm_request_appends_one_fixed_ping_and_caps_output() {
    let base = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "m".to_string(),
        system_static: "s".to_string(),
        system_dynamic: "d".to_string(),
        messages: crate::shared(vec![Message::user("hi")]),
        tools: Vec::new(),
        effort: None,
        max_output_tokens: None,
        cache_key: None,
        wait_observer: Default::default(),
    };
    let warm = warm_request(base.clone());
    assert_eq!(warm.messages.len(), 2);
    assert_eq!(warm.messages[0], base.messages[0]);
    assert_eq!(warm.messages[1].text(), WARM_PING_TEXT);
    assert_eq!(warm.max_output_tokens, Some(WARM_MAX_OUTPUT_TOKENS));
    assert_eq!(warm.system_static, base.system_static);
    assert_eq!(warm_request(base), warm, "two pings are byte-identical");
}

use super::*;
use std::collections::HashSet;

#[test]
fn test_ids_and_aliases_unique() {
    let mut seen_ids = HashSet::new();
    let mut seen_aliases = HashSet::new();

    for p in LOGIN_PROVIDERS {
        assert!(seen_ids.insert(p.id), "duplicate provider id: {}", p.id);
        for &alias in p.aliases {
            assert!(
                seen_aliases.insert(alias),
                "duplicate provider alias: {alias} in {}",
                p.id
            );
        }
    }

    let mut orders: Vec<u8> = LOGIN_PROVIDERS.iter().map(|p| p.order).collect();
    let sorted = {
        let mut o = orders.clone();
        o.sort_unstable();
        o.dedup();
        o
    };
    orders.dedup();
    assert_eq!(orders, sorted, "orders must be unique and listed ascending");
}

#[test]
fn test_find_by_id() {
    let ids = [
        "openai",
        "openai-api",
        "anthropic",
        "openrouter",
        "moonshot",
        "kimi-code",
        "zai",
        "zai-coding",
        "opencode-zen",
        "opencode-go",
        "gemini",
        "devin",
        "ollama",
        "lmstudio",
        "custom",
        "claude-sub",
        "antigravity",
    ];

    for id in ids {
        let provider = find(id);
        assert!(provider.is_some(), "should find provider by id: {id}");
        assert_eq!(provider.unwrap().id, id);
    }
}

#[test]
fn anthropic_is_api_key_only_and_claude_subscription_is_the_cli() {
    // The Claude API: an API key, never an OAuth login.
    let anthropic = find("anthropic").expect("anthropic API-key entry");
    assert_eq!(anthropic.auth_kind, AuthKind::ApiKey);
    assert_eq!(anthropic.display_name, "Anthropic (API key)");
    for name in ["claude-api", "anthropic-api"] {
        assert_eq!(find(name).map(|p| p.id), Some("anthropic"), "{name}");
    }
    // No login row but the CLI one may be a Claude subscription.
    assert!(find("claude").is_none(), "a bare `claude` is ambiguous");
    for p in LOGIN_PROVIDERS {
        if p.id == "claude-sub" || p.id == "anthropic" {
            continue;
        }
        assert!(!p.id.contains("claude") && !p.id.contains("anthropic"));
    }
    // The subscription goes through the unmodified Claude Code binary.
    let claude_sub = find("claude-sub").expect("claude-sub external CLI entry");
    assert_eq!(claude_sub.auth_kind, AuthKind::ExternalCli);
    assert_eq!(claude_sub.display_name, "Claude subscription (Claude Code)");
    assert_eq!(claude_sub.detail, "via Claude Code CLI");

    let agy = find("antigravity").expect("antigravity external CLI entry");
    assert_eq!(agy.auth_kind, AuthKind::ExternalCli);
    assert_eq!(agy.display_name, "Antigravity");
    assert_eq!(agy.detail, "via agy CLI");
}

#[test]
fn test_find_by_alias() {
    let openai = find("chatgpt").expect("find openai via chatgpt");
    assert_eq!(openai.id, "openai");
    assert_eq!(openai.auth_kind, AuthKind::OAuth);

    let kimi = find("kimi").expect("find moonshot via kimi");
    assert_eq!(kimi.id, "moonshot");
    assert_eq!(kimi.auth_kind, AuthKind::ApiKey);

    let gemini = find("google-ai-studio").expect("find gemini");
    assert_eq!(gemini.id, "gemini");

    let devin = find("cognition").expect("find devin via cognition");
    assert_eq!(devin.id, "devin");

    let custom = find("compat").expect("find custom via compat");
    assert_eq!(custom.id, "custom");
}

#[test]
fn test_find_case_insensitive_and_whitespace() {
    assert_eq!(find("  OPENAI  ").map(|p| p.id), Some("openai"));
    assert_eq!(find("ChatGPT").map(|p| p.id), Some("openai"));
    assert_eq!(find("  OpenRouter  ").map(|p| p.id), Some("openrouter"));
    assert_eq!(find("Z.AI Coding Plan").map(|p| p.id), Some("zai-coding"));
}

#[test]
fn test_find_unknown_returns_none() {
    assert!(find("unknown-provider-xyz").is_none());
    assert!(find("").is_none());
    assert!(find("   ").is_none());
}

#[test]
fn aliases_never_shadow_another_providers_id() {
    let ids: HashSet<&str> = LOGIN_PROVIDERS.iter().map(|p| p.id).collect();
    for p in LOGIN_PROVIDERS {
        for alias in p.aliases {
            assert!(!ids.contains(alias), "alias {alias} of {} is an id", p.id);
        }
    }
}

#[test]
fn curated_providers_resolve_by_id_and_alias() {
    for (name, id) in [
        ("alibaba-token-plan", "alibaba-token-plan"),
        ("qwen-token-plan", "alibaba-token-plan"),
        ("Qwen Token Plan (CN)", "alibaba-token-plan-cn"),
        ("dashscope", "alibaba"),
        ("together", "togetherai"),
        ("nim", "nvidia"),
        ("kimi-global", "kimi-code-global"),
        ("tokenhub", "tencent-token-plan"),
    ] {
        assert_eq!(find(name).map(|p| p.id), Some(id), "{name}");
    }
    for id in [
        "deepseek",
        "xai",
        "groq",
        "cerebras",
        "mistral",
        "fireworks-ai",
        "deepinfra",
        "nebius",
        "chutes",
        "synthetic",
        "huggingface",
        "siliconflow-cn",
        "ollama-cloud",
        "minimax-cn",
        "minimax-coding-plan-cn",
        "alibaba-cn",
        "alibaba-coding-plan",
        "alibaba-coding-plan-cn",
        "zhipuai",
        "zhipuai-coding-plan",
        "volcengine-coding-plan",
        "tencent-token-plan-intl",
        "stepfun-step-plan",
        "deepgram",
        "elevenlabs",
    ] {
        let p = find(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(p.auth_kind, AuthKind::ApiKey, "{id}");
        assert!(
            p.detail.contains("API_KEY") || p.detail.contains("HF_TOKEN"),
            "{id}"
        );
    }
}

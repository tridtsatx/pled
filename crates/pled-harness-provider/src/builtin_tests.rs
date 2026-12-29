use std::collections::HashSet;

use pled_harness_auth::catalog::{AuthKind, find};
use pled_harness_types::ProviderKind;

use super::*;

#[test]
fn ids_are_unique_and_urls_are_well_formed() {
    let metas: Vec<(&str, Option<&str>, &[&str])> = pled_harness_config::builtin_provider_metas()
        .iter()
        .map(|m| (m.id, m.api_key_env, m.hosts))
        .collect();
    let full: Vec<(&str, Option<&str>, &[&str])> = builtin_providers()
        .map(|b| (b.id, b.api_key_env, b.hosts))
        .collect();
    assert_eq!(
        metas, full,
        "pled-harness-config::builtin_provider_metas must stay in 1:1 parity with builtin_providers()"
    );
    let mut expected_ids: Vec<&str> = builtin_providers().map(|b| b.id).collect();
    expected_ids.extend(["opencode", "devin", "claude-sub", "antigravity"]);
    expected_ids.sort_unstable();
    let mut config_ids: Vec<&str> = pled_harness_types::BUILTIN_PROVIDER_IDS.to_vec();
    config_ids.sort_unstable();
    assert_eq!(
        config_ids, expected_ids,
        "pled-harness-types::BUILTIN_PROVIDER_IDS must stay in 1:1 parity with builtin_providers() + synthesized/external-cli providers"
    );
    let mut seen = HashSet::new();
    for b in builtin_providers() {
        assert!(seen.insert(b.id), "duplicate builtin id {}", b.id);
        assert!(
            b.base_url.starts_with("https://") || b.base_url.starts_with("http://localhost"),
            "{}: bad base url {}",
            b.id,
            b.base_url
        );
        assert!(!b.base_url.ends_with('/'), "{}: trailing slash", b.id);
    }
}

#[test]
fn every_builtin_has_a_matching_login_entry() {
    for b in builtin_providers() {
        let login = find(b.id).unwrap_or_else(|| panic!("no login entry for {}", b.id));
        assert_eq!(login.id, b.id);
        assert_eq!(login.auth_kind, b.auth, "{}: auth kind drift", b.id);
    }
}

#[test]
fn required_providers_and_urls() {
    let url = |id: &str| find_builtin(id).map(|b| b.base_url).unwrap_or("");
    assert_eq!(url("openrouter"), "https://openrouter.ai/api/v1");
    assert_eq!(url("moonshot"), "https://api.moonshot.ai/v1");
    assert_eq!(url("kimi-code"), "https://api.kimi.com/coding/v1");
    assert_eq!(url("zai"), "https://api.z.ai/api/paas/v4");
    assert_eq!(url("zai-coding"), "https://api.z.ai/api/coding/paas/v4");
    assert_eq!(url("opencode-zen"), "https://opencode.ai/zen/v1");
    assert_eq!(url("opencode-go"), "https://opencode.ai/zen/go/v1");
    assert_eq!(url("openai-api"), "https://api.openai.com/v1");
    assert_eq!(url("anthropic"), "https://api.anthropic.com/v1");
    assert_eq!(
        url("gemini"),
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );
    assert_eq!(
        find_builtin("openai").map(|b| b.kind),
        Some(ProviderKind::Codex)
    );
}

#[test]
fn env_vars_match_the_documented_names() {
    let env = |id: &str| find_builtin(id).and_then(|b| b.api_key_env);
    assert_eq!(env("openrouter"), Some("OPENROUTER_API_KEY"));
    assert_eq!(env("anthropic"), Some("ANTHROPIC_API_KEY"));
    assert_eq!(env("moonshot"), Some("MOONSHOT_API_KEY"));
    assert_eq!(env("kimi-code"), Some("KIMI_API_KEY"));
    assert_eq!(env("zai"), Some("ZAI_API_KEY"));
    assert_eq!(env("zai-coding"), Some("ZAI_API_KEY"));
    assert_eq!(env("opencode-zen"), Some("OPENCODE_API_KEY"));
    assert_eq!(env("opencode-go"), Some("OPENCODE_API_KEY"));
    assert_eq!(env("openai-api"), Some("OPENAI_API_KEY"));
    assert_eq!(env("gemini"), Some("GEMINI_API_KEY"));
}

#[test]
fn to_config_carries_models_and_env() {
    let cfg = find_builtin("zai-coding").expect("zai-coding").to_config();
    assert_eq!(cfg.api_key_env.as_deref(), Some("ZAI_API_KEY"));
    assert!(cfg.catalog);
    assert!(cfg.models.iter().any(|m| m.id == "glm-5.3-flash"));
}

#[test]
fn anthropic_is_the_api_key_builtin_with_current_models() {
    let anthropic = find_builtin("anthropic").expect("anthropic builtin");
    assert_eq!(anthropic.kind, ProviderKind::Anthropic);
    assert_eq!(anthropic.auth, AuthKind::ApiKey);
    assert_eq!(anthropic.display_name, "Anthropic (API key)");
    let ids: Vec<&str> = anthropic.models.iter().map(|m| m.id).collect();
    assert_eq!(
        ids,
        [
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2"
        ]
    );
    // Only this entry speaks to Anthropic; the subscription is the CLI transport.
    for b in builtin_providers() {
        assert_eq!(
            b.id == "anthropic",
            b.base_url.contains("anthropic.com"),
            "{}",
            b.id
        );
        assert!(!b.id.contains("claude"), "{}", b.id);
    }
}

#[test]
fn opencode_go_does_not_ship_stale_kimi_k27_code_static_model() {
    let opencode_go = find_builtin("opencode-go").expect("opencode-go");
    assert!(opencode_go.catalog);
    assert!(
        !opencode_go.models.iter().any(|m| m.id == "kimi-k2.7-code"),
        "stale kimi-k2.7-code must not be shipped statically for opencode-go"
    );
    assert!(opencode_go.models.is_empty());
}

#[test]
fn is_builtin_static_models_distinguishes_builtin_fallback_from_user_config() {
    let moonshot = find_builtin("moonshot").expect("moonshot").to_config();
    assert!(is_builtin_static_models("moonshot", &moonshot.models));
    assert!(!is_builtin_static_models(
        "custom-provider",
        &moonshot.models
    ));

    let mut customized = moonshot.models;
    customized[0].reasoning = Some(true);
    assert!(!is_builtin_static_models("moonshot", &customized));
}

#[test]
fn every_api_key_login_entry_has_a_builtin() {
    for login in pled_harness_auth::catalog::LOGIN_PROVIDERS {
        if login.auth_kind == pled_harness_auth::catalog::AuthKind::ApiKey && login.id != "custom" {
            assert!(
                find_builtin(login.id).is_some(),
                "no builtin for {}",
                login.id
            );
        }
    }
}

#[test]
fn curated_providers_have_the_documented_endpoints() {
    let url = |id: &str| find_builtin(id).map(|b| b.base_url).unwrap_or("");
    for (id, expected) in [
        (
            "alibaba-token-plan",
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
        ),
        (
            "alibaba-token-plan-cn",
            "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
        ),
        (
            "alibaba-coding-plan",
            "https://coding-intl.dashscope.aliyuncs.com/v1",
        ),
        (
            "alibaba-coding-plan-cn",
            "https://coding.dashscope.aliyuncs.com/v1",
        ),
        (
            "alibaba",
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        ),
        (
            "alibaba-cn",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
        ),
        ("minimax", "https://api.minimax.io/v1"),
        ("minimax-cn", "https://api.minimaxi.com/v1"),
        ("minimax-coding-plan", "https://api.minimax.io/v1"),
        ("groq", "https://api.groq.com/openai/v1"),
        ("deepseek", "https://api.deepseek.com"),
        ("xai", "https://api.x.ai/v1"),
        ("kimi-code-global", "https://api.kimi.ai/coding/v1"),
        ("zhipuai", "https://open.bigmodel.cn/api/paas/v4"),
        (
            "zhipuai-coding-plan",
            "https://open.bigmodel.cn/api/coding/paas/v4",
        ),
        (
            "volcengine-coding-plan",
            "https://ark.cn-beijing.volces.com/api/coding/v3",
        ),
        (
            "tencent-token-plan",
            "https://tokenhub.tencentmaas.com/plan/v3",
        ),
        (
            "tencent-token-plan-intl",
            "https://tokenhub-intl.tencentcloudmaas.com/plan/v3",
        ),
        ("stepfun-step-plan", "https://api.stepfun.ai/step_plan/v1"),
    ] {
        assert_eq!(url(id), expected, "{id}");
    }
}

/// A key is bound to its region and its plan: two ids may share a variable only
/// where one vendor issues a single key for both (Z.AI / Zhipu, OpenCode).
#[test]
fn key_variables_are_shared_only_where_one_key_serves_both() {
    let env = |id: &str| find_builtin(id).and_then(|b| b.api_key_env);
    assert_eq!(
        env("alibaba-token-plan"),
        Some("ALIBABA_TOKEN_PLAN_API_KEY")
    );
    assert_ne!(env("alibaba-token-plan"), env("alibaba-token-plan-cn"));
    assert_ne!(env("alibaba"), env("alibaba-cn"));
    assert_ne!(env("minimax"), env("minimax-coding-plan"));
    assert_ne!(env("minimax-coding-plan"), env("minimax-coding-plan-cn"));
    assert_ne!(env("kimi-code"), env("kimi-code-global"));
    assert_ne!(env("siliconflow"), env("siliconflow-cn"));
    assert_ne!(env("tencent-token-plan"), env("tencent-token-plan-intl"));
    assert_eq!(env("zhipuai"), env("zhipuai-coding-plan"));
    let mut shared: Vec<(&str, &str)> = Vec::new();
    for a in builtin_providers() {
        for b in builtin_providers() {
            if a.id < b.id && a.api_key_env.is_some() && a.api_key_env == b.api_key_env {
                shared.push((a.id, b.id));
            }
        }
    }
    shared.sort_unstable();
    assert_eq!(
        shared,
        [
            ("opencode-go", "opencode-zen"),
            ("zai", "zai-coding"),
            ("zhipuai", "zhipuai-coding-plan"),
        ]
    );
}

#[test]
fn every_curated_provider_lists_models_and_a_catalog() {
    for b in builtin_providers().filter(|b| b.auth == AuthKind::ApiKey) {
        assert!(b.catalog, "{}: catalog", b.id);
        assert!(b.api_key_env.is_some(), "{}: env", b.id);
    }
    for id in ["alibaba-token-plan", "deepseek", "mistral", "groq"] {
        assert!(!find_builtin(id).expect(id).models.is_empty(), "{id}");
    }
}

#[test]
fn builtin_hosts_do_not_pick_a_foreign_compat() {
    // Two entries sharing a host must share their wire quirks, or the first
    // one in the table silently decides for a user's custom entry.
    for a in builtin_providers() {
        for b in builtin_providers() {
            if a.hosts.iter().any(|h| b.hosts.contains(h)) {
                assert_eq!(
                    format!("{:?}", a.compat),
                    format!("{:?}", b.compat),
                    "{} and {} share a host but not a compat",
                    a.id,
                    b.id
                );
            }
        }
    }
}

/// Every provider Pled Harness ships has a brand icon (`pled_harness_types::brand`), bar
/// the ones no icon set draws. A new builtin without a mapping fails here, so
/// the picker never shows a generic cloud for a provider we know.
#[test]
fn every_builtin_provider_has_a_brand_icon_unless_listed() {
    const NO_ICON: &[&str] = &["synthetic", "custom", "deepgram", "elevenlabs"];
    let ids = builtin_providers().map(|b| (b.id, Some(b.base_url))).chain(
        pled_harness_auth::catalog::LOGIN_PROVIDERS
            .iter()
            .map(|p| (p.id, None)),
    );
    for (id, base_url) in ids {
        if NO_ICON.contains(&id) {
            continue;
        }
        assert!(
            pled_harness_types::brand::icon_key(id, base_url).is_some(),
            "{id} has no brand icon: add it to pled_harness_types::brand"
        );
    }
}

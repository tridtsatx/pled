use std::collections::HashMap;
use std::ffi::OsString;

use super::{
    AGY_STRIP_ENV, AGY_STRIP_PREFIXES, CLAUDE_STRIP_ENV, merge_no_proxy_loopback, sanitize_env,
    sanitize_env_for, sanitize_env_with_prefixes,
};

fn to_map(entries: Vec<(OsString, OsString)>) -> HashMap<String, String> {
    entries
        .into_iter()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    items
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

#[test]
fn claude_env_strips_billing_auth_model_and_pled_secrets() {
    let inherited = pairs(&[
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/alice"),
        ("HTTPS_PROXY", "http://proxy:8080"),
        ("ANTHROPIC_API_KEY", "sk-ant-secret"),
        ("ANTHROPIC_AUTH_TOKEN", "bearer-secret"),
        ("ANTHROPIC_BASE_URL", "https://evil.example"),
        ("ANTHROPIC_MODEL", "claude-3-haiku"),
        ("ANTHROPIC_DEFAULT_MODEL", "claude-3-opus"),
        ("CLAUDE_CODE_USE_BEDROCK", "1"),
        ("CLAUDE_CODE_USE_VERTEX", "1"),
        ("CLAUDE_CODE_USE_FOUNDRY", "1"),
        ("CLAUDE_CODE_EFFORT_LEVEL", "low"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "oauth-override"),
        ("CLAUDECODE", "1"),
        ("OPENAI_API_KEY", "sk-openai"),
        ("OPENROUTER_API_KEY", "sk-or"),
        ("GEMINI_API_KEY", "AIza-secret"),
        ("CUSTOM_PROVIDER_API_KEY", "custom-secret"),
    ]);

    let forced = &[("DISABLE_AUTO_COMPACT", "1")];
    let extra = vec![("CUSTOM_TEST_ENV".to_string(), "ok".to_string())];

    let env = to_map(sanitize_env(inherited, CLAUDE_STRIP_ENV, forced, &extra));

    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
    assert_eq!(env.get("HOME").map(String::as_str), Some("/home/alice"));
    assert_eq!(
        env.get("HTTPS_PROXY").map(String::as_str),
        Some("http://proxy:8080")
    );
    assert_eq!(
        env.get("DISABLE_AUTO_COMPACT").map(String::as_str),
        Some("1")
    );
    assert_eq!(env.get("CUSTOM_TEST_ENV").map(String::as_str), Some("ok"));

    for stripped in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_MODEL",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_EFFORT_LEVEL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDECODE",
        "OPENAI_API_KEY",
        "OPENROUTER_API_KEY",
        "GEMINI_API_KEY",
        "CUSTOM_PROVIDER_API_KEY",
    ] {
        assert!(
            !env.contains_key(stripped),
            "{stripped} should have been stripped from Claude env"
        );
    }
}

#[test]
fn agy_env_strips_google_api_key_vertex_and_pled_secrets() {
    let inherited = pairs(&[
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/alice"),
        ("HTTPS_PROXY", "http://corp-proxy:8080"),
        ("GEMINI_API_KEY", "AIza-gemini"),
        ("GOOGLE_API_KEY", "AIza-google"),
        ("GOOGLE_GENAI_USE_VERTEXAI", "true"),
        ("GOOGLE_GENAI_USE_ENTERPRISE", "true"),
        ("GOOGLE_CLOUD_PROJECT", "my-gcp-project"),
        ("GOOGLE_CLOUD_QUOTA_PROJECT", "my-quota-project"),
        ("GOOGLE_CLOUD_LOCATION", "us-central1"),
        ("GOOGLE_APPLICATION_CREDENTIALS", "/tmp/creds.json"),
        ("GOOGLE_GEMINI_BASE_URL", "https://custom.example"),
        ("GOOGLE_VERTEX_BASE_URL", "https://vertex.example"),
        ("AGY_ADC_AUTH", "1"),
        ("AGY_ACCOUNT", "corp@example.com"),
        ("AGY_BUSINESS_PAYGO_TIER", "enterprise"),
        ("AGY_LLM_GATEWAY_URL", "https://gw.example"),
        ("AGY_LLM_GATEWAY_TOKEN", "gw-secret"),
        ("ANTIGRAVITY_LS_ADDRESS", "127.0.0.1:9999"),
        ("ANTIGRAVITY_CSRF_TOKEN", "csrf-secret"),
        ("ANTIGRAVITY_CONVERSATION_ID", "conv-123"),
        ("ANTIGRAVITY_PROJECT_ID", "proj-123"),
        ("ANTIGRAVITY_PERM_GRANTS", "all"),
        ("ANTIGRAVITY_SIDECAR_ID", "sidecar-1"),
        ("ANTIGRAVITY_SIDECAR_TOKEN", "sidecar-tok"),
        ("ANTIGRAVITY_SIDECAR_URL", "http://127.0.0.1:8888"),
        ("ANTIGRAVITY_SIDECAR_CUSTOM", "custom-sidecar"),
        ("OPENAI_API_KEY", "sk-openai"),
        ("ZAI_API_KEY", "sk-zai"),
        ("MY_CUSTOM_API_KEY", "sk-custom"),
    ]);

    let forced = &[("AGY_CLI_AUTO_COMPACT_OVERRIDE", "100%")];
    let extra = vec![("FAKE_AGY_LOG".to_string(), "/tmp/log".to_string())];

    let env = to_map(sanitize_env_with_prefixes(
        inherited,
        AGY_STRIP_ENV,
        AGY_STRIP_PREFIXES,
        forced,
        &extra,
    ));

    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
    assert_eq!(env.get("HOME").map(String::as_str), Some("/home/alice"));
    assert_eq!(
        env.get("HTTPS_PROXY").map(String::as_str),
        Some("http://corp-proxy:8080")
    );
    assert_eq!(
        env.get("AGY_CLI_AUTO_COMPACT_OVERRIDE").map(String::as_str),
        Some("100%")
    );
    assert_eq!(
        env.get("FAKE_AGY_LOG").map(String::as_str),
        Some("/tmp/log")
    );

    for stripped in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_ENTERPRISE",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_QUOTA_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_GEMINI_BASE_URL",
        "GOOGLE_VERTEX_BASE_URL",
        "AGY_ADC_AUTH",
        "AGY_ACCOUNT",
        "AGY_BUSINESS_PAYGO_TIER",
        "AGY_LLM_GATEWAY_URL",
        "AGY_LLM_GATEWAY_TOKEN",
        "ANTIGRAVITY_LS_ADDRESS",
        "ANTIGRAVITY_CSRF_TOKEN",
        "ANTIGRAVITY_CONVERSATION_ID",
        "ANTIGRAVITY_PROJECT_ID",
        "ANTIGRAVITY_PERM_GRANTS",
        "ANTIGRAVITY_SIDECAR_ID",
        "ANTIGRAVITY_SIDECAR_TOKEN",
        "ANTIGRAVITY_SIDECAR_URL",
        "ANTIGRAVITY_SIDECAR_CUSTOM",
        "OPENAI_API_KEY",
        "ZAI_API_KEY",
        "MY_CUSTOM_API_KEY",
    ] {
        assert!(
            !env.contains_key(stripped),
            "{stripped} should have been stripped from agy env"
        );
    }
}

#[test]
fn extra_env_overrides_forced_and_inherited() {
    let inherited = pairs(&[("DISABLE_AUTO_COMPACT", "0"), ("EXISTING", "old")]);
    let forced = &[("DISABLE_AUTO_COMPACT", "1")];
    let extra = vec![
        ("EXISTING".to_string(), "new".to_string()),
        ("DISABLE_AUTO_COMPACT".to_string(), "custom".to_string()),
    ];

    let env = to_map(sanitize_env(inherited, CLAUDE_STRIP_ENV, forced, &extra));
    assert_eq!(env.get("EXISTING").map(String::as_str), Some("new"));
    assert_eq!(
        env.get("DISABLE_AUTO_COMPACT").map(String::as_str),
        Some("custom")
    );
}

#[test]
fn windows_names_are_the_same_variable_in_any_case() {
    // Windows keeps the case a variable was set in but looks it up without it: a lower-case
    // `anthropic_base_url` still redirects Claude Code, and a lower-case duplicate of a forced
    // variable must not survive beside it.
    let inherited = pairs(&[
        ("anthropic_base_url", "https://proxy.invalid"),
        ("Disable_Auto_Compact", "0"),
        ("Path", "C:\\bin"),
    ]);
    let forced = &[("DISABLE_AUTO_COMPACT", "1")];
    let extra = vec![("PATH".to_string(), "D:\\tools".to_string())];

    let env = sanitize_env_for(
        inherited.clone(),
        CLAUDE_STRIP_ENV,
        &[],
        forced,
        &extra,
        true,
    );
    let names: Vec<String> = env
        .iter()
        .map(|(k, _)| k.to_string_lossy().to_ascii_uppercase())
        .collect();
    assert!(
        !names.contains(&"ANTHROPIC_BASE_URL".to_string()),
        "{names:?}"
    );
    let env = to_map(env);
    assert_eq!(env.len(), 2, "{env:?}");
    assert_eq!(
        env.get("Disable_Auto_Compact").map(String::as_str),
        Some("1")
    );
    assert_eq!(env.get("Path").map(String::as_str), Some("D:\\tools"));

    // Elsewhere the names are exact: another case is another variable.
    let env = to_map(sanitize_env_for(
        inherited,
        CLAUDE_STRIP_ENV,
        &[],
        forced,
        &extra,
        false,
    ));
    assert!(env.contains_key("anthropic_base_url"));
    assert_eq!(
        env.get("Disable_Auto_Compact").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        env.get("DISABLE_AUTO_COMPACT").map(String::as_str),
        Some("1")
    );
}

#[test]
fn merge_no_proxy_loopback_preserves_existing_and_adds_missing() {
    assert_eq!(merge_no_proxy_loopback(None), "127.0.0.1,localhost,::1");
    assert_eq!(
        merge_no_proxy_loopback(Some("corp.internal, LOCALHOST")),
        "corp.internal,LOCALHOST,127.0.0.1,::1"
    );
    assert_eq!(
        merge_no_proxy_loopback(Some("127.0.0.1,localhost,::1")),
        "127.0.0.1,localhost,::1"
    );
}

use super::*;

#[test]
fn builtin_ids_map_by_id() {
    for (id, want) in [
        ("openai", "openai"),
        ("openai-api", "openai"),
        ("claude-sub", "claude"),
        ("antigravity", "antigravity"),
        ("devin", "devin"),
        ("togetherai", "together"),
        ("alibaba-token-plan-cn", "qwen"),
        ("zhipuai", "zhipu"),
        ("kimi-code-global", "kimi"),
        ("opencode-go", "opencode"),
    ] {
        assert_eq!(icon_key(id, None), Some(want), "{id}");
    }
    assert_eq!(icon_key("synthetic", None), None);
    assert_eq!(icon_key("custom", None), None);
}

#[test]
fn a_custom_provider_is_matched_by_its_endpoint_host() {
    // The owner's custom `Qwen` entry on the Qwen Token Plan endpoint.
    let plan = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
    assert_eq!(icon_key("Qwen", Some(plan)), Some("qwen"));
    assert_eq!(icon_key("mine", Some(plan)), Some("qwen"));
    assert_eq!(
        icon_key("work", Some("https://api.deepseek.com/v1")),
        Some("deepseek")
    );
    assert_eq!(
        icon_key("w", Some("https://user@api.z.ai:443/api/coding/paas/v4")),
        Some("zai")
    );
    assert_eq!(
        icon_key("w", Some("https://API.Groq.com/openai/v1")),
        Some("groq")
    );
}

#[test]
fn the_id_wins_and_unknown_endpoints_have_no_icon() {
    assert_eq!(
        icon_key("opencode", Some("https://proxy.example.com/v1")),
        Some("opencode")
    );
    assert_eq!(icon_key("mine", Some("https://example.com/v1")), None);
    assert_eq!(icon_key("mine", Some("http://localhost:8080/v1")), None);
    // A suffix needs a dot boundary: `notz.ai` is not `z.ai`.
    assert_eq!(icon_key("mine", Some("https://notz.ai/v1")), None);
    assert_eq!(icon_key("mine", Some("")), None);
    assert_eq!(icon_key("mine", None), None);
}

#[test]
fn every_icon_key_has_a_vendor_name() {
    for key in icon_keys() {
        assert!(vendor_name(key).is_some(), "{key}");
    }
    assert_eq!(vendor_name("qwen"), Some("Alibaba Qwen"));
    assert_eq!(vendor_name("nope"), None);
    // A group header names the folded vendor, which is an icon key with a name of its own.
    for key in icon_keys() {
        let vendor = vendor_of(key);
        assert!(vendor_name(vendor).is_some(), "{key} -> {vendor}");
        assert!(icon_keys().any(|k| k == vendor), "{key} -> {vendor}");
    }
}

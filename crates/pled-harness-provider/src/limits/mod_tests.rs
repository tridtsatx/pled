use super::*;

#[test]
fn builtin_plans_resolve_to_their_endpoints() {
    let url = |id: &str| {
        let b = crate::builtin::find_builtin(id).expect("builtin");
        kind_of(id, b.base_url).and_then(|k| k.usage_url(b.base_url))
    };
    assert_eq!(
        url("opencode-go").as_deref(),
        Some("https://opencode.ai/zen/go/v1/usage")
    );
    assert_eq!(
        url("zai-coding").as_deref(),
        Some("https://api.z.ai/api/monitor/usage/quota/limit")
    );
    assert_eq!(
        url("zhipuai-coding-plan").as_deref(),
        Some("https://open.bigmodel.cn/api/monitor/usage/quota/limit")
    );
    assert_eq!(
        url("kimi-code").as_deref(),
        Some("https://api.kimi.com/coding/v1/usages")
    );
    assert_eq!(
        url("kimi-code-global").as_deref(),
        Some("https://api.kimi.ai/coding/v1/usages")
    );
    assert_eq!(
        url("minimax-coding-plan").as_deref(),
        Some("https://api.minimax.io/v1/token_plan/remains")
    );
    assert_eq!(
        url("synthetic").as_deref(),
        Some("https://api.synthetic.new/v2/quotas")
    );
    assert_eq!(
        url("minimax-coding-plan-cn").as_deref(),
        Some("https://api.minimaxi.com/v1/token_plan/remains")
    );
}

#[test]
fn pay_per_token_providers_and_plans_without_an_endpoint_have_no_card() {
    for id in [
        "zai",
        "minimax",
        "deepseek",
        "alibaba-token-plan",
        "tencent-token-plan",
        "volcengine-coding-plan",
        "stepfun-step-plan",
        "openai-api",
    ] {
        assert_eq!(kind_of(id, "https://example.test/v1"), None, "{id}");
    }
}

#[test]
fn a_custom_entry_on_the_opencode_go_base_still_gets_its_card() {
    assert_eq!(
        kind_of("mine", "https://opencode.ai/zen/go/v1"),
        Some(QuotaKind::OpencodeGo)
    );
}
